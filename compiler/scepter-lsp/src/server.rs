//! The loop: read a message, answer it, and send diagnostics when the typing pauses.
//!
//! One thread does everything in order. An answer takes milliseconds, so there is nothing to gain from
//! more, and no answer is ever about a text that has changed in the meantime.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::{Duration, Instant};

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::{
    CodeActionKind, CodeActionOptions, CodeActionParams, CodeActionProviderCapability,
    CompletionOptions, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, DocumentFormattingParams, DocumentRangeFormattingParams,
    DocumentSymbolParams, FoldingRangeParams, InitializeParams, InlayHintParams, OneOf, Position,
    PublishDiagnosticsParams, ReferenceParams, RenameOptions, RenameParams,
    SemanticTokensFullOptions, SemanticTokensOptions, SemanticTokensParams, ServerCapabilities,
    SignatureHelpOptions, TextDocumentPositionParams, TextDocumentSyncCapability,
    TextDocumentSyncKind, TextDocumentSyncOptions, TypeDefinitionProviderCapability, Uri,
    WorkspaceSymbolParams,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::analysis::{Doc, Workspace};
use crate::decorate::{self, Hints};
use crate::features;
use crate::text;
use crate::{complete, edits};

/// Diagnostics wait until nothing was typed for this long.
const PAUSE: Duration = Duration::from_millis(200);

type Error = Box<dyn std::error::Error + Send + Sync>;

fn capabilities() -> ServerCapabilities {
    ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Options(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::INCREMENTAL),
                save: Some(true.into()),
                ..Default::default()
            },
        )),
        hover_provider: Some(true.into()),
        definition_provider: Some(OneOf::Left(true)),
        type_definition_provider: Some(TypeDefinitionProviderCapability::Simple(true)),
        references_provider: Some(OneOf::Left(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        document_formatting_provider: Some(OneOf::Left(true)),
        document_range_formatting_provider: Some(OneOf::Left(true)),
        completion_provider: Some(CompletionOptions {
            trigger_characters: Some(vec![".".to_string()]),
            ..Default::default()
        }),
        signature_help_provider: Some(SignatureHelpOptions {
            trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
            ..Default::default()
        }),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: Default::default(),
        })),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![CodeActionKind::QUICKFIX]),
            ..Default::default()
        })),
        inlay_hint_provider: Some(OneOf::Left(true)),
        semantic_tokens_provider: Some(
            SemanticTokensOptions {
                legend: decorate::legend(),
                full: Some(SemanticTokensFullOptions::Bool(true)),
                ..Default::default()
            }
            .into(),
        ),
        folding_range_provider: Some(true.into()),
        ..Default::default()
    }
}

/// Talk to one editor until it says goodbye.
pub fn serve(connection: &Connection) -> Result<(), Error> {
    let (id, params) = connection.initialize_start()?;
    let params: InitializeParams = serde_json::from_value(params)?;
    let info = json!({
        "capabilities": capabilities(),
        "serverInfo": { "name": "scepter-lsp", "version": env!("CARGO_PKG_VERSION") },
    });
    connection.initialize_finish(id, info)?;
    let mut server = Server {
        connection,
        ws: Workspace::default(),
        shown: HashMap::new(),
        due: None,
        hints: hints(params.initialization_options.as_ref()),
        can_refresh: {
            let workspace = params.capabilities.workspace.as_ref();
            let hints = workspace.and_then(|w| w.inlay_hint.as_ref());
            hints.and_then(|h| h.refresh_support) == Some(true)
        },
    };
    server.ws.roots = roots(&params);
    server.watch_files(&params)?;
    server.run()
}

/// `{"inlayHints": {"types": true, "shapes": true}}`: both are on unless they are turned off.
fn hints(settings: Option<&Value>) -> Hints {
    let get = |name: &str| {
        let value = settings.map(|s| &s["inlayHints"][name]);
        value.and_then(Value::as_bool).unwrap_or(true)
    };
    Hints {
        types: get("types"),
        shapes: get("shapes"),
    }
}

fn roots(params: &InitializeParams) -> Vec<String> {
    let folders = params.workspace_folders.iter().flatten();
    let mut roots: Vec<String> = folders.map(|f| text::path_of(&f.uri)).collect();
    #[allow(deprecated)] // older editors only send this one
    if let (true, Some(root)) = (roots.is_empty(), &params.root_uri) {
        roots.push(text::path_of(root));
    }
    roots
}

struct Server<'c> {
    connection: &'c Connection,
    ws: Workspace,
    /// The diagnostics that the editor has, by path.
    shown: HashMap<String, Vec<lsp_types::Diagnostic>>,
    /// When to send new ones.
    due: Option<Instant>,
    hints: Hints,
    /// The editor asks for the hints again when it is told to.
    can_refresh: bool,
}

/// What a request can end with besides an answer: a code and a message.
type Refusal = (ErrorCode, String);

impl Server<'_> {
    fn run(&mut self) -> Result<(), Error> {
        loop {
            let receiver = &self.connection.receiver;
            let message = match self.due {
                None => receiver.recv().ok(),
                Some(due) => match receiver.recv_deadline(due) {
                    Ok(m) => Some(m),
                    Err(e) if e.is_timeout() => {
                        self.due = None;
                        self.guarded("diagnostics", Self::publish)?;
                        continue;
                    }
                    Err(_) => None,
                },
            };
            match message {
                None => return Ok(()), // the editor is gone
                Some(Message::Request(r)) => {
                    if self.connection.handle_shutdown(&r)? {
                        return Ok(());
                    }
                    self.request(r)?;
                }
                Some(Message::Notification(n)) => {
                    if n.method == "exit" {
                        return Ok(());
                    }
                    self.guarded(&n.method.clone(), |s| s.notification(n))?;
                }
                Some(Message::Response(_)) => {}
            }
        }
    }

    fn send(&self, message: impl Into<Message>) -> Result<(), Error> {
        Ok(self.connection.sender.send(message.into())?)
    }

    fn log(&self, text: &str) -> Result<(), Error> {
        let params = json!({ "type": 1, "message": text });
        self.send(Notification::new("window/logMessage".to_string(), params))
    }

    /// Run something that must not end the server: neither a message that makes no sense, nor a panic (a
    /// bug) does. Both are logged. Only a connection that is gone is an error: then logging fails too.
    fn guarded(
        &mut self,
        what: &str,
        f: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        match catch_unwind(AssertUnwindSafe(|| f(self))) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => self.log(&format!("scepter-lsp: {what}: {e}")),
            Err(_) => self.log(&format!("scepter-lsp: a bug: {what} panicked")),
        }
    }

    // ---- documents ----

    fn notification(&mut self, n: Notification) -> Result<(), Error> {
        match n.method.as_str() {
            "textDocument/didOpen" => {
                let p: DidOpenTextDocumentParams = serde_json::from_value(n.params)?;
                let d = p.text_document;
                self.store(d.uri, d.version, &text::clean(&d.text));
                self.ws.files_changed();
            }
            "textDocument/didChange" => {
                let p: DidChangeTextDocumentParams = serde_json::from_value(n.params)?;
                let path = text::path_of(&p.text_document.uri);
                let Some(doc) = self.ws.docs.get(&text::key(&path)) else {
                    return Ok(());
                };
                let changes = p.content_changes.iter();
                let new = changes.fold(doc.text.to_string(), |t, c| {
                    text::replace(&t, c.range, &c.text)
                });
                self.store(p.text_document.uri, p.text_document.version, &new);
            }
            "textDocument/didClose" => {
                let p: DidCloseTextDocumentParams = serde_json::from_value(n.params)?;
                let path = text::path_of(&p.text_document.uri);
                self.ws.close(&path);
                self.ws.files_changed();
            }
            "textDocument/didSave" | "workspace/didChangeWatchedFiles" => {
                self.ws.files_changed();
            }
            "workspace/didChangeConfiguration" => {
                self.hints = hints(Some(&n.params["settings"]["scepter"]));
                if self.can_refresh {
                    let id = RequestId::from("scepter-hints".to_string());
                    let method = "workspace/inlayHint/refresh".to_string();
                    self.send(Request::new(id, method, Value::Null))?;
                }
                return Ok(());
            }
            _ => return Ok(()), // `$/cancelRequest` and the like
        }
        self.due = Some(Instant::now() + PAUSE);
        Ok(())
    }

    fn store(&mut self, uri: Uri, version: i32, new: &str) {
        let path = text::path_of(&uri);
        let doc = Doc {
            uri,
            path: path.clone(),
            version,
            text: Rc::from(new),
        };
        self.ws.docs.insert(text::key(&path), doc);
    }

    /// Ask the editor to say when Scepter files change outside of it.
    fn watch_files(&self, params: &InitializeParams) -> Result<(), Error> {
        let workspace = params.capabilities.workspace.as_ref();
        let watching = workspace.and_then(|w| w.did_change_watched_files.as_ref());
        if watching.and_then(|w| w.dynamic_registration) != Some(true) {
            return Ok(());
        }
        let params = json!({ "registrations": [{
            "id": "scepter-files",
            "method": "workspace/didChangeWatchedFiles",
            "registerOptions": { "watchers": [{ "globPattern": "**/*.{scep,sct}" }] },
        }] });
        let id = RequestId::from("scepter-files".to_string());
        let method = "client/registerCapability".to_string();
        self.send(Request::new(id, method, params))
    }

    /// Send the diagnostics that have changed.
    fn publish(&mut self) -> Result<(), Error> {
        let mut new: HashMap<String, Vec<lsp_types::Diagnostic>> =
            features::all_problems(&self.ws).into_iter().collect();
        for path in self.shown.keys() {
            new.entry(path.clone()).or_default(); // nothing any more: take the old ones away
        }
        for (path, diagnostics) in &new {
            if self.shown.get(path) == Some(diagnostics) {
                continue;
            }
            let doc = self.ws.docs.get(&text::key(path));
            let uri = doc.map(|d| d.uri.clone()).or_else(|| text::uri_of(path));
            let Some(uri) = uri else {
                continue;
            };
            let version = doc.map(|d| d.version);
            let params = PublishDiagnosticsParams::new(uri, diagnostics.clone(), version);
            let method = "textDocument/publishDiagnostics".to_string();
            self.send(Notification::new(method, params))?;
        }
        let open = |path: &str| self.ws.docs.contains_key(&text::key(path));
        new.retain(|path, d| !d.is_empty() || open(path));
        self.shown = new;
        Ok(())
    }

    // ---- requests ----

    fn request(&mut self, r: Request) -> Result<(), Error> {
        let Request { id, method, params } = r;
        let answer = catch_unwind(AssertUnwindSafe(|| self.answer(&method, params)));
        let response = match answer {
            Ok(Ok(value)) => Response::new_ok(id, value),
            Ok(Err((code, why))) => Response::new_err(id, code as i32, why),
            Err(_) => {
                let why = format!("scepter-lsp: a bug: {method} panicked");
                self.log(&why)?;
                Response::new_err(id, ErrorCode::InternalError as i32, why)
            }
        };
        self.send(response)
    }

    fn answer(&self, method: &str, params: Value) -> Result<Value, Refusal> {
        match method {
            "textDocument/hover" => self.at(params, features::hover),
            "textDocument/definition" => self.at(params, features::definition),
            "textDocument/typeDefinition" => self.at(params, features::type_definition),
            "textDocument/documentHighlight" => self.at(params, features::highlights),
            "textDocument/references" => {
                let p: ReferenceParams = parse(params)?;
                let at = p.text_document_position;
                let Some((a, offset)) = self.find(&at.text_document.uri, at.position) else {
                    return Ok(Value::Null);
                };
                let declaration = p.context.include_declaration;
                json(features::references(&self.ws, &a, offset, declaration))
            }
            "textDocument/documentSymbol" => {
                let p: DocumentSymbolParams = parse(params)?;
                let a = self.ws.analysis(&text::path_of(&p.text_document.uri));
                json(a.map(|a| features::document_symbols(&a)))
            }
            "workspace/symbol" => {
                let p: WorkspaceSymbolParams = parse(params)?;
                json(features::workspace_symbols(&self.ws, &p.query))
            }
            "textDocument/formatting" => {
                let p: DocumentFormattingParams = parse(params)?;
                let a = self.ws.analysis(&text::path_of(&p.text_document.uri));
                json(a.and_then(|a| features::formatting(a.source(), None)))
            }
            "textDocument/rangeFormatting" => {
                let p: DocumentRangeFormattingParams = parse(params)?;
                let a = self.ws.analysis(&text::path_of(&p.text_document.uri));
                json(a.and_then(|a| features::formatting(a.source(), Some(p.range))))
            }
            "textDocument/completion" => self.with(params, complete::complete),
            "textDocument/signatureHelp" => self.with(params, complete::signature_help),
            "textDocument/prepareRename" => {
                let p: TextDocumentPositionParams = parse(params)?;
                let Some((a, offset)) = self.find(&p.text_document.uri, p.position) else {
                    return Ok(Value::Null);
                };
                edits::prepare_rename(&a, offset).map_err(refused)
            }
            "textDocument/rename" => {
                let p: RenameParams = parse(params)?;
                let at = p.text_document_position;
                let Some((a, offset)) = self.find(&at.text_document.uri, at.position) else {
                    return Ok(Value::Null);
                };
                edits::rename(&self.ws, &a, offset, &p.new_name).map_err(refused)
            }
            "textDocument/codeAction" => {
                let p: CodeActionParams = parse(params)?;
                let a = self.ws.analysis(&text::path_of(&p.text_document.uri));
                json(a.map(|a| edits::code_actions(&self.ws, &a, p.range)))
            }
            "textDocument/inlayHint" => {
                let p: InlayHintParams = parse(params)?;
                let a = self.ws.analysis(&text::path_of(&p.text_document.uri));
                json(a.map(|a| decorate::inlay_hints(&a, p.range, self.hints)))
            }
            "textDocument/semanticTokens/full" => {
                let p: SemanticTokensParams = parse(params)?;
                let a = self.ws.analysis(&text::path_of(&p.text_document.uri));
                json(a.map(|a| decorate::semantic_tokens(&a)))
            }
            "textDocument/foldingRange" => {
                let p: FoldingRangeParams = parse(params)?;
                let a = self.ws.analysis(&text::path_of(&p.text_document.uri));
                json(a.map(|a| decorate::folding(&a)))
            }
            _ => Err((ErrorCode::MethodNotFound, format!("no method {method}"))),
        }
    }

    fn find(&self, uri: &Uri, at: Position) -> Option<(features::Shared, usize)> {
        let a = self.ws.analysis(&text::path_of(uri))?;
        let offset = text::offset(a.source(), at);
        Some((a, offset))
    }

    /// Answer a request about a position that needs the whole workspace.
    fn with<T: Serialize>(
        &self,
        params: Value,
        f: impl Fn(&Workspace, &features::Shared, usize) -> T,
    ) -> Result<Value, Refusal> {
        let p: TextDocumentPositionParams = parse(params)?;
        match self.find(&p.text_document.uri, p.position) {
            Some((a, offset)) => json(f(&self.ws, &a, offset)),
            None => Ok(Value::Null),
        }
    }

    /// Answer a request about a position.
    fn at<T: Serialize>(
        &self,
        params: Value,
        f: impl Fn(&crate::analysis::Analysis, usize) -> T,
    ) -> Result<Value, Refusal> {
        let p: TextDocumentPositionParams = parse(params)?;
        match self.find(&p.text_document.uri, p.position) {
            Some((a, offset)) => json(f(&a, offset)),
            None => Ok(Value::Null),
        }
    }
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, Refusal> {
    serde_json::from_value(params).map_err(|e| (ErrorCode::InvalidParams, e.to_string()))
}

/// The editor shows the reason to the user.
fn refused(why: String) -> Refusal {
    (ErrorCode::RequestFailed, why)
}

fn json(answer: impl Serialize) -> Result<Value, Refusal> {
    serde_json::to_value(answer).map_err(|e| (ErrorCode::InternalError, e.to_string()))
}

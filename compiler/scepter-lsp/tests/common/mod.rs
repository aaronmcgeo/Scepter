//! An editor for tests: it starts the real `scepter-lsp` and talks to it over stdin and stdout.
#![allow(dead_code)] // every test file uses a part of it

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const TIMEOUT: Duration = Duration::from_secs(30);

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub struct Editor {
    child: Child,
    stdin: ChildStdin,
    messages: Receiver<Value>,
    next: i32,
    /// The folder of the workspace, deleted at the end.
    pub dir: PathBuf,
    /// Diagnostics that arrived and that no test has asked for yet: the URI and the list.
    problems: Vec<(String, Vec<Value>)>,
    pub log: Vec<String>,
    /// What the server has asked the editor.
    pub asked: Vec<String>,
}

fn read_message(from: &mut impl BufRead) -> Option<Value> {
    let mut len = 0;
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        if let Some(n) = line.strip_prefix("Content-Length: ") {
            len = n.trim().parse().ok()?;
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0; len];
    from.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

impl Editor {
    /// Start the server on a new workspace with these files. The folder has a space in its name.
    pub fn new(name: &str, files: &[(&str, &str)]) -> Editor {
        let folder = format!("scepter lsp {name} {}", std::process::id());
        let dir = std::env::temp_dir().join(folder);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, text) in files {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_scepter-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (send, messages) = channel();
        std::thread::spawn(move || {
            while let Some(m) = read_message(&mut stdout) {
                if send.send(m).is_err() {
                    break;
                }
            }
        });
        let mut editor = Editor {
            child,
            stdin,
            messages,
            next: 0,
            dir,
            problems: Vec::new(),
            log: Vec::new(),
            asked: Vec::new(),
        };
        let root = editor.uri("");
        let params = json!({
            "processId": null,
            "rootUri": root,
            "workspaceFolders": [{ "uri": root, "name": "test" }],
            "capabilities": { "workspace": { "inlayHint": { "refreshSupport": true } } },
        });
        editor.request("initialize", params);
        editor.notify("initialized", json!({}));
        editor
    }

    pub fn uri(&self, file: &str) -> String {
        let path = self.dir.join(file).to_string_lossy().replace('\\', "/");
        let path = path.replace(' ', "%20").replace(':', "%3A");
        format!("file:///{}", path.trim_matches('/'))
    }

    fn send(&mut self, message: &Value) {
        let body = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.stdin.flush().unwrap();
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn receive(&mut self, until: Instant) -> Option<Value> {
        let wait = until.saturating_duration_since(Instant::now());
        match self.messages.recv_timeout(wait) {
            Ok(m) => {
                if m["method"] == "textDocument/publishDiagnostics" {
                    let uri = m["params"]["uri"].as_str().unwrap().to_string();
                    let found = m["params"]["diagnostics"].as_array().unwrap().clone();
                    self.problems.push((uri, found));
                } else if m["method"] == "window/logMessage" {
                    let text = m["params"]["message"].as_str().unwrap_or("");
                    self.log.push(text.to_string());
                } else if let (Some(method), Some(_)) = (m["method"].as_str(), m.get("id")) {
                    self.asked.push(method.to_string());
                }
                Some(m)
            }
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => panic!("the server has ended"),
        }
    }

    /// Send a request and wait for its answer: the result, or the error.
    pub fn ask(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let until = Instant::now() + TIMEOUT;
        loop {
            let m = self.receive(until);
            let m = m.unwrap_or_else(|| panic!("no answer to {method}"));
            if m["id"] == id && m.get("method").is_none() {
                return match m.get("error") {
                    Some(e) => Err(e.clone()),
                    None => Ok(m["result"].clone()),
                };
            }
        }
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let answer = self.ask(method, params);
        answer.unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    // ---- documents ----

    pub fn open(&mut self, file: &str, text: &str) {
        let document = json!({
            "uri": self.uri(file), "languageId": "scepter", "version": 1, "text": text,
        });
        self.notify("textDocument/didOpen", json!({ "textDocument": document }));
    }

    pub fn change(&mut self, file: &str, version: i32, changes: Value) {
        let params = json!({
            "textDocument": { "uri": self.uri(file), "version": version },
            "contentChanges": changes,
        });
        self.notify("textDocument/didChange", params);
    }

    /// The next diagnostics of a file: wait for them if they are not there yet.
    pub fn diagnostics(&mut self, file: &str) -> Vec<Value> {
        let uri = self.uri(file);
        let until = Instant::now() + TIMEOUT;
        loop {
            let ours = self.problems.iter().position(|p| same_uri(&p.0, &uri));
            if let Some(at) = ours {
                return self.problems.remove(at).1;
            }
            let more = self.receive(until);
            assert!(more.is_some(), "no diagnostics for {file}");
        }
    }

    /// Ask about a position: `at` is the line and the column, both from 0.
    pub fn at(&mut self, method: &str, file: &str, at: (u32, u32)) -> Value {
        let params = json!({
            "textDocument": { "uri": self.uri(file) },
            "position": { "line": at.0, "character": at.1 },
            "context": { "includeDeclaration": true },
        });
        self.request(&format!("textDocument/{method}"), params)
    }

    /// The text of a hover, or "".
    pub fn hover(&mut self, file: &str, at: (u32, u32)) -> String {
        let answer = self.at("hover", file, at);
        answer["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .to_string()
    }

    pub fn about(&mut self, method: &str, file: &str) -> Value {
        let params = json!({
            "textDocument": { "uri": self.uri(file) },
            "options": { "tabSize": 4, "insertSpaces": true },
        });
        self.request(&format!("textDocument/{method}"), params)
    }

    /// A list of locations as `file:line:column-column`, sorted.
    pub fn places(&self, locations: &Value) -> Vec<String> {
        let one = std::slice::from_ref(locations);
        let all = locations.as_array().map_or(one, Vec::as_slice);
        let mut out: Vec<String> = all.iter().map(place).collect();
        out.sort();
        out
    }
}

fn place(location: &Value) -> String {
    let uri = location["uri"].as_str().unwrap_or("nowhere");
    let range = &location["range"];
    let (a, b) = (&range["start"], &range["end"]);
    format!(
        "{}:{}:{}-{}",
        uri.rsplit('/').next().unwrap_or(""),
        a["line"],
        a["character"],
        b["character"]
    )
}

pub fn same_uri(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Where `what` is in `text` (its first appearance): the line and the column, both from 0. A `|` in
/// `what` marks the place that is meant.
pub fn find(text: &str, what: &str) -> (u32, u32) {
    let mark = what.find('|').unwrap_or(0);
    let what = what.replace('|', "");
    let at = text
        .find(&what)
        .unwrap_or_else(|| panic!("no {what:?} in the text"));
    let before = &text[..at + mark];
    let line = before.matches('\n').count();
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or("")
        .encode_utf16()
        .count();
    (line as u32, column as u32)
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

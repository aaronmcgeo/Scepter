//! The server must answer everything, whatever the text looks like: 500 seeded cases, each a program of
//! the repository that is broken at random and then edited at random, with every kind of request at
//! random places in between. A panic would be answered too (as an internal error, and in the log), so the
//! test looks for those; a request that hangs runs into the time limit.
//!
//! `SCEPTER_FUZZ=5000 cargo test -p scepter-lsp --test fuzz` runs more cases.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId};
use serde_json::{Value, json};

const REQUESTS: [&str; 15] = [
    "hover",
    "definition",
    "typeDefinition",
    "references",
    "documentHighlight",
    "documentSymbol",
    "completion",
    "completion",
    "signatureHelp",
    "prepareRename",
    "rename",
    "codeAction",
    "inlayHint",
    "semanticTokens/full",
    "foldingRange",
];

/// A tiny xorshift generator, so that every run is the same.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

/// What a person could type or paste, and what nobody would.
const PIECES: [&str; 36] = [
    "",
    " ",
    "\n",
    "    ",
    "\t",
    "(",
    ")",
    "[",
    "]",
    "{",
    "\"",
    "'",
    ".",
    ",",
    ":",
    "=",
    "#",
    "##",
    "def f(",
    "def main():\n",
    "import orb\n",
    "from x import ",
    "match x:\n    case ",
    "x.",
    "é",
    "😀",
    "\u{0}",
    "\r\n",
    "\r",
    "0x",
    "1e",
    "return",
    "Tensor[f32, *S, ",
    "struct S:\n    ",
    "elif",
    "*",
];

fn programs() -> Vec<String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = Vec::new();
    for dir in [
        "examples",
        "examples/ai",
        "tests/corpus",
        "tests/native",
        "stdlib/orb",
    ] {
        let entries = fs::read_dir(root.join(dir)).unwrap();
        paths.extend(entries.map(|e| e.unwrap().path()));
    }
    paths.retain(|p| p.extension().is_some_and(|e| e == "scep"));
    paths.sort();
    let read = |p: &PathBuf| fs::read_to_string(p).unwrap().replace("\r\n", "\n");
    paths.iter().map(read).collect()
}

struct Client {
    connection: Connection,
    next: i32,
    bugs: Vec<String>,
}

impl Client {
    fn notify(&self, method: &str, params: Value) {
        let n = Notification::new(method.to_string(), params);
        self.connection.sender.send(n.into()).unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Duration {
        self.next += 1;
        let id = RequestId::from(self.next);
        let r = Request::new(id.clone(), method.to_string(), params);
        let started = Instant::now();
        self.connection.sender.send(r.into()).unwrap();
        loop {
            let limit = Duration::from_secs(60);
            match self.connection.receiver.recv_timeout(limit) {
                Ok(Message::Response(r)) if r.id == id => {
                    // A rename may be refused; everything else must have an answer.
                    let refused = |c: i32| c == ErrorCode::RequestFailed as i32;
                    if let Err(e) = r.response_result
                        && !refused(e.code)
                    {
                        self.bugs.push(format!("{method}: {}", e.message));
                    }
                    return started.elapsed();
                }
                Ok(Message::Notification(n)) if n.method == "window/logMessage" => {
                    self.bugs.push(n.params.to_string());
                }
                Ok(_) => {}
                Err(e) => panic!("no answer to {method}: {e}"),
            }
        }
    }
}

#[test]
fn every_request_is_answered_whatever_the_text() {
    let (client, server) = Connection::memory();
    let worker = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scepter_lsp::server::serve(&server).map_err(|e| e.to_string()))
        .unwrap();
    let mut client = Client {
        connection: client,
        next: 0,
        bugs: Vec::new(),
    };
    client.ask("initialize", json!({ "capabilities": {} }));
    client.notify("initialized", json!({}));

    let cases = std::env::var("SCEPTER_FUZZ").map_or(500, |n| n.parse().unwrap());
    let programs = programs();
    let mut rng = Rng(0x5eed_0062);
    let mut slowest = Duration::ZERO;
    for case in 0..cases {
        let mut text: Vec<char> = programs[rng.below(programs.len())].chars().collect();
        for _ in 0..rng.below(4) {
            let from = rng.below(text.len() + 1);
            let to = (from + rng.below(30)).min(text.len());
            text.splice(from..to, rng.pick(&PIECES).chars());
        }
        let lines = text.iter().filter(|c| **c == '\n').count() + 3;
        let uri = format!("file:///fuzz/case{case}.scep");
        let text: String = text.into_iter().collect();
        let document = json!({ "uri": uri, "languageId": "scepter", "version": 1, "text": text });
        client.notify("textDocument/didOpen", json!({ "textDocument": document }));
        let place = |rng: &mut Rng| json!({ "line": rng.below(lines), "character": rng.below(60) });
        let mut typed = place(&mut rng);
        for version in 2..5 + rng.below(4) {
            for _ in 0..3 {
                let params = json!({
                    "textDocument": { "uri": uri },
                    "position": if rng.below(2) == 0 { place(&mut rng) } else { typed.clone() },
                    "range": { "start": place(&mut rng), "end": place(&mut rng) },
                    "newName": rng.pick(&["zz", "x", "main", "", "é"]),
                    "context": { "includeDeclaration": rng.below(2) == 0, "diagnostics": [] },
                });
                let method = format!("textDocument/{}", rng.pick(&REQUESTS));
                slowest = slowest.max(client.ask(&method, params));
            }
            let mut params = json!({
                "textDocument": { "uri": uri },
                "options": { "tabSize": 4, "insertSpaces": true },
            });
            client.ask("textDocument/formatting", params.clone());
            params["range"] = json!({ "start": place(&mut rng), "end": place(&mut rng) });
            client.ask("textDocument/rangeFormatting", params);
            // The end can come before the start, and both can be outside of the text.
            let start = place(&mut rng);
            let end = if rng.below(2) == 0 {
                start.clone()
            } else {
                place(&mut rng)
            };
            let piece = rng.pick(&PIECES);
            typed = start.clone();
            typed["character"] = json!(start["character"].as_u64().unwrap() + piece.len() as u64);
            let range = json!({ "start": start, "end": end });
            let change = json!([{ "range": range, "text": piece }]);
            let document = json!({ "uri": uri, "version": version });
            let params = json!({ "textDocument": document, "contentChanges": change });
            client.notify("textDocument/didChange", params);
        }
        if case % 50 == 0 {
            client.ask("workspace/symbol", json!({ "query": "ma" }));
            std::thread::sleep(Duration::from_millis(250)); // long enough for diagnostics
        }
        let closed = json!({ "textDocument": { "uri": uri } });
        client.notify("textDocument/didClose", closed);
        assert!(
            client.bugs.is_empty(),
            "case {case}: {:?}\n{text}",
            client.bugs
        );
    }
    println!(
        "{cases} cases, {} requests, the slowest took {slowest:?}",
        client.next
    );
    client.ask("shutdown", Value::Null);
    client.notify("exit", Value::Null);
    assert_eq!(worker.join().unwrap(), Ok(()));
}

//! The Scepter language server (docs/lsp.md): the compiler's own front end behind the Language Server
//! Protocol, so that an editor never disagrees with `scepter check`.
//!
//! - [`text`]: positions, paths and URIs;
//! - [`analysis`]: one run of the front end per file, kept until something it read changes;
//! - [`index`]: what every name in a file means;
//! - [`features`], [`complete`], [`edits`], [`decorate`]: the answers, one function per request;
//! - [`cursor`]: where in a half-written line the cursor is;
//! - [`server`]: the loop around them.

pub mod analysis;
pub mod builtins;
pub mod complete;
pub mod cursor;
pub mod decorate;
pub mod edits;
pub mod features;
pub mod index;
pub mod server;
pub mod text;

/// The parser, the checker and the formatter are recursive: like the compiler, give them a big stack.
const STACK_BYTES: usize = 256 * 1024 * 1024;

/// Serve the editor at the other end of stdin and stdout. Returns the exit code.
pub fn run_stdio() -> u8 {
    let worker = std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(|| {
            let (connection, threads) = lsp_server::Connection::stdio();
            let result = server::serve(&connection);
            drop(connection); // the threads end when nobody can send any more
            result.and_then(|()| Ok(threads.join()?))
        });
    match worker.map(std::thread::JoinHandle::join) {
        Ok(Ok(Ok(()))) => 0,
        Ok(Ok(Err(e))) => {
            eprintln!("scepter-lsp: {e}");
            1
        }
        _ => 101,
    }
}

//! The `scepter` command line.
//!
//! ```text
//! scepter run   "<file.sct>" [--release] [-- args]
//! scepter build "<file.sct>" [-o out] [--release] [--cc <compiler>] [--keep-c]
//! scepter check "<file.sct>"          [--dump-tokens | --dump-ast | --dump-types | --dump-sir]
//! scepter emit-c "<file.sct>"
//! scepter --version
//! ```
//!
//! Exit codes match the Python prototype: 0 ok, 65 compile error, 70 runtime error, 2 usage.

#[allow(dead_code)] // wired into `build` and `run` in P2-M4
mod cc;

use std::fs;
use std::process::ExitCode;

use scepter_syntax::ast::walk_exprs;
use scepter_syntax::diagnostics::{Diagnostic, render_all};
use scepter_syntax::dump::{dump_ast, dump_tokens};
use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const EXIT_OK: u8 = 0;
const EXIT_UNIMPLEMENTED: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_COMPILE_ERROR: u8 = 65;
const EXIT_INTERNAL: u8 = 101;

/// Stack size of the compiler thread.
const STACK_BYTES: usize = 256 * 1024 * 1024;

const USAGE: &str = "usage: scepter <run|build|check|emit-c> \"<file.sct>\" [options]\n       \
scepter --version\n\n\
options for check: --dump-tokens --dump-ast --dump-types --dump-sir";

#[derive(Default)]
struct Options {
    command: String,
    file: String,
    dump_tokens: bool,
    dump_ast: bool,
    dump_types: bool,
    dump_sir: bool,
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut positional = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--dump-tokens" => opts.dump_tokens = true,
            "--dump-ast" => opts.dump_ast = true,
            "--dump-types" => opts.dump_types = true,
            "--dump-sir" => opts.dump_sir = true,
            a if a.starts_with("--") => return Err(format!("unknown option `{a}`")),
            _ => positional.push(arg.clone()),
        }
    }
    let [command, file] = positional.as_slice() else {
        return Err("expected a command and a file".to_string());
    };
    opts.command = command.clone();
    opts.file = file.clone();
    Ok(opts)
}

/// Read a source file the way the prototype does: UTF-8, with `\r\n` and `\r` turned into `\n`,
/// and forward slashes in the displayed name so messages look the same on every platform.
fn read_source(path: &str) -> Result<Source, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("cannot read {path}: not UTF-8"))?;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    Ok(Source::new(&path.replace('\\', "/"), &text))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("scepter {VERSION}");
        return ExitCode::from(EXIT_OK);
    }
    let opts = match parse_args(&args) {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("error: {msg}\n{USAGE}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    // The compiler is recursive (parser, checker, lowering). Like rustc, run it on a thread with a
    // big stack so deep (but legal) programs cannot overflow it. Memory is only committed on use.
    let worker = std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(move || run(&opts));
    match worker.map(|h| h.join()) {
        Ok(Ok(code)) => ExitCode::from(code),
        _ => {
            eprintln!("error: internal compiler error (the compiler thread crashed)");
            ExitCode::from(EXIT_INTERNAL)
        }
    }
}

fn run(opts: &Options) -> u8 {
    if !matches!(opts.command.as_str(), "run" | "build" | "check" | "emit-c") {
        eprintln!("error: unknown command `{}`\n{USAGE}", opts.command);
        return EXIT_USAGE;
    }
    let source = match read_source(&opts.file) {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("error: {msg}");
            return EXIT_USAGE;
        }
    };

    let tokens = match lex(&source) {
        Ok(t) => t,
        Err(e) => return compile_error(&e.diagnostics, &source),
    };
    if opts.dump_tokens {
        println!("{}", dump_tokens(&tokens));
        return EXIT_OK;
    }
    let module = match parse(tokens) {
        Ok(m) => m,
        Err(e) => return compile_error(&e.diagnostics, &source),
    };
    if opts.dump_ast {
        println!("{}", dump_ast(&module));
        return EXIT_OK;
    }

    let checked = match scepter_sema::check(&module) {
        Ok(c) => c,
        Err(e) => return compile_error(&e.diagnostics, &source),
    };
    if opts.dump_types {
        walk_exprs(&module, &mut |e| {
            println!(
                "{}:{:<4} {:<30} : {}",
                e.span.line,
                e.span.col,
                source.slice(e.span),
                checked.ty(e)
            );
        });
        return EXIT_OK;
    }
    if opts.command == "check" && !opts.dump_sir {
        println!("ok");
        return EXIT_OK;
    }

    let mut program = scepter_ir::lower(&module, &checked);
    if let Err(problems) = scepter_ir::validate(&program) {
        return internal_error("the SIR is invalid right after lowering", &problems);
    }
    if let Err(problems) = scepter_ir::optimize(&mut program) {
        return internal_error("the SIR is invalid after a pass", &problems);
    }
    if opts.dump_sir {
        print!("{}", program.dump());
        return EXIT_OK;
    }

    eprintln!("this stage is not written yet (see PROGRESS.md)");
    EXIT_UNIMPLEMENTED
}

/// A bug in the compiler itself, not in the user's program.
fn internal_error(what: &str, problems: &[String]) -> u8 {
    eprintln!("internal compiler error: {what}");
    for p in problems {
        eprintln!("  {p}");
    }
    EXIT_INTERNAL
}

fn compile_error(diagnostics: &[Diagnostic], source: &Source) -> u8 {
    eprint!("{}", render_all(diagnostics, source));
    EXIT_COMPILE_ERROR
}

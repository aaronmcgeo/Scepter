//! The `scepter` command line.
//!
//! ```text
//! scepter run    "<file.scep>" [--release] [-- args]
//! scepter build  "<file.scep>" [-o out] [--release] [--cc <compiler>] [--keep-c]
//! scepter check  "<file.scep>"          [--dump-tokens | --dump-ast | --dump-types | --dump-sir]
//! scepter emit-c "<file.scep>"
//! scepter emit-llvm "<file.scep>"
//! scepter fmt    <files or folders> [--check]     (`-`: from stdin to stdout)
//! scepter migrate [folders] [--dry-run]           (renames `.sct` files to `.scep`)
//! scepter clean  [--project | --legacy] [folder]   (deletes finished builds; cache.rs)
//! scepter cache info                              (where they are, and how many)
//! scepter doctor [--json]                         (is everything there that Scepter needs?)
//! scepter toolchain install [--archive <file> | --again]    (the C compiler that Scepter fetches when there is none)
//! scepter lsp                                    (the language server, for editors)
//! scepter model-info <model file>                (what is in a GGUF or safetensors file)
//! scepter --version
//! ```
//!
//! Exit codes match the Python prototype: 0 ok, 65 compile error, 70 runtime error, 2 usage.
//! (101 is a bug in the compiler itself.)

mod build;
mod cache;
mod cc;
mod clean;
mod doctor;
mod evolve;
mod explain;
mod format;
mod guide;
mod migrate;
mod resource;
mod start;
mod tests;
mod toolchain;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use scepter_codegen_c::{Options as CodegenOptions, RUNTIME_C, RUNTIME_H, generate, runtime_text};
use scepter_sema::suggest::suggest;
use scepter_syntax::ast::walk_exprs;
use scepter_syntax::beginners;
use scepter_syntax::diagnostics::{Diagnostic, render_all};
use scepter_syntax::dump::{dump_ast, dump_tokens};
use scepter_syntax::lexer::lex;
use scepter_syntax::modules::{
    SourceMap, is_library, load_program, missing, old_extension_error, shown_name,
};
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;
use scepter_syntax::stdlib;

use build::{Mode, build, exe_suffix};
use cc::CcKind;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `scepter model-info`: name and text of the program.
const MODEL_INFO: (&str, &str) = (
    "model_info.scep",
    include_str!("../../../examples/llm/model_info.scep"),
);

/// `scepter tune`.
const TUNE: (&str, &str) = ("tune.scep", include_str!("tune.scep"));

/// The commands that take one file.
const COMMANDS: [&str; 7] = [
    "run",
    "build",
    "check",
    "test",
    "emit-c",
    "emit-llvm",
    "model-info",
];

const EXIT_OK: u8 = 0;
const EXIT_USAGE: u8 = 2;
const EXIT_COMPILE_ERROR: u8 = 65;
const EXIT_INTERNAL: u8 = 101;

/// Stack size of the compiler thread.
const STACK_BYTES: usize = 256 * 1024 * 1024;

/// For somebody who types `scepter` to see what happens.
const WELCOME: &str =
    "Scepter, a compiled language with the syntax of Python, for AI on small computers.

    scepter run hello.scep      build a program and start it
    scepter check hello.scep    only look for mistakes
    scepter build hello.scep    make a program that can be given away
    scepter doctor              is everything there that Scepter needs?
    scepter --help              everything else

Learn it: https://github.com/aaronmcgeo/Scepter";

const USAGE: &str =
    "usage: scepter <run|build|check|emit-c|emit-llvm> \"<file.scep>\" [options] [-- program arguments]
       scepter test \"<file.scep>\" [--cases N] [--seed N] [--timeout SECONDS] [--only <word>] [--replay <token>]
       scepter fmt <files or folders> [--check]
       scepter migrate [folders] [--dry-run]
       scepter clean [--project | --legacy] [folder]
       scepter cache info
       scepter toolchain install [--archive <file> | --if-needed | --again]
       scepter doctor [--json]
       scepter guide [<page> | errors <code> | <a word>]
       scepter explain <code, for example E0401>
       scepter lsp
       scepter model-info <model.gguf or model.safetensors>
       scepter tune [--evolve matmul [--seconds N]]
       scepter --version

options:
  --release          optimize (-O3); integer overflow wraps, bounds and division checks stay
  --overflow-checks  with --release: whole numbers that do not fit stop the program (E0503), as without --release
  --unchecked        with --release: also drop bounds and division checks (benchmarks only)
  --portable         for other computers too: kernels for several processors, chosen when the program starts
  --cc <compiler>    the C compiler (default: SCEPTER_CC, clang, gcc, zig cc)
  -o <file>          where `build` writes the executable
  --python-module <name>  `build`: a module for Python of what has `@export` (docs/python-modules.md);
                     optimized, or with checks after --debug
  --keep-c           `build`: also write the generated C next to the executable
  --debug-lines      put #line directives in the C, so errors point into the .scep file
  --no-rc-opt        reference counting without the Atom Economy optimizations (for comparison)
  --no-fuse          run every tensor operation on its own, with the reference code
  --profile          `build`, `run`: the program counts what runs how often, and writes that to <file>.profile
  --use-profile      use these counts, to make the program faster (docs/profiles.md)
  --profile-file <path>  for both: another file
  --vizier-report    print what Vizier, the optimizer, did to each function
  --gpu-report       `run`: at the end, say what the GPU did, and how many bytes were copied
  --backend <c|llvm> the code generator (default: llvm when the C compiler is clang, else c;
                     also SCEPTER_BACKEND)
  --verbose, -v      say what is being done
  --pause            wait for a key at the end (*Run with Scepter* in the Windows Explorer does this)
  --dump-tokens --dump-ast --dump-types --dump-sir   (with `check`) print a compiler stage";

#[derive(Default)]
struct Options {
    command: String,
    file: String,
    program_args: Vec<String>,
    dump_tokens: bool,
    dump_ast: bool,
    dump_types: bool,
    dump_sir: bool,
    release: bool,
    overflow_checks: bool,
    unchecked: bool,
    portable: bool,
    /// Count how often every part of the program runs, or use what was counted.
    profile: bool,
    use_profile: bool,
    profile_file: Option<String>,
    /// `tune --evolve <kernel>`, and for how long.
    evolve: Option<String>,
    seconds: Option<String>,
    keep_c: bool,
    /// `build --python-module NAME`, and with checks instead of speed.
    python_module: Option<String>,
    debug: bool,
    /// `test`: settings for the program that runs the tests.
    test: Vec<(&'static str, String)>,
    debug_lines: bool,
    no_rc_opt: bool,
    no_fuse: bool,
    vizier_report: bool,
    gpu_report: bool,
    backend: Option<String>,
    verbose: bool,
    /// The window closes with this process, and somebody wants to read what is in it.
    pause: bool,
    cc: Option<String>,
    output: Option<String>,
    /// The text of the program, when it does not come from `file`.
    built_in: Option<&'static str>,
    /// `fmt`: what to format, and whether to only say what would change.
    paths: Vec<String>,
    check: bool,
    /// `migrate`: only say what would be renamed.
    dry_run: bool,
    clean: clean::What,
    /// `toolchain install`: a file that was downloaded already.
    archive: Option<String>,
    if_needed: bool,
    again: bool,
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut positional = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--" => {
                opts.program_args = args[i + 1..].to_vec();
                break;
            }
            "--check" => opts.check = true,
            "--dry-run" => opts.dry_run = true,
            "--if-needed" => opts.if_needed = true,
            "--again" => opts.again = true,
            "--project" => opts.clean = clean::What::Project,
            "--legacy" => opts.clean = clean::What::Legacy,
            "--dump-tokens" => opts.dump_tokens = true,
            "--dump-ast" => opts.dump_ast = true,
            "--dump-types" => opts.dump_types = true,
            "--dump-sir" => opts.dump_sir = true,
            "--release" => opts.release = true,
            "--debug" => opts.debug = true,
            "--overflow-checks" => opts.overflow_checks = true,
            "--unchecked" => opts.unchecked = true,
            "--portable" => opts.portable = true,
            "--profile" => opts.profile = true,
            "--use-profile" => opts.use_profile = true,
            "--keep-c" => opts.keep_c = true,
            "--debug-lines" => opts.debug_lines = true,
            "--no-rc-opt" => opts.no_rc_opt = true,
            "--no-fuse" => opts.no_fuse = true,
            "--vizier-report" => opts.vizier_report = true,
            "--gpu-report" => opts.gpu_report = true,
            "--verbose" | "-v" => opts.verbose = true,
            "--pause" => opts.pause = true,
            "--backend" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "`--backend` needs a value (c or llvm)".to_string())?;
                if value != "c" && value != "llvm" {
                    return Err(format!("unknown backend `{value}` (use c or llvm)"));
                }
                opts.backend = Some(value.clone());
            }
            "--cc" | "-o" | "--profile-file" | "--evolve" | "--seconds" | "--archive"
            | "--python-module" | "--cases" | "--seed" | "--timeout" | "--replay" | "--only" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| format!("`{arg}` needs a value"))?;
                match arg {
                    "-o" => opts.output = Some(value.clone()),
                    "--cc" => opts.cc = Some(value.clone()),
                    "--python-module" => opts.python_module = Some(value.clone()),
                    "--cases" | "--seed" if value.parse::<u64>().is_err() => {
                        return Err(format!("`{arg}` needs a whole number, not `{value}`"));
                    }
                    "--timeout" if !value.parse::<f64>().is_ok_and(|v| (0.0..1e9).contains(&v)) => {
                        return Err(
                            "`--timeout` needs a number of seconds; 0: no limit".to_string()
                        );
                    }
                    "--timeout" => opts.test.push(("SCEPTER_TEST_TIMEOUT", value.clone())),
                    "--cases" => opts.test.push(("SCEPTER_TEST_CASES", value.clone())),
                    "--seed" => opts.test.push(("SCEPTER_TEST_SEED", value.clone())),
                    "--replay" => opts.test.push(("SCEPTER_TEST_REPLAY", value.clone())),
                    "--only" => opts.test.push(("SCEPTER_TEST_ONLY", value.clone())),
                    "--evolve" => opts.evolve = Some(value.clone()),
                    "--seconds" => opts.seconds = Some(value.clone()),
                    "--archive" => opts.archive = Some(value.clone()),
                    _ => opts.profile_file = Some(value.clone()),
                }
            }
            a if a.starts_with("--cc=") => opts.cc = Some(a["--cc=".len()..].to_string()),
            a if a.starts_with('-') && a.len() > 1 => return Err(format!("unknown option `{a}`")),
            _ => positional.push(args[i].clone()),
        }
        i += 1;
    }
    if let Some(name) = &opts.python_module {
        let letter = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if !name.chars().all(letter) || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(format!(
                "`{name}` cannot be the name of a module: use letters, digits and `_`"
            ));
        }
        // With `check` too: for `--dump-sir`.
        if positional
            .first()
            .is_none_or(|c| c != "build" && c != "check")
        {
            return Err("`--python-module` belongs to `build`".to_string());
        }
        if opts.profile || opts.use_profile {
            return Err(
                "`--profile` and `--use-profile` are for programs, not for modules".to_string(),
            );
        }
        // A module is there for its speed.
        opts.release = !opts.debug;
    } else if opts.debug {
        return Err("`--debug` belongs to `build --python-module`; programs are built like that without `--release`".to_string());
    }
    if !opts.test.is_empty() && positional.first().is_none_or(|c| c != "test") {
        return Err(
            "`--cases`, `--seed`, `--timeout`, `--only` and `--replay` belong to `test`"
                .to_string(),
        );
    }
    if opts.dry_run && positional.first().is_none_or(|c| c != "migrate") {
        return Err("`--dry-run` belongs to `migrate`".to_string());
    }
    let first = positional.first().map_or("", String::as_str);
    if first == "toolchain" {
        // At most one of the three.
        let fine = match args.get(2).map(String::as_str) {
            None => true,
            Some("--archive") => args.len() == 4 && opts.archive.is_some(),
            Some(_) => args.len() == 3 && (opts.if_needed || opts.again),
        };
        if positional != ["toolchain", "install"] || !fine {
            return Err(
                "use `scepter toolchain install [--archive <file> | --if-needed | --again]`"
                    .to_string(),
            );
        }
        opts.command = first.to_string();
        return Ok(opts);
    }
    if opts.archive.is_some() || opts.if_needed || opts.again {
        return Err(
            "`--archive`, `--if-needed` and `--again` belong to `toolchain install`".to_string(),
        );
    }
    if opts.clean != clean::What::Everything && first != "clean" {
        return Err("`--project` and `--legacy` belong to `clean`".to_string());
    }
    if first == "clean" || first == "cache" {
        // As with `migrate`: what is not understood must not delete anything.
        let options = usize::from(opts.clean != clean::What::Everything);
        let folders = positional.len() - 1;
        let fine = match first {
            "clean" => folders <= options && args.len() == 1 + folders + options,
            _ => args == ["cache", "info"],
        };
        if !fine {
            return Err(
                "use `scepter clean`, `scepter clean --project [folder]`, `scepter clean --legacy [folder]` or `scepter cache info`"
                    .to_string(),
            );
        }
        opts.command = first.to_string();
        opts.paths = positional[1..].to_vec();
        return Ok(opts);
    }
    if let Some((command, paths)) = positional.split_first()
        && command == "fmt"
    {
        if paths.is_empty() {
            return Err("`fmt` needs files or folders".to_string());
        }
        opts.command = command.clone();
        opts.paths = paths.to_vec();
        return Ok(opts);
    }
    if opts.check {
        return Err("`--check` belongs to `fmt`".to_string());
    }
    if let Some((command, paths)) = positional.split_first()
        && command == "migrate"
    {
        // Nothing else may be there: what is not understood must not become "rename everything here".
        if args.len() != 1 + paths.len() + usize::from(opts.dry_run) {
            return Err("`migrate` takes folders and `--dry-run`".to_string());
        }
        opts.command = command.clone();
        opts.paths = paths.to_vec();
        return Ok(opts);
    }
    if opts.profile && opts.use_profile {
        return Err("use either `--profile` or `--use-profile`".to_string());
    }
    if opts.profile_file.is_some() && !opts.profile && !opts.use_profile {
        return Err("`--profile-file` needs `--profile` or `--use-profile`".to_string());
    }
    if positional != ["tune"] && (opts.evolve.is_some() || opts.seconds.is_some()) {
        return Err("`--evolve` and `--seconds` belong to `tune`".to_string());
    }
    if positional == ["tune"] {
        opts.command = "tune".to_string();
        return Ok(opts);
    }
    let [command, file] = positional.as_slice() else {
        return Err(match positional.as_slice() {
            [file] if file.ends_with(".scep") => {
                format!("say what to do with it: `scepter run {file}`")
            }
            [c] if COMMANDS.contains(&c.as_str()) => {
                format!("`{c}` needs a file: `scepter {c} hello.scep`")
            }
            [_, file, more, ..] => format!(
                "one file at a time, and `{more}` is too much. For the program itself: `scepter run {file} -- {more}`"
            ),
            _ => "expected a command and a file: `scepter run hello.scep`".to_string(),
        });
    };
    opts.command = command.clone();
    opts.file = file.clone();
    Ok(opts)
}

/// Read a source file the way the prototype does: UTF-8, with `\r\n` and `\r` turned into `\n`,
/// and forward slashes in the displayed name so messages look the same on every platform.
fn read_source(path: &str) -> Result<Source, String> {
    let text = start::read_text(path)?;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    Ok(Source::new(&path.replace('\\', "/"), &text))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("scepter {VERSION}");
        return ExitCode::from(EXIT_OK);
    }
    if args.is_empty() {
        println!("{WELCOME}");
        return ExitCode::from(EXIT_USAGE);
    }
    if matches!(
        args.first().map(String::as_str),
        Some("--help" | "-h" | "help")
    ) {
        println!("{USAGE}");
        return ExitCode::from(EXIT_OK);
    }
    if args.first().is_some_and(|a| a == "explain") {
        return ExitCode::from(explain::run(&args[1..]));
    }
    if args.first().is_some_and(|a| a == "guide") {
        return ExitCode::from(guide::run(&args[1..]));
    }
    if args.first().is_some_and(|a| a == "doctor") {
        return match &args[1..] {
            [] => ExitCode::from(doctor::run(false)),
            [a] if a == "--json" => ExitCode::from(doctor::run(true)),
            _ => {
                eprintln!("error: use `scepter doctor [--json]`");
                ExitCode::from(EXIT_USAGE)
            }
        };
    }
    if args.first().is_some_and(|a| a == "lsp") {
        return ExitCode::from(scepter_lsp::run_stdio());
    }
    let opts = match parse_args(&args) {
        Ok(mut o) => {
            // A Scepter program that is part of the compiler.
            if o.command == "model-info" {
                o.program_args = vec![std::mem::replace(&mut o.file, MODEL_INFO.0.to_string())];
                o.command = "run".to_string();
                o.built_in = Some(MODEL_INFO.1);
            }
            if o.command == "tune" {
                o.file = TUNE.0.to_string();
                o.command = "run".to_string();
                o.release = true;
                o.built_in = Some(TUNE.1);
            }
            o
        }
        Err(msg) => {
            eprintln!("error: {msg}\n  = help: `scepter --help` lists all commands and options");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let pause = opts.pause;
    // The compiler is recursive (parser, checker, lowering). Like rustc, run it on a thread with a
    // big stack so deep (but legal) programs cannot overflow it. Memory is only committed on use.
    let worker = std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(move || run(&opts));
    let code = match worker.map(|h| h.join()) {
        Ok(Ok(code)) => code,
        _ => {
            eprintln!("error: internal compiler error (the compiler thread crashed)");
            EXIT_INTERNAL
        }
    };
    if pause {
        start::wait_for_a_key();
    }
    ExitCode::from(code)
}

fn run(opts: &Options) -> u8 {
    if let Some(kernel) = &opts.evolve {
        let seconds = opts.seconds.as_deref().unwrap_or("180");
        return match seconds.parse() {
            Ok(s) if s <= 86_400 => evolve::run(kernel, s, VERSION),
            _ => {
                eprintln!("error: `--seconds` needs a number of seconds, at most 86400");
                EXIT_USAGE
            }
        };
    }
    if opts.command == "fmt" {
        return format::run(&opts.paths, opts.check);
    }
    if opts.command == "migrate" {
        return migrate::run(&opts.paths, opts.dry_run);
    }
    if opts.command == "clean" {
        return clean::run(opts.clean, opts.paths.first().map(String::as_str));
    }
    if opts.command == "cache" {
        return clean::info();
    }
    if opts.command == "toolchain" {
        return toolchain::install(opts.archive.as_deref(), opts.if_needed, opts.again);
    }
    if !matches!(
        opts.command.as_str(),
        "run" | "build" | "check" | "test" | "emit-c" | "emit-llvm"
    ) {
        let known = COMMANDS.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let help = match suggest(&opts.command, &known) {
            Some(near) => format!("did you mean `{near}`?"),
            None => "`scepter --help` lists all commands and options".to_string(),
        };
        eprintln!(
            "error: unknown command `{}`\n  = help: {help}",
            opts.command
        );
        return EXIT_USAGE;
    }
    let read = match opts.built_in {
        Some(text) => Ok(Source::new(&opts.file, text)),
        None => read_source(&opts.file),
    };
    let source = match read {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("error: {msg}");
            return EXIT_USAGE;
        }
    };

    if let Some(error) = old_extension_error(&source.name) {
        eprintln!("{error}");
        return EXIT_COMPILE_ERROR;
    }

    let tokens = match lex(&source) {
        Ok(t) => t,
        Err(e) => return compile_error(&e.diagnostics, &source),
    };
    if opts.dump_tokens {
        println!("{}", dump_tokens(&tokens));
        return EXIT_OK;
    }
    if opts.dump_ast {
        match parse(tokens) {
            Ok(m) => println!("{}", dump_ast(&m)),
            Err(e) => return compile_error(&e.diagnostics, &source),
        }
        return EXIT_OK;
    }

    // The main file and everything it imports, merged into one module (P3-M1).
    let main_name = source.name.clone();
    let mut smap = SourceMap::new(source);
    let reader = |path: &[String]| read_module(path, &main_name);
    let module = match load_program(&mut smap, &reader) {
        Ok(m) => m,
        Err(e) => return compile_errors(&e.diagnostics, &smap),
    };
    let checked = match scepter_sema::check(&module) {
        Ok(c) => c,
        Err(e) => return compile_errors(&e.diagnostics, &smap),
    };
    if opts.dump_types {
        walk_exprs(&module, &mut |e| {
            println!(
                "{}:{:<4} {:<30} : {}",
                e.span.line,
                e.span.col,
                smap.slice(e.span),
                checked.ty(e)
            );
        });
        return EXIT_OK;
    }
    if opts.command == "check" && !opts.dump_sir && !opts.vizier_report {
        println!("ok");
        return EXIT_OK;
    }

    let testing = opts.command == "test";
    if testing && checked.properties.is_empty() {
        eprintln!(
            "error: there are no tests in {}\n  = help: write `@property_test` above a function that returns a `bool` (docs/testing.md)",
            opts.file
        );
        return EXIT_COMPILE_ERROR;
    }
    if opts.python_module.is_none()
        && !checked.has_main
        && !matches!(opts.command.as_str(), "check" | "test")
    {
        if !checked.properties.is_empty() {
            eprintln!(
                "error: there are only tests in {}
  = help: `scepter test \"{}\"` runs them",
                opts.file, opts.file
            );
            return EXIT_COMPILE_ERROR;
        }
        eprintln!(
            "error: {} has no `main`: with `@export` it is a module for Python\n  = help: `scepter build --python-module NAME \"{}\"` builds it",
            opts.file, opts.file
        );
        return EXIT_COMPILE_ERROR;
    }
    let doc = |span: scepter_syntax::source::Span| smap.for_span(span).doc_above(span.line);
    let mut program = match &opts.python_module {
        None if testing => scepter_ir::lower_tests(&module, &checked),
        None => scepter_ir::lower(&module, &checked),
        Some(_) => scepter_ir::lower_module(&module, &checked, &doc),
    };
    if program.exports.as_ref().is_some_and(Vec::is_empty) {
        eprintln!(
            "error: nothing in {} is for Python\n  = help: write `@export` above a function or a struct (docs/python-modules.md)",
            opts.file
        );
        return EXIT_COMPILE_ERROR;
    }
    let profile_file = opts.profile_file.clone().unwrap_or_else(|| {
        let name = std::path::Path::new(&opts.file);
        name.with_extension("profile").display().to_string()
    });
    let profile = if opts.use_profile {
        match fs::read_to_string(&profile_file) {
            Ok(text) => Some(text),
            Err(e) => {
                eprintln!(
                    "error: cannot read the profile {profile_file}: {e}\n\
                     A program built with `--profile` writes it when it runs."
                );
                return EXIT_USAGE;
            }
        }
    } else {
        None
    };
    let vizier = scepter_vizier::Options {
        memory: !opts.no_rc_opt,
        fuse: !opts.no_fuse,
        // For bench/phase6/overflow.py: what would it cost without the pass for loops?
        overflow: opts.release
            && opts.overflow_checks
            && std::env::var("SCEPTER_OVERFLOW").is_err_and(|_| true),
        profile,
    };
    let report = match scepter_vizier::run(&mut program, &vizier) {
        Ok(r) => r,
        Err(scepter_vizier::Error::NoDerivative(d)) => return compile_errors(&d, &smap),
        Err(scepter_vizier::Error::Profile(why)) => {
            eprintln!("error: {profile_file}: {why}");
            return EXIT_USAGE;
        }
        Err(scepter_vizier::Error::Internal(problems)) => {
            return internal_error("the optimizer (Vizier) failed", &problems);
        }
    };
    if let Some((found, ran)) = report.found
        && (found < ran || opts.verbose)
    {
        eprintln!(
            "scepter: {found} of the {ran} functions that ran are still as they were in {profile_file}"
        );
    }
    let counting = opts.profile.then(|| scepter_ir::profile::Counting {
        names: scepter_vizier::profile::names(&program),
        file: profile_file.clone(),
    });
    if opts.vizier_report {
        eprint!("{report}");
        if opts.command == "check" && !opts.dump_sir {
            return EXIT_OK;
        }
    }
    if opts.dump_sir {
        print!("{}", program.dump());
        return EXIT_OK;
    }

    let c_options = CodegenOptions {
        debug_lines: opts.debug_lines,
        version: VERSION.to_string(),
        profile: counting.clone(),
        module: python_module(opts, &smap),
        deep: deep_functions(&program, opts),
        recovers: recovers(opts),
    };
    let c_source = generate(&program, &smap, &c_options);
    if opts.command == "emit-c" {
        print!("{c_source}");
        if let Some(k) = scepter_codegen_c::kernels(&program) {
            print!(
                "
/* ==== kernels.c ==== */
{k}"
            );
        }
        return EXIT_OK;
    }

    let compiler = match cc::detect(opts.cc.as_deref()) {
        Ok(c) => c,
        Err(msg) => {
            if opts.command == "emit-llvm" {
                // Printing the IR needs no compiler (the module just has no target triple).
                let ir = llvm_output(&program, &smap, opts, None, None, counting);
                print!("{}", ir.ir);
                return EXIT_OK;
            }
            eprintln!("error: {msg}");
            return EXIT_INTERNAL;
        }
    };
    let mode = Mode {
        release: opts.release,
        overflow: opts.release && opts.overflow_checks,
        unchecked: opts.unchecked,
        // The variable is for tests, which then need no option of their own.
        portable: opts.portable || std::env::var("SCEPTER_PORTABLE").is_ok_and(|v| v == "1"),
        module: opts.python_module.is_some(),
        test: testing,
    };
    // LLVM is the default where it is fast: the C compiler is clang (it compiles the IR) and lld is
    // there for link-time optimization (without LTO the C helpers stay calls, slower than C).
    let backend = opts
        .backend
        .clone()
        .or_else(|| std::env::var("SCEPTER_BACKEND").ok())
        .unwrap_or_else(|| {
            if compiler.kind == CcKind::Clang && build::have_lld() {
                "llvm"
            } else {
                "c"
            }
            .to_string()
        });
    if (backend == "llvm" || opts.command == "emit-llvm") && compiler.kind != CcKind::Clang {
        eprintln!(
            "error: the LLVM back end needs clang as the C compiler (found {})",
            compiler.describe()
        );
        return EXIT_INTERNAL;
    }
    let target = compiler.target();
    // Release builds use -march=native (not with zig cc): give the IR the helpers' CPU attributes.
    let fn_attrs = if opts.release && !mode.portable && compiler.kind == CcKind::Clang {
        compiler.native_attrs()
    } else {
        None
    };
    let llvm = (backend == "llvm" || opts.command == "emit-llvm").then(|| {
        llvm_output(
            &program,
            &smap,
            opts,
            Some(target.clone()),
            fn_attrs,
            counting,
        )
    });
    if opts.command == "emit-llvm" {
        print!("{}", llvm.as_ref().map_or("", |o| o.ir.as_str()));
        return EXIT_OK;
    }
    let sources: Vec<(&str, &str)> = match &llvm {
        Some(o) => vec![
            ("prog.ll", o.ir.as_str()),
            ("helpers.c", o.helpers.as_str()),
        ],
        None => vec![("prog.c", c_source.as_str())],
    };
    // Release builds of the LLVM back end link with LTO when lld is there, so the C helpers are
    // inlined into the IR's functions.
    let lto = llvm.is_some() && opts.release && !target.contains("msvc") && build::have_lld();
    let tensors = scepter_codegen_c::uses_tensors(&program).then(|| build::Tensors {
        kernels: scepter_codegen_c::kernels(&program),
        gpu: scepter_codegen_c::uses_device(&program),
    });
    let python = scepter_codegen_c::uses_python(&program);
    if opts.built_in.is_none() {
        clean::notice(std::path::Path::new(&opts.file));
    }
    let make = || {
        let made = build(
            &sources,
            &compiler,
            &mode,
            VERSION,
            opts.verbose,
            lto,
            build::Needs {
                tensors: tensors.as_ref(),
                python,
            },
        );
        if let Ok(b) = &made
            && opts.built_in.is_none()
        {
            cache::built_from(&b.dir, std::path::Path::new(&opts.file));
        }
        made
    };
    // Between the building and the use somebody may empty the cache: then once more.
    let mut again = true;
    loop {
        let built = match make() {
            Ok(b) => b,
            Err(msg) => {
                eprintln!("error: {msg}");
                return EXIT_INTERNAL;
            }
        };
        let done = if opts.command == "build" {
            finish_build(opts, &built, &c_source)
        } else {
            run_program(opts, &built).map(|code| {
                // Windows has larger ones than a byte, and they must not become 0.
                u8::try_from(code).unwrap_or_else(|_| {
                    if opts.pause {
                        start::wait_for_a_key();
                    }
                    std::process::exit(code)
                })
            })
        };
        match done {
            Ok(code) => return code,
            Err(_) if again && !built.exe.exists() => again = false,
            Err(msg) => {
                eprintln!("error: {msg}");
                return EXIT_INTERNAL;
            }
        }
    }
}

/// `scepter run`: start the program and wait for it. Err: it did not start.
fn run_program(opts: &Options, built: &build::Built) -> Result<i32, String> {
    // For tests on processors that are not there: what starts the program, for example Intel's emulator.
    let with = std::env::var("SCEPTER_RUN_WITH").unwrap_or_default();
    let mut words = with.split_whitespace();
    let mut program = match words.next() {
        Some(first) => {
            let mut c = Command::new(first);
            c.args(words).arg(&built.exe);
            c
        }
        None => Command::new(&built.exe),
    };
    program.args(&opts.program_args);
    let mut again = String::new();
    if opts.command == "test" {
        // Only what stands on the command line counts.
        for name in ["CASES", "SEED", "TIMEOUT", "REPLAY", "ONLY", "BEHIND"] {
            program.env_remove(format!("SCEPTER_TEST_{name}"));
        }
        program.envs(opts.test.iter().map(|(n, v)| (n, v)));
        // For the line that says how to run one case again.
        let quote = if opts.file.contains(' ') {
            '"'.to_string()
        } else {
            String::new()
        };
        let release = match (opts.release, opts.overflow_checks) {
            (true, true) => " --release --overflow-checks",
            (true, false) => " --release",
            _ => "",
        };
        again = format!("{quote}{}{quote}{release}", opts.file);
        program.env("SCEPTER_TEST_FILE", &again);
    }
    if opts.gpu_report {
        program.env("SCEPTER_GPU_REPORT", "1");
    }
    // Modules of Python next to the program are found, as when Python runs a file.
    let folder = std::path::Path::new(&opts.file).parent();
    if let Some(folder) = folder.and_then(|f| {
        std::path::absolute(if f.as_os_str().is_empty() {
            std::path::Path::new(".")
        } else {
            f
        })
        .ok()
    }) {
        program.env("SCEPTER_SOURCE_DIR", folder);
    }
    if opts.verbose {
        program.env("SCEPTER_VERBOSE", "1");
    }
    if opts.command == "test" {
        return tests::run(&mut program, &built.exe, &again, opts);
    }
    let status = program
        .status()
        .map_err(|e| start::cannot_start(&built.exe, &e))?;
    Ok(start::ended(status))
}

/// `scepter build`: put the executable where the user asked, and the C beside it if asked.
fn llvm_output(
    program: &scepter_ir::Program,
    smap: &SourceMap,
    opts: &Options,
    triple: Option<String>,
    fn_attrs: Option<String>,
    profile: Option<scepter_ir::profile::Counting>,
) -> scepter_codegen_llvm::Output {
    let lo = scepter_codegen_llvm::Options {
        version: VERSION.to_string(),
        release: opts.release,
        overflow: opts.overflow_checks,
        unchecked: opts.unchecked,
        triple: triple.filter(|t| !t.is_empty()),
        fn_attrs,
        profile,
        module: python_module(opts, smap),
        deep: deep_functions(program, opts),
        recovers: recovers(opts),
    };
    scepter_codegen_llvm::generate(program, smap, &lo)
}

/// Does the program go on after an error? In C: SCT_RECOVER.
fn recovers(opts: &Options) -> bool {
    opts.python_module.is_some() || opts.command == "test"
}

/// A recursion without an end must not take Python, or the other tests, with it. Debug builds count the calls anyway.
fn deep_functions(program: &scepter_ir::Program, opts: &Options) -> Vec<bool> {
    if opts.release && recovers(opts) {
        scepter_vizier::inline::recursive(program)
    } else {
        Vec::new()
    }
}

/// The name of a module for Python, and the comment at the top of its file.
fn python_module(opts: &Options, smap: &SourceMap) -> Option<(String, String)> {
    let name = opts.python_module.clone()?;
    let main = smap.main();
    let line = |n: usize| main.line_text(n).trim().to_string();
    let top: Vec<String> = (1..=main.line_count())
        .map(line)
        .take_while(|l| l.starts_with('#'))
        .map(|l| l.trim_start_matches('#').trim().to_string())
        .collect();
    Some((name, top.join("\n")))
}

fn finish_build(opts: &Options, built: &build::Built, c_source: &str) -> Result<u8, String> {
    let file = opts.python_module.as_ref().map(|name| {
        // The name with `abi3` works in every version of Python; Windows has no such mark.
        format!("{name}{}", if cfg!(windows) { ".pyd" } else { ".abi3.so" })
    });
    let out: PathBuf = match &opts.output {
        Some(o) if file.is_some() && std::path::Path::new(o).is_dir() => {
            std::path::Path::new(o).join(file.unwrap_or_default())
        }
        None if file.is_some() => PathBuf::from(file.unwrap_or_default()),
        Some(o) => PathBuf::from(o),
        None => {
            let stem = std::path::Path::new(&opts.file)
                .file_stem()
                .map_or_else(|| "a".to_string(), |s| s.to_string_lossy().into_owned());
            PathBuf::from(format!("{stem}{}", exe_suffix()))
        }
    };
    fs::copy(&built.exe, &out).map_err(|e| start::cannot_copy(&built.exe, &out, &e))?;
    if opts.keep_c {
        let c_path = out.with_extension("c");
        let dir = c_path.parent().map(PathBuf::from).unwrap_or_default();
        for (path, text) in [
            (c_path.clone(), c_source),
            (
                dir.join("scepter_rt.h"),
                &*runtime_text("scepter_rt.h", RUNTIME_H),
            ),
            (
                dir.join("scepter_rt.c"),
                &*runtime_text("scepter_rt.c", RUNTIME_C),
            ),
        ] {
            fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        }
    }
    if opts.verbose {
        eprintln!(
            "scepter: built {}{}",
            out.display(),
            if built.cached { " (cached)" } else { "" }
        );
    }
    Ok(EXIT_OK)
}

/// A bug in the compiler itself, not in the user's program.
fn internal_error(what: &str, problems: &[String]) -> u8 {
    eprintln!("internal compiler error: {what}");
    for p in problems {
        eprintln!("  {p}");
    }
    EXIT_INTERNAL
}

fn compile_errors(diagnostics: &[Diagnostic], smap: &SourceMap) -> u8 {
    eprint!(
        "{}",
        smap.render_all(&beginners::improve_all(diagnostics, smap))
    );
    explain::offer(diagnostics);
    EXIT_COMPILE_ERROR
}

/// Find an imported module: `std.*` from the standard library built into the compiler, anything
/// else next to the main file.
fn read_module(path: &[String], main_name: &str) -> Result<(String, String), String> {
    let shown = shown_name(path, main_name);
    if is_library(path) {
        return stdlib::find(&shown)
            .map(|text| (shown.clone(), text.to_string()))
            .ok_or(shown);
    }
    match start::read_text(&shown) {
        Ok(text) => Ok((shown, text)),
        // It is there: then say why it is of no use.
        Err(why) if std::path::Path::new(&shown).is_file() => {
            let why = why.lines().next().unwrap_or("").to_string();
            Err(format!("{shown} that is good ({why})"))
        }
        Err(_) => {
            let there = |name: &str| std::path::Path::new(name).is_file();
            let gone = !there(&shown);
            Err(missing(shown, |old| gone && there(old)))
        }
    }
}

pub(crate) fn compile_error(diagnostics: &[Diagnostic], source: &Source) -> u8 {
    let better: Vec<_> = diagnostics
        .iter()
        .map(|d| beginners::improve(d, source))
        .collect();
    eprint!("{}", render_all(&better, source));
    explain::offer(diagnostics);
    EXIT_COMPILE_ERROR
}

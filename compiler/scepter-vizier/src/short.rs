//! Which functions of a module for Python are over in no time?
//!
//! While a function of a module runs, Python's lock is given back, so that other threads of Python can go on. That costs 70 ns: more
//! than a function that only adds two numbers. So a function keeps the lock if it has no loops, does nothing that waits, and calls only
//! functions like that. How it was found out is not seen anywhere: a function that is not known to be short gives the lock back.

use std::collections::HashMap;

use scepter_ir::{Builtin, Const, Func, FuncId, Inst, Local, LocalId, Program, Runs};
use scepter_sema::{Prim, Type};

/// So many instructions at most, with those of the functions that it calls: about a microsecond.
const MOST: usize = 300;

/// Tell the runtime about every call of a short function: its first argument is 1 (`sct_py_run`).
pub fn keep_the_lock(p: &mut Program) {
    let guarded = |f: &Func| f.runs == Runs::Guarded && f.par_body;
    if !p.funcs.iter().any(guarded) {
        return;
    }
    let mut known = HashMap::new();
    let ids: Vec<FuncId> = (0..p.funcs.len() as FuncId)
        .filter(|i| guarded(&p.funcs[*i as usize]))
        .filter(|i| cost(p, *i, &mut known).is_some_and(|n| n <= MOST))
        .collect();
    for f in &mut p.funcs {
        for b in &mut f.blocks {
            let mut at = 0;
            while at < b.insts.len() {
                if let Inst::Call { func, args, .. } = &mut b.insts[at]
                    && ids.contains(func)
                {
                    let dst = f.locals.len() as LocalId;
                    args[0] = dst;
                    f.locals.push(Local {
                        name: String::new(),
                        ty: Type::Prim(Prim::I64),
                        is_temp: true,
                    });
                    let value = Const::Int(1);
                    b.insts.insert(at, Inst::Const { dst, value });
                    at += 1;
                }
                at += 1;
            }
        }
    }
}

/// How many instructions it runs at most, or None if nobody knows.
fn cost(p: &Program, id: FuncId, known: &mut HashMap<FuncId, Option<usize>>) -> Option<usize> {
    if let Some(n) = known.get(&id) {
        return *n;
    }
    known.insert(id, None); // what calls itself is not short
    let f = &p.funcs[id as usize];
    let n = if has_loop(f) { None } else { body(p, f, known) };
    known.insert(id, n);
    n
}

fn body(p: &Program, f: &Func, known: &mut HashMap<FuncId, Option<usize>>) -> Option<usize> {
    let mut sum = 0;
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        sum += match i {
            Inst::Call { func, .. } if !p.funcs[*func as usize].par_body => cost(p, *func, known)?,
            _ if quick(p, f, i) => 1,
            _ => return None,
        };
        if sum > MOST {
            return None;
        }
    }
    Some(sum)
}

fn has_loop(f: &Func) -> bool {
    // 1: on the way that is looked at, 2: done
    fn visit(f: &Func, b: usize, state: &mut [u8]) -> bool {
        if state[b] != 0 {
            return state[b] == 1;
        }
        state[b] = 1;
        let next = scepter_ir::successors(&f.blocks[b].term);
        let again = next.iter().any(|n| visit(f, *n as usize, state));
        state[b] = 2;
        again
    }
    f.blocks.len() > MOST || (!f.blocks.is_empty() && visit(f, 0, &mut vec![0; f.blocks.len()]))
}

fn quick(p: &Program, f: &Func, i: &Inst) -> bool {
    let small = |l: &LocalId| small(p, f.ty(*l), 0);
    let number =
        |l: &LocalId| matches!(f.ty(*l), Type::Prim(t) if !matches!(t, Prim::Str | Prim::Py));
    match i {
        Inst::Const { .. }
        | Inst::Copy { .. }
        | Inst::GetField { .. }
        | Inst::ListGet { .. }
        | Inst::EnumTag { .. }
        | Inst::EnumPayload { .. }
        | Inst::NewStruct { .. }
        | Inst::NewEnum { .. }
        | Inst::LoadGlobal { .. }
        | Inst::Wrapping { .. }
        | Inst::Suspect { .. }
        | Inst::Dup { .. }
        | Inst::Move { .. }
        | Inst::Forget { .. } => true,
        Inst::Unary { src, .. } => number(src),
        Inst::Convert { dst, src, .. } => number(src) && number(dst),
        Inst::Binary { lhs, .. } => number(lhs),
        Inst::Builtin { which, args, .. } => match which {
            // Of a text it counts the letters.
            Builtin::Len => args.iter().all(|a| *f.ty(*a) != Type::Prim(Prim::Str)),
            Builtin::Abs | Builtin::Min | Builtin::Max | Builtin::Sqrt => args.iter().all(number),
            Builtin::Print | Builtin::Str => false,
        },
        Inst::Intrinsic { name, .. } => MATHS.contains(&name.as_str()),
        // The old value goes, and with it everything that only it had.
        Inst::Drop { src } => small(src),
        Inst::SetField { value, .. } | Inst::ListSet { value, .. } => small(value),
        // The result, into the list that is there for it.
        Inst::ListAppend { list, .. } => f.runs == Runs::Guarded && f.params.last() == Some(list),
        Inst::Py { op, .. } => op.starts_with("keep_"),
        _ => false,
    }
}

/// Is there never more in it than a few values?
fn small(p: &Program, t: &Type, depth: usize) -> bool {
    let all = |mut ts: std::slice::Iter<Type>| ts.all(|t| small(p, t, depth + 1));
    match t {
        Type::Prim(t) => *t != Prim::Py, // its end can run code of Python
        Type::Struct(name) if depth < 4 => p
            .structs
            .iter()
            .any(|s| s.name == *name && s.fields.iter().all(|f| small(p, &f.1, depth + 1))),
        Type::Enum(name) if depth < 4 => p
            .enums
            .iter()
            .any(|e| e.name == *name && e.variants.iter().all(|v| all(v.1.iter()))),
        _ => false,
    }
}

/// They only compute.
const MATHS: [&str; 12] = [
    "__sin", "__cos", "__tan", "__asin", "__acos", "__atan", "__atan2", "__exp", "__log",
    "__log10", "__floor", "__ceil",
];

#[cfg(test)]
mod tests {
    use super::*;
    use scepter_syntax::{lexer::lex, parser::parse, source::Source};

    /// The functions with `@export` that keep the lock.
    fn short(text: &str) -> Vec<String> {
        let module = parse(lex(&Source::new("t.scep", text)).unwrap()).unwrap();
        let checked =
            scepter_sema::check(&module).unwrap_or_else(|e| panic!("{:?}", e.diagnostics));
        let mut p = scepter_ir::lower_module(&module, &checked, &|_| String::new());
        let opts = crate::Options {
            memory: true,
            fuse: true,
            overflow: false,
            profile: None,
        };
        assert!(crate::run(&mut p, &opts).is_ok());
        let mut out = Vec::new();
        for e in p.exports.as_ref().unwrap() {
            let f = &p.funcs[e.func as usize];
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                let Inst::Call { func, args, .. } = i else {
                    continue;
                };
                let one = |i: &Inst| matches!(i, Inst::Const { dst, value: Const::Int(1) } if *dst == args[0]);
                let keeps = f.blocks.iter().flat_map(|b| &b.insts).any(one);
                if p.funcs[*func as usize].runs == Runs::Guarded && keeps {
                    out.push(e.name.clone());
                }
            }
        }
        out
    }

    #[test]
    fn a_function_that_computes_a_few_numbers_is_short() {
        let text = r#"
struct P:
    x: f64
    name: str

def twice(x: f64) -> f64:
    return x * 2.0

@export
def nothing():
    pass

@export
def two(x: f64) -> f64:
    if x < 0.0:
        return 0.0
    return twice(__sin(x)) + twice(sqrt(x))

@export
def first(xs: list[i64]) -> i64:
    return xs[0] if len(xs) > 0 else -1

@export
def made(x: f64) -> f64:
    p = P(x, "a")
    p.x = 3.0
    return p.x
"#;
        assert_eq!(short(text), ["nothing", "two", "first", "made"]);
    }

    #[test]
    fn what_may_take_time_is_not() {
        let text = r#"
struct Many:
    xs: list[i64]

def again(n: i64) -> i64:
    return 0 if n == 0 else again(n - 1)

def a(x: i64) -> i64:
    return ((x * 3 + 1) * 5 + x) * 7 + x

def b(x: i64) -> i64:
    return a(a(a(a(x))))

def c(x: i64) -> i64:
    return b(b(b(b(x))))

def d(x: i64) -> i64:
    return c(c(c(c(x))))

@export
def loop(n: i64) -> i64:
    t = 0
    while t * t < n:
        t += 1
    return t

@export
def recursion(n: i64) -> i64:
    return again(n)

@export
def too_much(x: i64) -> i64:
    return d(x)

@export
def waits():
    __sleep_ms(1)

@export
def prints(x: i64):
    print(x)

@export
def grows(a: str) -> str:
    return a + a

@export
def ends(xs: list[i64]):
    m = Many(xs)
    m.xs = [3]

@export
def letters(a: str) -> i64:
    return len(a)

@export
def python(f: py) -> i64:
    return int(f(1))

@export
def fine(x: i64) -> i64:
    return a(x)
"#;
        assert_eq!(short(text), ["fine"]);
    }
}

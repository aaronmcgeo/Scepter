//! Tests for the lowering's shape, the passes and the validator.

use scepter_ir::{Const, Inst, Program, Term, lower, validate};
use scepter_sema::check;
use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;
use scepter_vizier::optimize;

fn lowered(text: &str) -> Program {
    let module = parse(lex(&Source::new("t.scep", text)).unwrap()).unwrap();
    let checked = check(&module).unwrap_or_else(|e| panic!("{:?}", e.diagnostics));
    lower(&module, &checked)
}

fn optimized(text: &str) -> Program {
    let mut p = lowered(text);
    optimize(&mut p).unwrap_or_else(|e| panic!("{e:#?}"));
    p
}

fn main_of(p: &Program) -> &scepter_ir::Func {
    &p.funcs[p.main as usize]
}

fn count(p: &Program, pred: impl Fn(&Inst) -> bool) -> usize {
    p.funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .filter(|i| pred(i))
        .count()
}

#[test]
fn lowering_validates() {
    let p = lowered(
        "def f(x: i64) -> i64:\n    if x > 0:\n        return x\n    return 0 - x\ndef main():\n    print(f(3))\n",
    );
    validate(&p).unwrap();
    assert_eq!(p.funcs.len(), 2);
    assert_eq!(p.funcs[p.main as usize].name, "main");
}

#[test]
fn constants_are_folded() {
    let p = optimized("def main():\n    x = 1 + 2 * 3\n    print(x)\n");
    assert_eq!(
        count(&p, |i| matches!(i, Inst::Binary { .. })),
        0,
        "{}",
        p.dump()
    );
    assert!(
        count(&p, |i| matches!(
            i,
            Inst::Const {
                value: Const::Int(7),
                ..
            }
        )) >= 1
    );
}

#[test]
fn an_overflow_is_not_folded_away() {
    // 200u8 + 100 does not fit a u8: the instruction must stay so the program fails at run time.
    let p = optimized("def main():\n    x: u8 = 200\n    y = x + 100\n    print(y)\n");
    assert_eq!(count(&p, |i| matches!(i, Inst::Binary { .. })), 1);
    let q = optimized("def main():\n    x: u8 = 200 + 100\n    print(x)\n");
    assert_eq!(
        count(&q, |i| matches!(i, Inst::Binary { .. })),
        1,
        "{}",
        q.dump()
    );
}

#[test]
fn division_is_never_folded() {
    let p = optimized("def main():\n    x = 1 // 0\n    print(x)\n");
    assert_eq!(count(&p, |i| matches!(i, Inst::Binary { .. })), 1);
}

#[test]
fn a_branch_on_a_constant_becomes_a_jump_and_the_dead_arm_disappears() {
    let p = optimized("def main():\n    if True:\n        print(1)\n    else:\n        print(2)\n");
    let main = main_of(&p);
    assert_eq!(main.blocks.len(), 1, "{}", p.dump());
    assert_eq!(count(&p, |i| matches!(i, Inst::Builtin { .. })), 1);
}

#[test]
fn code_after_return_is_removed() {
    let p = optimized("def f() -> i64:\n    return 1\n    print(2)\ndef main():\n    print(f())\n");
    let f = &p.funcs[0];
    assert_eq!(f.blocks.len(), 1);
    assert!(matches!(f.blocks[0].term, Term::Return(Some(_))));
    assert_eq!(count(&p, |i| matches!(i, Inst::Builtin { .. })), 1); // only main's print
}

#[test]
fn blocks_are_merged() {
    let p = optimized("def main():\n    x = 1\n    if x == 1:\n        print(1)\n    print(2)\n");
    // entry, then, join: fewer than the lowering's raw blocks (entry, then, else, join)
    assert!(main_of(&p).blocks.len() <= 3, "{}", p.dump());
}

#[test]
fn unused_results_are_dropped() {
    let p = optimized("def f() -> i64:\n    return 1\ndef main():\n    f()\n    1 + 2\n");
    assert!(
        count(&p, |i| matches!(i, Inst::Call { dst: Some(_), .. })) == 0,
        "{}",
        p.dump()
    );
}

#[test]
fn match_on_an_enum_is_a_switch() {
    let p = optimized(
        "enum E:\n    A\n    B(i64)\n    C\ndef f(e: E) -> i64:\n    match e:\n        case A:\n            return 1\n        case B(n):\n            return n\n        case C:\n            return 3\ndef main():\n    print(f(E.A))\n",
    );
    let has_switch = p
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .any(|b| matches!(&b.term, Term::Switch { cases, .. } if cases.len() == 3));
    assert!(has_switch, "{}", p.dump());
}

#[test]
fn constants_and_the_start_up_function() {
    let p = lowered(
        "N: i64 = 5\nM: list[i64] = [1, 2]\ndef main():\n    print(N)\n    print(len(M))\n",
    );
    assert_eq!(p.globals.len(), 2);
    assert!(p.globals[0].literal.is_some());
    assert!(p.globals[1].literal.is_none());
    assert!(p.init.is_some());
}

// ---- the validator catches a broken program ----

#[test]
fn the_validator_rejects_a_read_before_assignment() {
    let mut p = lowered("def main():\n    x = 1\n    print(x)\n");
    let f = &mut p.funcs[0];
    f.blocks[0]
        .insts
        .retain(|i| !matches!(i, Inst::Const { .. }));
    let err = validate(&p).unwrap_err();
    assert!(
        err.iter().any(|e| e.contains("read before it is assigned")),
        "{err:?}"
    );
}

#[test]
fn the_validator_rejects_a_type_mismatch() {
    let mut p = lowered("def main():\n    x = 1\n    y = 2.5\n    print(x)\n    print(y)\n");
    let f = &mut p.funcs[0];
    // `y = 2.5` copies an f64 constant into y; make it copy x (an i64) instead.
    let (x, y) = (
        f.locals.iter().position(|l| l.name == "x").unwrap() as u32,
        f.locals.iter().position(|l| l.name == "y").unwrap() as u32,
    );
    f.blocks[0].insts.push(Inst::Copy { dst: y, src: x });
    let err = validate(&p).unwrap_err();
    assert!(
        err.iter()
            .any(|e| e.contains("copy between different types")),
        "{err:?}"
    );
}

#[test]
fn the_validator_rejects_a_bad_jump() {
    let mut p = lowered("def main():\n    print(1)\n");
    p.funcs[0].blocks[0].term = Term::Jump(99);
    assert!(
        validate(&p)
            .unwrap_err()
            .iter()
            .any(|e| e.contains("does not exist"))
    );
}

#[test]
fn loops_pass_the_validator_after_every_pass() {
    optimized(
        "def main():\n    total = 0\n    for i in range(10):\n        if i % 2 == 0:\n            continue\n        total += i\n    while total > 3:\n        total -= 1\n        if total == 5:\n            break\n    print(total)\n",
    );
}

fn with_rc(text: &str) -> Program {
    let mut p = optimized(text);
    scepter_vizier::insert_rc(&mut p);
    validate(&p).unwrap_or_else(|e| panic!("{e:#?}"));
    p
}

#[test]
fn rc_leaves_plain_values_alone() {
    let p = with_rc("def main():\n    x = 1 + 2\n    print(x * 3)\n");
    assert_eq!(
        count(&p, |i| matches!(i, Inst::Dup { .. } | Inst::Drop { .. })),
        0
    );
}

#[test]
fn rc_drops_an_overwritten_string_and_everything_at_return() {
    let p = with_rc("def main():\n    s = \"a\"\n    s = s + \"b\"\n    print(s)\n");
    let main = main_of(&p);
    let dump = p.dump();
    // `s` is dropped before each assignment (the old value) and once more at the return.
    let s = main.locals.iter().position(|l| l.name == "s").unwrap() as scepter_ir::LocalId;
    let drops_of_s = main
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(i, Inst::Drop { src } if *src == s))
        .count();
    assert_eq!(drops_of_s, 3, "{dump}");
}

#[test]
fn rc_dups_parameters_reads_and_stored_values() {
    let p = with_rc(
        "struct B:\n    s: str\ndef get(b: B) -> str:\n    return b.s\ndef main():\n    t = \"x\"\n    b = B(t)\n    print(get(b))\n",
    );
    let get = p.funcs.iter().find(|f| f.name == "get").unwrap();
    let dups = get
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(i, Inst::Dup { .. }))
        .count();
    // One for the parameter on entry, one for the field read.
    assert_eq!(dups, 2, "{}", p.dump());
    // The returned value is moved out, so the caller owns exactly one reference.
    let Term::Return(Some(r)) = get
        .blocks
        .iter()
        .find_map(|b| match b.term {
            Term::Return(v) => Some(Term::Return(v)),
            _ => None,
        })
        .unwrap()
    else {
        panic!()
    };
    assert!(
        get.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .all(|i| !matches!(i, Inst::Drop { src } if *src == r))
    );
}

/// The operations of Python in each function, in order.
fn python(text: &str) -> Vec<&'static str> {
    let mut p = lowered(text);
    let opts = scepter_vizier::Options {
        memory: true,
        fuse: true,
        overflow: false,
        profile: None,
    };
    assert!(scepter_vizier::run(&mut p, &opts).is_ok());
    let insts = p
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts);
    let op = |i: &Inst| match i {
        Inst::Py { op, .. } => Some(*op),
        Inst::Builtin { .. } => Some("print"),
        _ => None,
    };
    insts.filter_map(op).collect()
}

#[test]
fn the_lock_of_python_is_taken_once_for_a_row_of_operations() {
    let ops = python(
        "from python import math\n\ndef main():\n    x = float(math.sqrt(2.0))\n    print(x)\n    print(int(math.pi))\n",
    );
    let main = [
        "hold",
        "attr",
        "from_float",
        "call",
        "to_float",
        "let_go",
        "print", // sqrt(2.0)
        "hold",
        "attr",
        "to_int",
        "let_go",
        "print", // pi
        "import",
    ];
    assert_eq!(ops, main);
}

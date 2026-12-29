//! `scepter test` (DQ-79, docs/testing.md): a `main` that runs every property. Its values are drawn by type, all from one list of
//! numbers in the runtime (runtime/testing/sct_test.c), which can then make a failure smaller without knowing any type.

use scepter_sema::{Dim, Prim};

use super::*;

const I64: Type = Type::Prim(Prim::I64);
const F64: Type = Type::Prim(Prim::F64);
const BOOL: Type = Type::Prim(Prim::Bool);
const STR: Type = Type::Prim(Prim::Str);
const NONE: Type = Type::Prim(Prim::None);

/// The sizes of the dimensions with a name, which all parameters of a test share.
type Sizes = HashMap<String, LocalId>;

/// The new `main`. `runs`: the file has statements at the top level, which come first, as if it were imported.
pub(super) fn tests<'a>(sh: &'a Shared<'a>, runs: bool) -> FuncId {
    let loc = Span::default();
    let mut main = FnLower::new(sh);
    if runs {
        main.emit(Inst::Call {
            dst: None,
            func: sh.func_ids["main"],
            args: vec![],
            loc,
        });
    }
    for p in &sh.checked.properties {
        let body = test(sh, p);
        let name = main.konst(STR, Const::Str(p.name.clone()));
        let cases = main.konst(I64, Const::Int(i128::from(p.cases)));
        let seed = main.konst(I64, Const::Int(i128::from(p.seed)));
        main.runtime("__test_next", NONE, vec![name, cases, seed]);
        let (from, to) = (
            main.konst(I64, Const::Int(0)),
            main.konst(I64, Const::Int(1)),
        );
        main.emit(Inst::Call {
            dst: None,
            func: body,
            args: vec![from, to],
            loc,
        });
    }
    main.runtime("__test_done", NONE, vec![]);
    main.terminate(Term::Return(None));
    add(sh, main.into_func("tests.", vec![], NONE, loc))
}

fn add(sh: &Shared, f: Func) -> FuncId {
    let mut extra = sh.extra.borrow_mut();
    extra.push(f);
    (sh.func_ids.len() + extra.len() - 1) as FuncId
}

/// `fn(lo, hi)`: one case of a property.
fn test<'a>(sh: &'a Shared<'a>, p: &scepter_sema::Property) -> FuncId {
    let loc = Span::default();
    let mut f = FnLower::new(sh);
    let params = vec![f.temp(I64), f.temp(I64)];
    let mut sizes = Sizes::new();
    let mut args = Vec::new();
    for (_, t) in &p.params {
        args.push(f.draw(t, &mut sizes));
    }
    // For the case that is shown in the end
    let showing = f.runtime("__test_showing", BOOL, vec![]);
    let (show, go) = (f.new_block(), f.new_block());
    f.branch(showing, show, go);
    f.cur = show;
    for ((name, _), v) in p.params.iter().zip(&args) {
        let name = f.konst(STR, Const::Str(name.clone()));
        // A text is shown as in a list, with quotes and `\n`: `["a"]` without the brackets.
        let shown = match f.local_ty(*v) == STR {
            true => {
                let dst = f.temp(Type::list(STR));
                f.emit(Inst::NewList {
                    dst,
                    elems: vec![*v],
                });
                dst
            }
            false => *v,
        };
        let mut text = f.temp(STR);
        f.emit(Inst::Builtin {
            dst: Some(text),
            which: Builtin::Str,
            args: vec![shown],
            loc,
        });
        if shown != *v {
            let size = f.runtime("__str_byte_len", I64, vec![text]);
            let one = f.konst(I64, Const::Int(1));
            let end = f.temp(I64);
            f.emit(Inst::Binary {
                dst: end,
                op: BinOp::Sub,
                lhs: size,
                rhs: one,
                loc,
            });
            text = f.runtime("__str_slice", STR, vec![text, one, end]);
        }
        f.runtime("__test_show", NONE, vec![name, text]);
    }
    f.jump_to(go, go);
    let good = f.temp(BOOL);
    f.emit(Inst::Call {
        dst: Some(good),
        func: sh.func_ids.get(&p.name).copied().unwrap_or(0),
        args,
        loc,
    });
    let (bad, end) = (f.new_block(), f.new_block());
    f.branch(good, end, bad);
    f.cur = bad;
    f.runtime("__test_fail", NONE, vec![]);
    f.jump_to(end, end);
    f.terminate(Term::Return(None));
    let mut made = f.into_func(&format!("test.{}", p.name), params, NONE, loc);
    made.par_body = true;
    made.runs = Runs::Tested;
    add(sh, made)
}

impl<'a> FnLower<'a> {
    fn runtime(&mut self, name: &str, ty: Type, args: Vec<LocalId>) -> LocalId {
        let dst = self.temp(ty);
        self.emit(Inst::Intrinsic {
            dst,
            name: name.to_string(),
            args,
        });
        dst
    }

    /// How far it is to the end of a value with these in it. Types with a generator end somehow.
    fn depth(&self, types: &[Type]) -> usize {
        let checked = self.sh.checked;
        let of = |t: &Type| match t {
            t if checked.generators.iter().any(|(g, _)| g == t) => 0,
            Type::Struct(n) | Type::Enum(n) => checked.depths.get(n).copied().unwrap_or(usize::MAX),
            _ => 0,
        };
        types.iter().map(of).max().unwrap_or(0)
    }

    /// A whole number from `low` to `high`, as an i64.
    fn draw_int(&mut self, low: i128, high: i128) -> LocalId {
        let (low, high) = (
            self.konst(I64, Const::Int(low)),
            self.konst(I64, Const::Int(high)),
        );
        self.runtime("__draw_int", I64, vec![low, high])
    }

    fn converted(&mut self, src: LocalId, to: &Type) -> LocalId {
        if self.local_ty(src) == *to {
            return src;
        }
        let dst = self.temp(to.clone());
        self.emit(Inst::Convert {
            dst,
            src,
            name: to.to_string(),
            loc: Span::default(),
        });
        dst
    }

    fn compare(&mut self, op: BinOp, lhs: LocalId, value: i128) -> LocalId {
        let rhs = self.konst(I64, Const::Int(value));
        let dst = self.temp(BOOL);
        self.emit(Inst::Binary {
            dst,
            op,
            lhs,
            rhs,
            loc: Span::default(),
        });
        dst
    }

    /// Run `body` until `__draw_more(count)` says no; with `most`, so many times.
    fn repeated(&mut self, most: Option<LocalId>, body: impl FnOnce(&mut Self)) {
        let count = self.temp(I64);
        self.emit(Inst::Const {
            dst: count,
            value: Const::Int(0),
        });
        let one = self.konst(I64, Const::Int(1));
        let (header, inside, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.jump_to(header, header);
        let go = match most {
            Some(most) => {
                let go = self.temp(BOOL);
                self.emit(Inst::Binary {
                    dst: go,
                    op: BinOp::Lt,
                    lhs: count,
                    rhs: most,
                    loc: Span::default(),
                });
                go
            }
            None => self.runtime("__draw_more", BOOL, vec![count]),
        };
        self.branch(go, inside, exit);
        self.cur = inside;
        body(self);
        self.emit(Inst::Binary {
            dst: count,
            op: BinOp::Add,
            lhs: count,
            rhs: one,
            loc: Span::default(),
        });
        self.jump_to(header, exit);
    }

    /// A value of the type `t`.
    fn draw(&mut self, t: &Type, sizes: &mut Sizes) -> LocalId {
        let loc = Span::default();
        let made = self.sh.checked.generators.iter().find(|(g, _)| g == t);
        if let Some((_, f)) = made {
            let dst = self.temp(erase(t));
            self.emit(Inst::Call {
                dst: Some(dst),
                func: self.sh.func_ids.get(f).copied().unwrap_or(0),
                args: vec![],
                loc,
            });
            return dst;
        }
        match t {
            Type::Prim(p) => self.draw_prim(*p, t),
            Type::List(e) => {
                let list = self.temp(erase(t));
                self.emit(Inst::NewList {
                    dst: list,
                    elems: vec![],
                });
                self.repeated(None, |f| {
                    let value = f.draw(e, sizes);
                    f.emit(Inst::ListAppend { list, value });
                });
                list
            }
            Type::Dict(k, v) => {
                let map = self.temp(erase(t));
                self.emit(Inst::NewMap { dst: map });
                self.repeated(None, |f| {
                    let key = f.draw(k, sizes);
                    let value = f.draw(v, sizes);
                    f.emit(Inst::MapSet { map, key, value });
                });
                map
            }
            Type::Set(e) => {
                let map = self.temp(erase(t));
                self.emit(Inst::NewMap { dst: map });
                self.repeated(None, |f| {
                    let key = f.draw(e, sizes);
                    let dst = f.temp(NONE);
                    f.emit(Inst::MapMethod {
                        dst,
                        method: "add".to_string(),
                        map,
                        args: vec![key],
                    });
                });
                map
            }
            // The simplest one is `Nothing`, and for a Result `Ok`.
            Type::Option(e) => {
                self.draw_variant(t, &[(1, vec![]), (0, vec![(**e).clone()])], sizes)
            }
            Type::Result(a, b) => {
                let mut all = [(0, vec![(**a).clone()]), (1, vec![(**b).clone()])];
                all.sort_by_key(|(_, types)| self.depth(types));
                self.draw_variant(t, &all, sizes)
            }
            Type::Tensor { dtype, dims } => self.draw_tensor(*dtype, dims, sizes),
            Type::Struct(_) | Type::Enum(_) => {
                let dst = self.temp(erase(t));
                let func = drawing(self.sh, t);
                self.emit(Inst::Call {
                    dst: Some(dst),
                    func,
                    args: vec![],
                    loc,
                });
                dst
            }
            _ => self.temp(erase(t)),
        }
    }

    fn draw_prim(&mut self, p: Prim, t: &Type) -> LocalId {
        let bits = match p {
            Prim::Bool => {
                let c = self.draw_int(0, 1);
                return self.compare(BinOp::Eq, c, 1);
            }
            Prim::Str => return self.runtime("__draw_str", STR, vec![]),
            Prim::F64 => return self.runtime("__draw_float", F64, vec![]),
            Prim::F32 => {
                let v = self.runtime("__draw_single", F64, vec![]);
                return self.converted(v, t);
            }
            Prim::U64 => {
                let u64_ = Type::Prim(Prim::U64);
                let most = self.konst(u64_.clone(), Const::Int(i128::from(u64::MAX)));
                return self.runtime("__draw_uint", u64_, vec![most]);
            }
            Prim::I8 => (-128, 127),
            Prim::I16 => (-32768, 32767),
            Prim::I32 => (i128::from(i32::MIN), i128::from(i32::MAX)),
            Prim::U8 => (0, 255),
            Prim::U16 => (0, 65535),
            Prim::U32 => (0, i128::from(u32::MAX)),
            _ => (i128::from(i64::MIN), i128::from(i64::MAX)),
        };
        let v = self.draw_int(bits.0, bits.1);
        self.converted(v, t)
    }

    /// One of the variants, the first of them being the simplest: (its number, what is in it).
    fn draw_variant(&mut self, t: &Type, all: &[(usize, Vec<Type>)], sizes: &mut Sizes) -> LocalId {
        let dst = self.temp(erase(t));
        let count = self.konst(I64, Const::Int(all.len() as i128));
        let which = self.runtime("__draw_case", I64, vec![count]);
        let end = self.new_block();
        for (i, (variant, types)) in all.iter().enumerate() {
            let next = if i + 1 < all.len() {
                let here = self.compare(BinOp::Eq, which, i as i128);
                let (yes, no) = (self.new_block(), self.new_block());
                self.branch(here, yes, no);
                self.cur = yes;
                no
            } else {
                end
            };
            let payload = types.iter().map(|t| self.draw(t, sizes)).collect();
            self.emit(Inst::NewEnum {
                dst,
                variant: *variant,
                payload,
            });
            self.jump_to(end, next);
        }
        dst
    }

    /// Sizes from 1 to 6; dimensions with the same name have the same one in all parameters of a test. `*S` are two.
    fn draw_tensor(&mut self, dtype: Prim, dims: &[Dim], sizes: &mut Sizes) -> LocalId {
        let loc = Span::default();
        let mut shape = Vec::new();
        for d in dims {
            let mut named = |f: &mut Self, name: String| {
                if let Some(size) = sizes.get(&name) {
                    return *size;
                }
                let size = f.draw_int(1, 6);
                sizes.insert(name, size);
                size
            };
            match d {
                Dim::Size(n) => shape.push(self.konst(I64, Const::Int(*n as i128))),
                Dim::Name(n) => shape.push(named(self, n.clone())),
                Dim::Dyn => shape.push(self.draw_int(1, 6)),
                Dim::Rest(n) => {
                    for i in 0..2 {
                        let size = named(self, format!("*{n} {i}"));
                        shape.push(size);
                    }
                }
            }
        }
        let mut count = self.konst(I64, Const::Int(1));
        for s in &shape {
            let dst = self.temp(I64);
            self.emit(Inst::Binary {
                dst,
                op: BinOp::Mul,
                lhs: count,
                rhs: *s,
                loc,
            });
            count = dst;
        }
        let item = Type::Prim(dtype);
        let list = self.temp(Type::list(item.clone()));
        self.emit(Inst::NewList {
            dst: list,
            elems: vec![],
        });
        self.repeated(Some(count), |f| {
            // Not the largest ones: sums of them would be infinite, and nobody has written a mistake.
            let value = if dtype.is_float() {
                let v = f.draw_int(-100, 100);
                let v = f.converted(v, &F64);
                let parts = f.draw_int(0, 3);
                let parts = f.compare(BinOp::Eq, parts, 3);
                let out = f.temp(F64);
                f.emit(Inst::Copy { dst: out, src: v });
                let (fine, end) = (f.new_block(), f.new_block());
                f.branch(parts, fine, end);
                f.cur = fine;
                let eighth = f.konst(F64, Const::Float(0.125));
                f.emit(Inst::Binary {
                    dst: out,
                    op: BinOp::Mul,
                    lhs: v,
                    rhs: eighth,
                    loc,
                });
                f.jump_to(end, end);
                out
            } else {
                f.draw_int(-100, 100)
            };
            let value = f.converted(value, &item);
            f.emit(Inst::ListAppend { list, value });
        });
        let ty = erase(&Type::Tensor {
            dtype,
            dims: dims.to_vec(),
        });
        let flat = self.tensor_op("tensor", ty.clone(), vec![list], vec![], loc);
        self.tensor_op("reshape", ty, [vec![flat], shape].concat(), vec![], loc)
    }
}

/// The function that makes a value of a struct or an enum. It is one of its own, because such types can be inside of themselves.
fn drawing<'a>(sh: &'a Shared<'a>, t: &Type) -> FuncId {
    let key = format!("__drawing_{t}");
    if let Some(id) = sh.callbacks.borrow().get(&key) {
        return *id;
    }
    // The number first: its body may need it.
    let loc = Span::default();
    let id = add(sh, FnLower::new(sh).into_func(&key, vec![], NONE, loc));
    sh.callbacks.borrow_mut().insert(key.clone(), id);
    let mut f = FnLower::new(sh);
    let mut sizes = Sizes::new();
    let deeper = f.konst(I64, Const::Int(1));
    f.runtime("__draw_level", NONE, vec![deeper]);
    let made = match t {
        Type::Struct(name) => {
            let info = sh.checked.struct_info(name);
            let types: Vec<Type> =
                info.map_or(vec![], |s| s.fields.iter().map(|x| x.1.clone()).collect());
            let fields = types.iter().map(|t| f.draw(t, &mut sizes)).collect();
            let dst = f.temp(erase(t));
            f.emit(Inst::NewStruct {
                dst,
                fields,
                on_stack: false,
            });
            dst
        }
        Type::Enum(name) => {
            let info = sh.checked.enums.iter().find(|e| e.name == *name);
            let mut all: Vec<(usize, Vec<Type>)> = info.map_or(vec![], |e| {
                e.variants.iter().map(|v| v.1.clone()).enumerate().collect()
            });
            // The simplest one first: the one that ends first, so that a tree ends.
            all.sort_by_key(|(_, types)| (f.depth(types), types.len()));
            f.draw_variant(t, &all, &mut sizes)
        }
        _ => f.temp(erase(t)),
    };
    let back = f.konst(I64, Const::Int(-1));
    f.runtime("__draw_level", NONE, vec![back]);
    f.terminate(Term::Return(Some(made)));
    let func = f.into_func(&key, vec![], erase(t), loc);
    sh.extra.borrow_mut()[id as usize - sh.func_ids.len()] = func;
    id
}

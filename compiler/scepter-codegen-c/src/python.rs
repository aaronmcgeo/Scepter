//! Objects of Python: every `Inst::Py` is a call into runtime/python/sct_py.c.

use scepter_ir::{Func, Inst, LocalId, Program};
use scepter_sema::{Prim, Type};

use crate::emit::Gen;
use crate::tensors::dtype;

/// Is an object of Python in a value of this type? (`print` needs the bridge even for an empty list of them.)
pub(crate) fn holds_object(p: &Program, t: &Type) -> bool {
    let inside = |name: &str| {
        let s = p.structs.iter().find(|s| s.name == name);
        let e = p.enums.iter().find(|e| e.name == name);
        let fields = s.into_iter().flat_map(|s| s.fields.iter().map(|f| &f.1));
        let payloads = e
            .into_iter()
            .flat_map(|e| e.variants.iter().flat_map(|v| &v.1));
        fields.chain(payloads).cloned().collect()
    };
    t.holds_object(&inside)
}

/// Does the program do anything with Python? Then the bridge is linked into it.
pub fn uses_python(p: &Program) -> bool {
    let py = |t: &Type| holds_object(p, t);
    p.funcs.iter().any(|f| {
        f.locals.iter().any(|l| py(&l.ty))
            || f.blocks
                .iter()
                .flat_map(|b| &b.insts)
                .any(|i| matches!(i, Inst::Py { .. }))
    })
}

impl Gen<'_> {
    pub(crate) fn python_op(&mut self, f: &Func, inst: &Inst) -> Vec<String> {
        let Inst::Py {
            dst,
            op,
            args,
            func,
            loc,
        } = inst
        else {
            return vec![];
        };
        let l = self.loc(*loc);
        let names: Vec<String> = args
            .iter()
            .map(|a: &LocalId| Self::local_name(f, *a))
            .collect();
        let all = |from: usize| {
            let n = names.len() - from;
            if n == 0 {
                "NULL, 0".to_string()
            } else {
                format!("(sct_py[]){{{}}}, {n}", names[from..].join(", "))
            }
        };
        let plain = |more: &str| {
            let mut a = names.clone();
            a.extend((!more.is_empty()).then(|| more.to_string()));
            a.push(l.clone());
            format!("sct_py_{op}({})", a.join(", "))
        };
        let e = match *op {
            "call" | "try_call" => {
                format!("sct_py_{op}({}, {}, {}, {l})", names[0], names[1], all(2))
            }
            "tuple" => format!("sct_py_tuple({}, {l})", all(0)),
            "func" => {
                let name = func.map_or(String::new(), |id| {
                    Self::func_name(&self.p.funcs[id as usize])
                });
                let e = format!("sct_py_func({name}, {}, {}, {l})", names[0], names[1]);
                if self.ext {
                    // In the helper file of the LLVM back end the function is somewhere else.
                    let dst = Self::local_name(f, *dst);
                    return vec![
                        format!("extern sct_py {name}(sct_py);"),
                        format!("{dst} = {e};"),
                    ];
                }
                e
            }
            "from_numpy" | "from_torch" => plain(dtype(f.ty(*dst))),
            "add" | "sub" | "mul" | "div" | "floordiv" | "mod" | "pow" | "matmul" | "and"
            | "or" | "xor" | "shl" | "shr" | "eq" | "ne" | "lt" | "le" | "gt" | "ge" => format!(
                "sct_py_binary(SCT_PY_{}, {}, {}, {l})",
                op.to_uppercase(),
                names[0],
                names[1]
            ),
            "in_add" | "in_sub" | "in_mul" | "in_div" | "in_floordiv" | "in_mod" | "in_pow" => {
                format!(
                    "sct_py_inplace(SCT_PY_{}, {}, {}, {l})",
                    op[3..].to_uppercase(),
                    names[0],
                    names[1]
                )
            }
            "hold" => format!("sct_py_begin({l})"),
            "let_go" => "sct_py_end()".to_string(),
            _ => plain(""),
        };
        if *f.ty(*dst) == Type::Prim(Prim::None) {
            vec![format!("{e};")]
        } else {
            vec![format!("{} = {e};", Self::local_name(f, *dst))]
        }
    }
}

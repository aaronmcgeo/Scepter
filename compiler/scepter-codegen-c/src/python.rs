//! Objects of Python: every `Inst::Py` is a call into runtime/python/sct_py.c.

use std::fmt::Write as _;

use scepter_ir::{Export, ExportKind, Func, Inst, LocalId, Program};
use scepter_sema::{Prim, Type};

use crate::ctypes::c_string;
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
    if p.exports.is_some() {
        return true;
    }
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
                let e = format!(
                    "sct_py_func({name}, {}, {}, {}, {l})",
                    names[0], names[1], names[2]
                );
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
            "from_numpy" | "from_torch" | "arg_tensor" => plain(dtype(f.ty(*dst))),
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

    /// The table of what Python sees, and the function that Python calls when the module is imported.
    pub(crate) fn module(&self, all: &[Export]) -> String {
        let mut out = String::from("/* ---- what Python sees ---- */\n");
        let func = |id: scepter_ir::FuncId| Self::func_name(&self.p.funcs[id as usize]);
        // Statements at the top level run when it is imported, as in Python.
        let program = self.p.runs.then_some(self.p.main);
        if self.ext {
            // The functions are in the other half (LLVM).
            for e in all {
                let _ = writeln!(out, "extern sct_py {}(sct_py);", func(e.func));
            }
            for f in self.p.init.into_iter().chain(program) {
                let _ = writeln!(out, "extern void {}(void);", func(f));
            }
        }
        if let Some(program) = program {
            let init = self.p.init.map_or(String::new(), |i| func(i) + "(); ");
            let _ = writeln!(
                out,
                "static void sct_start(void) {{ {init}{}(); }}",
                func(program)
            );
        }
        let mut table = String::new();
        for (i, e) in all.iter().enumerate() {
            let params: Vec<String> = e
                .params
                .iter()
                .map(|p| c_string(p.name.as_bytes()))
                .collect();
            let missing: String = e
                .params
                .iter()
                .map(|p| if p.optional { '1' } else { '0' })
                .collect();
            if !params.is_empty() {
                let _ = writeln!(
                    out,
                    "static const char *const sct_params_{i}[] = {{{}}};",
                    params.join(", ")
                );
            }
            let kind = match e.kind {
                ExportKind::Function => 0,
                ExportKind::New => 1,
                ExportKind::Get => 2,
                ExportKind::Set => 3,
                ExportKind::Method => 4,
                ExportKind::Show => 5,
            };
            let _ = writeln!(
                table,
                "    {{{kind}, {}, {}, {}, {}, {}, {}, {}}},",
                c_string(e.owner.as_bytes()),
                c_string(e.name.as_bytes()),
                c_string(doc_text(e).as_bytes()),
                func(e.func),
                params.len(),
                if params.is_empty() {
                    "NULL".to_string()
                } else {
                    format!("sct_params_{i}")
                },
                c_string(missing.as_bytes()),
            );
        }
        let (name, doc) = self.opts.module.clone().unwrap_or_default();
        let init = match program {
            Some(_) => "sct_start".to_string(),
            None => self.p.init.map_or("NULL".to_string(), func),
        };
        let _ = write!(
            out,
            "static const sct_py_export sct_exports[] = {{\n{table}}};\n\
             #ifdef _WIN32\n__declspec(dllexport)\n#else\n__attribute__((visibility(\"default\")))\n#endif\n\
             void *PyInit_{name}(void);\n\
             void *PyInit_{name}(void) {{ return sct_py_module({}, {}, sct_exports, {}, {init}); }}\n",
            c_string(name.as_bytes()),
            c_string(doc.as_bytes()),
            all.len(),
        );
        out
    }
}

/// The documentation of a function as Python wants it: first the names of the parameters for programs, then the text for people.
fn doc_text(e: &Export) -> String {
    let names: Vec<String> = e
        .params
        .iter()
        .map(|p| {
            if p.optional {
                format!("{}=...", p.name)
            } else {
                p.name.clone()
            }
        })
        .collect();
    let typed: Vec<String> = e
        .params
        .iter()
        .filter(|p| p.name != "self")
        .map(|p| {
            let more = if p.optional { " = ..." } else { "" };
            format!("{}: {}{more}", p.name, p.ty)
        })
        .collect();
    let mut text = match e.kind {
        ExportKind::Get => format!("{}: {}", e.name, e.ret),
        ExportKind::New => format!("{}({})", e.name, typed.join(", ")),
        _ => format!("{}({}) -> {}", e.name, typed.join(", "), e.ret),
    };
    if !e.doc.is_empty() {
        text += "\n\n";
        text += &e.doc;
    }
    format!("{}({})\n--\n\n{text}", e.name, names.join(", "))
}

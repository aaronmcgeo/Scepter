//! C for tensors: one call of the tensor runtime (runtime/tensor/) per instruction, and the kernels
//! that Vizier fused, each a C loop in a file of its own (`kernels.c`), which is always compiled with
//! optimization.

use std::fmt::Write as _;

use scepter_ir::{Func, Inst, KOp, Kernel, LocalId, Program, Reduce};
use scepter_sema::{Prim, Type};
use scepter_vizier::gpu::{self, Shaders};

use crate::ctypes::{Types, c_double};
use crate::emit::Gen;

pub(crate) fn dtype(t: &Type) -> &'static str {
    let p = match t {
        Type::Tensor { dtype, .. } => Some(*dtype),
        t => t.prim(),
    };
    code(p.unwrap_or(Prim::F32))
}

fn code(p: Prim) -> &'static str {
    match p {
        Prim::F64 => "SCT_F64",
        Prim::I32 => "SCT_I32",
        Prim::I64 => "SCT_I64",
        _ => "SCT_F32",
    }
}

/// Does the program need the tensor runtime?
pub fn uses_tensors(p: &Program) -> bool {
    let tensor = |t: &Type| matches!(t, Type::Tensor { .. });
    p.funcs.iter().any(|f| {
        f.locals.iter().any(|l| tensor(&l.ty))
            || f.blocks
                .iter()
                .flat_map(|b| &b.insts)
                .any(|i| matches!(i, Inst::Tensor { .. }))
    })
}

fn array(ty: &str, items: &[String]) -> String {
    if items.is_empty() {
        "NULL".to_string()
    } else {
        format!("({ty}[]){{{}}}", items.join(", "))
    }
}

impl Gen<'_> {
    pub(crate) fn tensor_update(&mut self, f: &Func, inst: &Inst) -> Vec<String> {
        let Inst::TensorUpdate {
            dst,
            op,
            args,
            axis,
            loc,
        } = inst
        else {
            return vec![];
        };
        let l = self.loc(*loc);
        let n = |l: &LocalId| Self::local_name(f, *l);
        let d = n(dst);
        vec![match *op {
            "set" => format!(
                "{d} = sct_t_set({d}, {}, {}, {l});",
                n(&args[0]),
                n(&args[1])
            ),
            "add_slice" | "add_item" => format!(
                "{d} = sct_t_{op}({d}, {}, {}, {axis}, {}, {l});",
                n(&args[0]),
                n(&args[1]),
                n(&args[2])
            ),
            _ => format!("{d} = sct_t_accumulate({d}, {}, {l});", n(&args[0])),
        }]
    }

    pub(crate) fn kernel_call(&mut self, f: &Func, inst: &Inst) -> Vec<String> {
        let Inst::Kernel {
            dst,
            kernel,
            args,
            scalars,
            reduce,
            reuse,
            loc,
        } = inst
        else {
            return vec![];
        };
        let l = self.loc(*loc);
        let names =
            |v: &[LocalId]| -> Vec<String> { v.iter().map(|x| Self::local_name(f, *x)).collect() };
        let scalars: Vec<String> = names(scalars)
            .iter()
            .map(|s| format!("(double){s}"))
            .collect();
        let (kind, keep, axis) = match reduce {
            None => ("-1".to_string(), 0, "0".to_string()),
            Some(Reduce { op, keep, axis }) => (
                format!("SCT_{}", op.to_uppercase()),
                i32::from(*keep),
                axis.map_or("SCT_ALL".to_string(), |a| a.to_string()),
            ),
        };
        vec![format!(
            "{} = sct_t_kernel(&sct_k{kernel}, {}, {}, {kind}, {keep}, {axis}, {reuse}u, {l});",
            Self::local_name(f, *dst),
            array("sct_tensor", &names(args)),
            array("double", &scalars)
        )]
    }

    pub(crate) fn tensor_op(&mut self, f: &Func, inst: &Inst) -> Vec<String> {
        let Inst::Tensor {
            dst,
            op,
            args,
            ints,
            loc,
        } = inst
        else {
            return vec![];
        };
        let l = self.loc(*loc);
        let n = |l: &LocalId| Self::local_name(f, *l);
        let a = |k: usize| n(&args[k]);
        let int = |k: usize| ints.get(k).copied().unwrap_or(0);
        let ty = dst.map_or(Type::Error, |d| f.ty(d).clone());
        let dt = dtype(&ty);
        // `args[from..]` are sizes.
        let dims = |from: usize| {
            let d: Vec<String> = args[from..].iter().map(&n).collect();
            format!("{}, {}", array("int64_t", &d), d.len())
        };
        let axes = || {
            let d: Vec<String> = ints.iter().map(ToString::to_string).collect();
            format!("{}, {}", array("int64_t", &d), d.len())
        };
        let is_int = |l: LocalId| f.ty(l).is_int();
        let e = match *op {
            "scalar" if is_int(args[0]) => format!("sct_t_full_int({}, {dt}, NULL, 0, {l})", a(0)),
            "scalar" => format!("sct_t_full({}, {dt}, NULL, 0, {l})", a(0)),
            "none" | "taken" => "NULL".to_string(),
            "zeros" => format!("sct_t_full(0.0, {dt}, {}, {l})", dims(0)),
            "ones" => format!("sct_t_full(1.0, {dt}, {}, {l})", dims(0)),
            "full" => format!("sct_t_full((double){}, {dt}, {}, {l})", a(0), dims(1)),
            "rand" | "randn" => format!(
                "sct_t_random({}, {}, {}, {l})",
                i32::from(*op == "randn"),
                a(0),
                dims(1)
            ),
            "rand_like" => format!(
                "sct_t_random(0, {}, {}->shape, {}->ndim, {l})",
                a(1),
                a(0),
                a(0)
            ),
            "arange" => format!("sct_t_arange({}, {l})", a(0)),
            "zeros_like" => format!("sct_t_like({}, 0.0)", a(0)),
            "ones_like" => format!("sct_t_like({}, 1.0)", a(0)),
            "detach" => format!("sct_t_share({})", a(0)),
            "add" | "sub" | "mul" | "div" | "pow" | "maximum" | "minimum" | "lt" | "le" | "gt"
            | "ge" | "eq" | "ne" => format!(
                "sct_t_binary(SCT_{}, {}, {}, {l})",
                op.to_uppercase(),
                a(0),
                a(1)
            ),
            "exp" | "log" | "sqrt" | "rsqrt" | "sin" | "cos" | "tanh" | "abs" | "floor" | "erf"
            | "neg" | "gelu" | "gelu_slope" => {
                format!("sct_t_unary(SCT_{}, {}, {l})", op.to_uppercase(), a(0))
            }
            "where" => format!("sct_t_where({}, {}, {}, {l})", a(0), a(1), a(2)),
            "sum" | "mean" | "max" | "min" => format!(
                "sct_t_reduce(SCT_{}, {}, {}, {}, {l})",
                op.to_uppercase(),
                a(0),
                int(0),
                ints.get(1).map_or("SCT_ALL".to_string(), i64::to_string)
            ),
            "top" => format!("sct_t_top({}, {}, {l})", a(0), a(1)),
            "argmax" => format!("sct_t_argmax({}, {}, {l})", a(0), int(1)),
            "matmul" | "sum_to" | "expand_as" | "reshape_as" | "or_zero" | "plus" | "to_as"
            | "fit" | "replace" => {
                format!("sct_t_{op}({}, {}, {l})", a(0), a(1))
            }
            "matmul_back_a" | "matmul_back_b" => {
                format!("sct_t_{op}({}, {}, {}, {l})", a(0), a(1), a(2))
            }
            "project_normed" => format!(
                "sct_t_project_normed({}, {}, {}, {3}->data, {3}->len, {4}->data, {4}->len, {l})",
                a(0),
                a(1),
                a(2),
                a(3),
                a(4)
            ),
            "linear" | "project" => {
                format!("sct_t_{op}({}, {}, {}, {l})", a(0), a(1), a(2))
            }
            "experts" | "silent" => {
                let args: Vec<String> = (0..args.len()).map(a).collect();
                format!("sct_t_{op}({}, {l})", args.join(", "))
            }
            "turned" => format!("sct_t_turned({}, {l})", a(0)),
            "neurons" => format!("sct_t_neurons({})", a(0)),
            "rows" => format!("sct_t_rows({}, {}, {l})", a(0), a(1)),
            "layer_norm" | "layer_norm_back" | "attention" | "attend" | "project_gated" => {
                format!("sct_t_{op}({}, {}, {}, {}, {l})", a(0), a(1), a(2), a(3))
            }
            "attention_back" | "turn" => format!(
                "sct_t_{op}({}, {}, {}, {}, {}, {l})",
                a(0),
                a(1),
                a(2),
                a(3),
                a(4)
            ),
            "part" | "unpart" => format!("sct_t_{op}({}, {}, {}, {l})", a(0), a(1), int(0)),
            "reshape" | "expand" => format!("sct_t_{op}({}, {}, {l})", a(0), dims(1)),
            "permute" => format!("sct_t_permute({}, {}, {l})", a(0), axes()),
            "transpose" => format!("sct_t_transpose({}, {}, {}, {l})", a(0), int(0), int(1)),
            "unsqueeze" | "squeeze" | "flatten" => {
                format!("sct_t_{op}({}, {}, {l})", a(0), int(0))
            }
            "slice" => format!("sct_t_slice({}, {}, {}, {}, {l})", a(0), int(0), a(1), a(2)),
            "select" => format!("sct_t_select({}, {}, {}, {l})", a(0), int(0), a(1)),
            "unslice" | "unselect" => {
                format!("sct_t_{op}({}, {}, {}, {}, {l})", a(0), a(1), int(0), a(2))
            }
            "concat" | "stack" => {
                format!("sct_t_{op}({0}->data, {0}->len, {1}, {l})", a(0), int(0))
            }
            // The gradient `args[1]` of a concat or stack, added to the gradients of its parts.
            "concat_back" => format!(
                "sct_t_concat_back({0}->data, {0}->len, {1}, {2}, {3}, {l})",
                a(0),
                a(1),
                int(0),
                int(1)
            ),
            "gather" => format!("sct_t_gather({}, {}, {}, {l})", a(0), a(1), int(0)),
            "scatter_add" => format!(
                "sct_t_scatter_add({}, {}, {}, {}, {l})",
                a(0),
                a(1),
                a(2),
                int(0)
            ),
            "take" => format!("sct_t_take({}, {}, {l})", a(0), a(1)),
            "put_add" => format!("sct_t_put_add({}, {}, {}, {l})", a(0), a(1), a(2)),
            "cast" => format!("sct_t_cast({}, {dt})", a(0)),
            "tensor" => return self.tensor_from_list(f, inst),
            "item" if ty.is_int() => {
                format!("({})sct_t_item_int({}, {l})", self.ct(&ty), a(0))
            }
            "item" => format!("({})sct_t_item({}, {l})", self.ct(&ty), a(0)),
            "save_tensors" => {
                let call = format!(
                    "sct_t_save({}, {1}->data, {1}->len, {2}->data, {2}->len, {l});",
                    a(0),
                    a(1),
                    a(2)
                );
                let none = dst.map(|d| format!("{} = 0;", n(&d)));
                return std::iter::once(call).chain(none).collect();
            }
            "touch" => {
                let none = dst.map(|d| format!("{} = 0;", n(&d)));
                return std::iter::once(format!("sct_t_touch({});", a(0)))
                    .chain(none)
                    .collect();
            }
            "load_tensors" => {
                let Some(d) = dst else { return vec![] };
                let tag = Types::struct_tag(f.ty(*d));
                return vec![
                    format!("{} = {tag}_new({}->len, __func__);", n(d), a(1)),
                    format!(
                        "sct_t_load({}, {1}->data, {1}->len, {2}->data, {l});",
                        a(0),
                        a(1),
                        n(d)
                    ),
                ];
            }
            "tolist" => return self.tensor_to_list(f, inst),
            "map" => format!("sct_t_map({})", a(0)),
            "view" => format!(
                "sct_t_view({}, {}, {}, {3}->data, {3}->len, {l})",
                a(0),
                a(1),
                a(2),
                a(3)
            ),
            "int_at" => format!("sct_t_int_at({}, {}, {}, {}, {l})", a(0), a(1), a(2), a(3)),
            "float_at" | "text_at" => format!("sct_t_{op}({}, {}, {}, {l})", a(0), a(1), a(2)),
            "format" => format!("sct_t_format_name({})", a(0)),
            "unpack" => format!("sct_t_unpack({})", a(0)),
            "size" => format!("sct_t_size({}, {}, {l})", a(0), int(0)),
            "ndim" => format!("{}->ndim", a(0)),
            "numel" => format!("sct_t_numel({})", a(0)),
            "to" => format!("sct_t_to({}, {}, {l})", a(0), a(1)),
            "device" => format!("sct_t_device_named({}, {l})", a(0)),
            "device_of" => format!("sct_t_device({})", a(0)),
            "memory" => format!("sct_t_memory({})", int(0)),
            "check" => {
                let d: Vec<String> = ints[1..]
                    .iter()
                    .map(|v| match *v {
                        v if v <= -2 => a((-1 - v) as usize),
                        v => v.to_string(),
                    })
                    .collect();
                format!(
                    "sct_t_check({}, {}, {}, {}, {l})",
                    a(0),
                    ints[0],
                    array("int64_t", &d),
                    d.len()
                )
            }
            "step_begin" => "sct_step_begin()".to_string(),
            "step_end" => "sct_step_end()".to_string(),
            _ => format!("sct_internal(\"unknown tensor operation {op}\")"),
        };
        vec![match dst {
            Some(d) => format!("{} = {e};", n(d)),
            None => format!("{e};"),
        }]
    }

    fn tensor_from_list(&mut self, f: &Func, inst: &Inst) -> Vec<String> {
        let Inst::Tensor {
            dst: Some(d),
            args,
            loc,
            ..
        } = inst
        else {
            return vec![];
        };
        let l = self.loc(*loc);
        let (d, x, to) = (
            Self::local_name(f, *d),
            Self::local_name(f, args[0]),
            dtype(f.ty(*d)),
        );
        let Type::List(e) = f.ty(args[0]) else {
            return vec![];
        };
        match &**e {
            Type::List(e) => vec![
                format!(
                    "{d} = sct_t_from(NULL, {to}, {to}, 2, (int64_t[]){{{x}->len, {x}->len > 0 ? {x}->data[0]->len : 0}});"
                ),
                format!(
                    "for (int64_t i = 0; i < {x}->len; i++) sct_t_store_row({d}, i, {x}->data[i]->data, {}, {x}->data[i]->len, {l});",
                    dtype(e)
                ),
            ],
            e => vec![format!(
                "{d} = sct_t_from({x}->data, {}, {to}, 1, &{x}->len);",
                dtype(e)
            )],
        }
    }

    fn tensor_to_list(&mut self, f: &Func, inst: &Inst) -> Vec<String> {
        let Inst::Tensor {
            dst: Some(d), args, ..
        } = inst
        else {
            return vec![];
        };
        let Type::List(e) = f.ty(*d).clone() else {
            return vec![];
        };
        let (tag, x) = (Types::struct_tag(f.ty(*d)), Self::local_name(f, args[0]));
        let at = if e.is_int() { "at_int" } else { "at" };
        let d = Self::local_name(f, *d);
        vec![
            format!("{d} = {tag}_new(sct_t_numel({x}), __func__);"),
            format!(
                "for (int64_t i = 0; i < {d}->len; i++) {d}->data[i] = ({})sct_t_{at}({x}, i);",
                self.ct(&e)
            ),
        ]
    }

    pub(crate) fn declare_kernels(&self, out: &mut String) {
        for i in 0..self.p.kernels.len() {
            let _ = writeln!(out, "extern const sct_kernel sct_k{i};");
        }
        if !self.p.kernels.is_empty() {
            out.push('\n');
        }
    }
}

fn c_scalar(p: Prim) -> &'static str {
    match p {
        Prim::F64 => "double",
        Prim::I32 => "int32_t",
        Prim::I64 => "int64_t",
        _ => "float",
    }
}

/// Does the program choose a device? Then it is built with the GPU back end.
pub fn uses_device(p: &Program) -> bool {
    let blocks = p.funcs.iter().flat_map(|f| &f.blocks);
    let mut insts = blocks.flat_map(|b| &b.insts);
    insts.any(|i| matches!(i, Inst::Tensor { op: "device", .. }))
}

/// `kernels.c`: one function per kernel, and its description for the runtime. None: no kernels.
pub fn kernels(p: &Program) -> Option<String> {
    let gpu = uses_device(p);
    if p.kernels.is_empty() && !gpu {
        return None;
    }
    let mut out = String::from(
        "/* The fused kernels, written by Vizier. Do not edit. */\n#include \"sct_kmath.h\"\n#include \"sct_tensor_impl.h\"\n\n",
    );
    // A portable program (sct_level.h) has the loops once for each level. What describes them to the rest of the
    // program is there once, and calls the loop of the level that was chosen.
    let count = p.kernels.len();
    out.push_str("#if !defined(SCT_PORTABLE) || defined(SCT_LEVEL)\n");
    for (i, k) in p.kernels.iter().enumerate() {
        kernel_loop(&mut out, i, k);
    }
    if count > 0 {
        let names: Vec<_> = (0..count).map(|i| format!("sct_kf{i}")).collect();
        let _ = writeln!(
            out,
            "#ifdef SCT_LEVEL\nextern const sct_kernel_fn SCT_JOIN(sct_fused, SCT_LEVEL)[];\nconst sct_kernel_fn SCT_JOIN(sct_fused, SCT_LEVEL)[] = {{{}}};\n#endif",
            names.join(", ")
        );
        out.push_str("#else\nSCT_FUSED_TABLES\n");
        for i in 0..count {
            let _ = writeln!(
                out,
                "static void sct_kf{i}(int64_t n, void *out, const void *const *in, const double *s) {{ sct_fused[sct_level][{i}](n, out, in, s); }}"
            );
        }
    }
    out.push_str("#endif\n\n#ifndef SCT_LEVEL\n");
    for (i, k) in p.kernels.iter().enumerate() {
        let shaders = if gpu { gpu::shaders(k) } else { None };
        let fields = shader_arrays(&mut out, &format!("{i}"), shaders.as_ref());
        describe(&mut out, i, k, &fields);
    }
    if gpu {
        own_kernels(&mut out);
    }
    out.push_str("#endif\n");
    Some(out)
}

/// The shaders of a kernel as arrays. Returns the fields of `sct_kernel` that point to them.
fn shader_arrays(out: &mut String, name: &str, s: Option<&Shaders>) -> String {
    let Some(s) = s else {
        return "NULL, NULL, 0, 0".to_string();
    };
    for (what, words) in [("map", &s.map), ("reduce", &s.reduce)] {
        self::words(out, &format!("sct_{what}_{name}"), words);
    }
    let (map, reduce) = (s.map.len(), s.reduce.len());
    format!("sct_map_{name}, sct_reduce_{name}, {map}, {reduce}")
}

/// What the runtime itself uses on the GPU: the kernels `same` and `add` for each dtype, and the shaders
/// that come from no kernel.
fn own_kernels(out: &mut String) {
    let mut rows = Vec::new();
    for (name, make) in [("same", gpu::same as fn(Prim) -> Kernel), ("add", gpu::add)] {
        for p in [Prim::F32, Prim::F64, Prim::I32, Prim::I64] {
            let k = make(p);
            let shaders = gpu::shaders(&k);
            let fields = shader_arrays(out, &format!("{name}_{}", p.name()), shaders.as_ref());
            let int64 = shaders.is_some_and(|s| s.int64);
            rows.push(format!(
                "    {{{name:?}, NULL, {}, {}, {fields}, 0, {int64}}},",
                k.inputs.len(),
                code(p)
            ));
        }
    }
    let _ = writeln!(
        out,
        "extern const sct_kernel sct_gpu_kernels[8];\nconst sct_kernel sct_gpu_kernels[8] = {{\n{}\n}};",
        rows.join("\n")
    );
    let mut rows = Vec::new();
    for p in gpu::programs::all() {
        let name = p.name;
        words(out, &format!("sct_program_{name}"), &p.code);
        rows.push(format!(
            "    {{{name:?}, sct_program_{name}, {}, {}, {}}},",
            p.code.len(),
            p.local,
            p.tile
        ));
    }
    let _ = writeln!(
        out,
        "extern const sct_shader sct_gpu_shaders[SCT_SHADERS];\nconst sct_shader sct_gpu_shaders[SCT_SHADERS] = {{\n{}\n}};",
        rows.join("\n")
    );
}

fn words(out: &mut String, name: &str, code: &[u32]) {
    let _ = write!(out, "static const uint32_t {name}[] = {{");
    for (i, w) in code.iter().enumerate() {
        let _ = write!(out, "{}{w:#x},", if i % 12 == 0 { "\n    " } else { " " });
    }
    out.push_str("\n};\n");
}

fn kernel_loop(out: &mut String, id: usize, k: &Kernel) {
    let text = k.text();
    let _ = writeln!(
        out,
        "/* {text} */\nstatic void sct_kf{id}(int64_t n, void *out, const void *const *in, const double *s) {{\n    (void)in;\n    (void)s;"
    );
    let result = c_scalar(k.out());
    let _ = writeln!(out, "    {result} *o = ({result} *)out;");
    for (i, p) in k.inputs.iter().enumerate() {
        let t = c_scalar(*p);
        let _ = writeln!(out, "    const {t} *a{i} = (const {t} *)in[{i}];");
    }
    for (i, (op, p)) in k.nodes.iter().enumerate() {
        if let KOp::Scalar(s) = op {
            let t = c_scalar(*p);
            let _ = writeln!(out, "    const {t} v{i} = ({t})s[{s}];");
        }
    }
    let _ = writeln!(out, "    SCT_LOOP\n    for (int64_t i = 0; i < n; i++) {{");
    for (i, (op, p)) in k.nodes.iter().enumerate() {
        let t = c_scalar(*p);
        let suffix = p.name();
        let e = match op {
            KOp::Scalar(_) => continue,
            KOp::Input(a) => format!("a{a}[i]"),
            KOp::Const(v) if p.is_float() => format!("({t}){}", c_double(*v)),
            KOp::Const(v) => format!("({t}){}", *v as i64),
            KOp::Unary("neg", x) => format!("-v{x}"),
            KOp::Unary(f, x) => format!("sct_k_{f}_{suffix}(v{x})"),
            KOp::Binary("pow", x, y) => power(k, *x, *y, *p),
            KOp::Binary(f, x, y) => {
                let sym = match *f {
                    "add" => "+",
                    "sub" => "-",
                    "mul" => "*",
                    "div" => "/",
                    "lt" => "<",
                    "le" => "<=",
                    "gt" => ">",
                    "ge" => ">=",
                    "eq" => "==",
                    "ne" => "!=",
                    "maximum" => ">",
                    _ => "<",
                };
                match *f {
                    "add" | "sub" | "mul" | "div" => format!("v{x} {sym} v{y}"),
                    "maximum" | "minimum" if p.is_int() => format!("v{x} {sym} v{y} ? v{x} : v{y}"),
                    // A NaN on either side is the result, like in PyTorch.
                    "maximum" | "minimum" => {
                        format!("v{x} {sym} v{y} || v{x} != v{x} ? v{x} : v{y}")
                    }
                    _ => format!("({t})(v{x} {sym} v{y})"),
                }
            }
            KOp::Select(c, x, y) => format!("v{c} != 0 ? v{x} : v{y}"),
            KOp::Cast(x) => format!("({t})v{x}"),
        };
        // `x ** 2.0` is written without its 2.0.
        let unused = if matches!(op, KOp::Const(_)) {
            "SCT_UNUSED "
        } else {
            ""
        };
        let _ = writeln!(out, "        {unused}const {t} v{i} = {e};");
    }
    let _ = writeln!(out, "        o[i] = v{};\n    }}\n}}\n", k.nodes.len() - 1);
}

/// What the runtime knows about a kernel (`sct_kernel`).
fn describe(out: &mut String, id: usize, k: &Kernel, shaders: &str) {
    let is_wide = |p: &Prim| *p == Prim::I64;
    let int64 = k.inputs.iter().any(is_wide) || k.nodes.iter().any(|n| is_wide(&n.1));
    let _ = writeln!(
        out,
        "const sct_kernel sct_k{id} = {{{:?}, sct_kf{id}, {}, {}, {shaders}, {}, {int64}}};",
        k.text(),
        k.inputs.len(),
        code(k.out()),
        k.scalars
    );
}

/// `x ** y`, with the powers that need no library function written out.
fn power(k: &Kernel, x: usize, y: usize, p: Prim) -> String {
    let v = format!("v{x}");
    match k.nodes[y].0 {
        KOp::Const(2.0) => format!("{v} * {v}"),
        KOp::Const(3.0) => format!("{v} * {v} * {v}"),
        KOp::Const(1.0) => v,
        KOp::Const(-1.0) => format!("1 / {v}"),
        KOp::Const(0.5) => format!("sct_k_sqrt_{}({v})", p.name()),
        _ => format!("sct_k_pow_{}({v}, v{y})", p.name()),
    }
}

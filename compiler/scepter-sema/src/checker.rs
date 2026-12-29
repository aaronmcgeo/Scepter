//! Type checker. A port of `prototype/scepter_proto/checker.py`.
//!
//! The checker reads the AST and rejects programs that cannot be right, before anything runs:
//! undefined names, wrong types, wrong argument counts, unknown fields, a `match` that forgets a
//! case, a function that can reach its end without returning. It also records the type of every
//! expression (in a table indexed by `ExprId`) and *how* each name, call and attribute was
//! resolved, which is exactly what the lowering to SIR needs.
//!
//! It works in three passes over the module:
//!
//! 1. **declare**: collect the names of every function, struct, enum and constant (duplicates are
//!    errors), so definitions can use each other in any order;
//! 2. **resolve**: turn the written types (`TypeRef`) into real `Type` values: struct fields, enum
//!    payloads, function signatures, constants;
//! 3. **check**: walk every function body, method body, default value and constant.
//!
//! THE CENTRAL IDEA: every expression is checked with an optional *expected type*:
//!
//! ```text
//! infer(expr, expected) -> the type of expr
//! ```
//!
//! The expected type is a hint that lets the checker type things that have no type on their own:
//! the literal `1` becomes an f64 where an f64 is expected, `[]` becomes a `list[i64]`, `Nothing`
//! becomes an `Option[str]`. It is never forced: the caller compares the result with what it needs.
//!
//! Errors are collected, not returned one at a time. An expression that already has an error gets
//! the special type `Type::Error`, which matches everything, so one mistake does not cause a pile
//! of follow-up errors.

use std::collections::{HashMap, HashSet};

use scepter_syntax::ast::{
    Arg, BinOp, Expr, ExprKind, FuncDef, Item, Module, Pattern, PatternKind, Stmt, StmtKind,
    StructDef, TypeArg, TypeRef, UnOp,
};
use scepter_syntax::diagnostics::{CompileError, Diagnostic};
use scepter_syntax::parser::assigned;
use scepter_syntax::source::Span;

mod exports;
mod program;
mod properties;
pub use properties::Property;
mod python;
mod tensors;

use crate::shapes;
use crate::suggest::suggest;
use crate::types::{
    BOOL, Dim, F64, I64, NONE, PY, Prim, STR, Type, primitive_by_name, primitive_names,
};

/// How a call expression was resolved (recorded for the lowering).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallKind {
    /// A call of a user function.
    Func(String),
    /// `Point(1.0, y=2.0)`: building a struct.
    Construct(String),
    /// A built-in such as `print`, `len`, `Some`, `i64`, `grad`.
    Builtin(String),
    /// `Shape.Circle(1.0)`: building an enum value.
    Variant { enum_name: String, variant: String },
    /// `p.method(...)`.
    Method { struct_name: String, method: String },
    /// `xs.append(x)`.
    Append,
    /// Calling a function value (for example the result of `grad(f)`).
    Value,
    /// `range(...)` as the iterable of a `for`.
    Range,
    /// `__name(...)`: a standard-library intrinsic (stdlib/intrinsics.txt).
    Intrinsic(String),
    /// `xs.pop()`, `xs.sort()` ...: a list method other than `append` (std.list).
    ListMethod(String),
    /// `m.get(k)`, `s.add(v)` ...: a method of a dict or a set.
    MapMethod(String),
    /// A tensor primitive (`shapes.rs`). `args`: which arguments it takes at run time, counted with
    /// the receiver first when `method`. `ints`: what is fixed at compile time (axes, flags).
    Tensor {
        op: &'static str,
        args: Vec<usize>,
        ints: Vec<i64>,
        method: bool,
    },
    /// `orb.parameters(model)`, `orb.update(model, grads, opt)` ...: walks the tensors of a model.
    /// `step`: "Struct::step" of the optimizer, for `update`.
    Model { op: &'static str, step: String },
    /// Something with objects of Python: `call`, `convert` (to the type of the expression), `attempt`, `from_numpy`,
    /// `from_torch`, `numpy`, `torch`.
    Python(&'static str),
    /// `grad(f)(...)`.
    Grad {
        func: String,
        wrt: Vec<usize>,
        record: bool,
    },
}

/// What `except PyError as e:` gives (stdlib/std/python.scep).
pub const PY_ERROR: &str = "std.python.PyError";

/// How an attribute expression was resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttrKind {
    /// `p.x`
    Field,
    /// `Shape.Empty`: a variant without values, used as a value.
    Variant { enum_name: String, variant: String },
}

/// How a name expression was resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameKind {
    Local,
    Const,
    /// A variable of the program (its statements at the top level), read by a function.
    Top,
    /// The built-in `Nothing`.
    Nothing,
    /// A function used as a value (only as the argument of `grad`).
    Func,
}

/// A function or method signature. For a method, `params` leaves out `self`.
#[derive(Clone, Debug, PartialEq)]
pub struct FuncSig {
    pub name: String,
    pub params: Vec<Type>,
    pub ret: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructInfo {
    pub name: String,
    /// Fields in declaration order.
    pub fields: Vec<(String, Type)>,
    /// Names of the fields that have a default value.
    pub defaults: Vec<String>,
    pub methods: Vec<FuncSig>,
    pub is_model: bool,
}

impl StructInfo {
    pub fn field(&self, name: &str) -> Option<&Type> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, t)| t)
    }

    pub fn method(&self, name: &str) -> Option<&FuncSig> {
        self.methods.iter().find(|m| m.name == name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumInfo {
    pub name: String,
    /// Variants in declaration order, with the types of their payloads.
    pub variants: Vec<(String, Vec<Type>)>,
}

impl EnumInfo {
    pub fn variant(&self, name: &str) -> Option<&Vec<Type>> {
        self.variants
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p)
    }
}

/// Everything later stages need to know, produced by a successful `check`.
#[derive(Debug)]
pub struct Checked {
    /// The type of each expression, indexed by `ExprId`.
    pub types: Vec<Type>,
    pub structs: Vec<StructInfo>,
    pub enums: Vec<EnumInfo>,
    pub funcs: Vec<FuncSig>,
    pub consts: Vec<(String, Type)>,
    pub calls: HashMap<u32, CallKind>,
    pub attrs: HashMap<u32, AttrKind>,
    pub names: HashMap<u32, NameKind>,
    /// Tensor expressions whose shape is checked at run time: the shape they must have.
    pub shape_checks: HashMap<u32, Vec<Dim>>,
    /// Expressions whose value becomes an object of Python, because one is needed there.
    pub objects: HashSet<u32>,
    /// Without it, the program is only a module for Python (`@export`).
    pub has_main: bool,
    /// The variables at the top level that functions read, and their types.
    pub tops: Vec<(String, Type)>,
    /// Those of them that an `__exit__` reads, or a function that Python has got: both can run at any time.
    pub read_at_exit: HashSet<String>,
    /// The functions and methods (`Struct::method`) that can run inside of a `try`: they stop when Python raises something.
    pub in_try: HashSet<String>,
    /// For every struct and enum how many values inside of values there are at least. It is not there if a value never ends.
    pub depths: HashMap<String, usize>,
    /// What has `@property_test`, and which functions with `@generator` make the values of which type.
    pub properties: Vec<Property>,
    pub generators: Vec<(Type, String)>,
    /// The record types that `grad` returns: name and fields.
    pub records: Vec<(String, Vec<(String, Type)>)>,
    /// The types of loop variables and of names bound by patterns, by the start of the span they were
    /// declared at (they are not expressions, so `types` does not have them).
    pub bound: HashMap<(usize, String), Type>,
}

impl Checked {
    pub fn ty(&self, e: &Expr) -> &Type {
        &self.types[e.id as usize]
    }

    pub fn struct_info(&self, name: &str) -> Option<&StructInfo> {
        self.structs.iter().find(|s| s.name == name)
    }

    pub fn enum_info(&self, name: &str) -> Option<&EnumInfo> {
        self.enums.iter().find(|e| e.name == name)
    }

    pub fn func(&self, name: &str) -> Option<&FuncSig> {
        self.funcs.iter().find(|f| f.name == name)
    }

    pub fn const_type(&self, name: &str) -> Option<&Type> {
        self.consts.iter().find(|(n, _)| n == name).map(|(_, t)| t)
    }

    /// The variants of an enum-like type: user enums, `Option` and `Result`.
    pub fn variants_of(&self, t: &Type) -> Option<Vec<(String, Vec<Type>)>> {
        variants_of(t, &|name| self.enum_info(name).map(|e| e.variants.clone()))
    }
}

/// A list of variants with the types of their payloads.
type Variants = Vec<(String, Vec<Type>)>;

fn variants_of(t: &Type, enum_variants: &dyn Fn(&str) -> Option<Variants>) -> Option<Variants> {
    match t {
        Type::Enum(name) => enum_variants(name),
        Type::Option(elem) => Some(vec![
            ("Some".to_string(), vec![(**elem).clone()]),
            ("Nothing".to_string(), vec![]),
        ]),
        Type::Result(ok, err) => Some(vec![
            ("Ok".to_string(), vec![(**ok).clone()]),
            ("Err".to_string(), vec![(**err).clone()]),
        ]),
        _ => None,
    }
}

/// Check names, scopes and types. Returns `CompileError` with the E03xx and E04xx diagnostics.
pub fn check(module: &Module) -> Result<Checked, CompileError> {
    let (checked, diagnostics) = check_tolerant(module);
    if diagnostics.is_empty() {
        Ok(checked)
    } else {
        Err(CompileError { diagnostics })
    }
}

/// For editors: the diagnostics, and what is known about the program in spite of them. An expression
/// with an error has the type `Type::Error`.
pub fn check_tolerant(module: &Module) -> (Checked, Vec<Diagnostic>) {
    Checker::new(module).run()
}

// ---- small tables ----

fn is_arithmetic(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
            | BinOp::Div
            | BinOp::FloorDiv
            | BinOp::Mod
            | BinOp::Pow
    )
}

fn is_bitwise(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr
    )
}

fn is_equality(op: BinOp) -> bool {
    matches!(op, BinOp::Eq | BinOp::Ne)
}

fn is_ordering(op: BinOp) -> bool {
    matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
}

/// The numeric conversions `i8(x)` ... `f64(x)`, `int(x)`, `float(x)`.
fn is_conversion(name: &str) -> bool {
    primitive_by_name(name)
        .is_some_and(|p| !matches!(p, Prim::Bool | Prim::Str | Prim::None | Prim::Py))
}

/// The signature of a dict or set method, if `t` has one called `name`.
fn map_method(t: &Type, name: &str) -> Option<(Vec<Type>, Type)> {
    Some(match t {
        Type::Dict(k, v) => {
            let (k, v) = ((**k).clone(), (**v).clone());
            match name {
                "get" => (vec![k], Type::option(v)),
                "get_or" => (vec![k, v.clone()], v),
                "contains" | "remove" => (vec![k], BOOL),
                "keys" => (vec![], Type::list(k)),
                "values" => (vec![], Type::list(v)),
                "clear" => (vec![], NONE),
                "copy" => (vec![], t.clone()),
                _ => return None,
            }
        }
        Type::Vec(p, _) if matches!(name, "sum" | "max" | "min") => (vec![], Type::Prim(*p)),
        Type::Set(e) => {
            let e = (**e).clone();
            match name {
                "add" => (vec![e], NONE),
                "contains" | "remove" => (vec![e], BOOL),
                "items" => (vec![], Type::list(e)),
                "clear" => (vec![], NONE),
                "copy" => (vec![], t.clone()),
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// The list methods besides `append` (std.list).
const LIST_METHODS: [&str; 10] = [
    "pop", "insert", "remove", "index", "contains", "sort", "reverse", "clear", "extend", "copy",
];

/// Built-in functions and constructors: names that are always visible.
pub fn is_builtin_function(name: &str) -> bool {
    matches!(
        name,
        "print"
            | "str"
            | "len"
            | "abs"
            | "min"
            | "max"
            | "sqrt"
            | "range"
            | "grad"
            | "Some"
            | "Ok"
            | "Err"
            | "dict"
            | "set"
    ) || is_conversion(name)
}

fn builtin_function_names() -> Vec<String> {
    let mut v: Vec<String> = [
        "print", "str", "len", "abs", "min", "max", "sqrt", "range", "grad", "Some", "Ok", "Err",
        "dict", "set",
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    v.extend(
        primitive_names()
            .into_iter()
            .filter(|n| is_conversion(n))
            .map(ToString::to_string),
    );
    v
}

fn is_builtin_type_name(name: &str) -> bool {
    matches!(
        name,
        "list" | "Option" | "Result" | "Tensor" | "dict" | "set"
    )
}

/// A number written without a type suffix: its type can adapt to its surroundings.
pub fn literal_like(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int { suffix, .. } | ExprKind::Float { suffix, .. } => suffix.is_empty(),
        ExprKind::Unary { op, operand } => *op == UnOp::Neg && literal_like(operand),
        ExprKind::Binary { op, left, right } => {
            is_arithmetic(*op) && literal_like(left) && literal_like(right)
        }
        _ => false,
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn did_you_mean(guess: Option<String>) -> String {
    guess
        .map(|g| format!("did you mean `{g}`?"))
        .unwrap_or_default()
}

// ---- an insertion-ordered map (Python dicts keep insertion order; the prototype relies on it) ----

#[derive(Clone, Debug)]
struct OrderedMap<V> {
    entries: Vec<(String, V)>,
    index: HashMap<String, usize>,
}

impl<V> OrderedMap<V> {
    fn new() -> Self {
        OrderedMap {
            entries: Vec::new(),
            index: HashMap::new(),
        }
    }

    fn contains(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    fn get(&self, key: &str) -> Option<&V> {
        self.index.get(key).map(|&i| &self.entries[i].1)
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        match self.index.get(key) {
            Some(&i) => Some(&mut self.entries[i].1),
            None => None,
        }
    }

    fn insert(&mut self, key: &str, value: V) {
        if let Some(&i) = self.index.get(key) {
            self.entries[i].1 = value;
        } else {
            self.index.insert(key.to_string(), self.entries.len());
            self.entries.push((key.to_string(), value));
        }
    }

    fn keys(&self) -> Vec<String> {
        self.entries.iter().map(|(k, _)| k.clone()).collect()
    }

    fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, v)| v)
    }
}

// ---- the checker's own view of declarations (it keeps the AST node for each) ----

#[derive(Clone)]
struct Sig<'m> {
    sig: FuncSig,
    node: &'m FuncDef,
}

#[derive(Clone)]
struct SInfo<'m> {
    name: String,
    node: &'m StructDef,
    fields: OrderedMap<Type>,
    defaults: HashSet<String>,
    methods: OrderedMap<Sig<'m>>,
}

#[derive(Clone)]
struct EInfo {
    name: String,
    variants: OrderedMap<Vec<Type>>,
    node_index: usize,
}

/// What `check_pattern` found out about one pattern.
#[derive(Clone, Debug)]
enum PatKind {
    /// Matches everything (`_`, or a name that binds the whole value).
    All,
    /// A variant pattern, with the variant's name.
    Variant(String),
    /// A `True` or `False` literal.
    Bool(bool),
    Other,
}

struct Checker<'m> {
    module: &'m Module,
    errors: Vec<Diagnostic>,
    structs: OrderedMap<SInfo<'m>>,
    enums: OrderedMap<EInfo>,
    funcs: OrderedMap<Sig<'m>>,
    consts: OrderedMap<Type>,
    /// Local variables: a stack of scopes, innermost last. Each block pushes one.
    scopes: Vec<HashMap<String, Type>>,
    loop_depth: usize,
    /// For every loop we are in: the shapes at each `break`, and at each `continue`.
    jumps: Vec<[Vec<tensors::VarShapes>; 2]>,
    /// The declared return type of the function being checked.
    ret: Type,
    types: Vec<Option<Type>>,
    calls: HashMap<u32, CallKind>,
    attrs: HashMap<u32, AttrKind>,
    names: HashMap<u32, NameKind>,
    /// Every `par for`, for the race checker (race.rs).
    par_loops: Vec<crate::race::ParLoop<'m>>,
    /// The variables at the top level, once `main` has been checked.
    tops: HashMap<String, program::Top>,
    /// Which of them each function reads.
    top_reads: HashMap<String, HashSet<String>>,
    read_at_exit: HashSet<String>,
    in_try: HashSet<String>,
    depths: HashMap<String, usize>,
    /// The function that is being checked (`main`, `Point::length`), or ""; and the names that are its own.
    current: String,
    own_names: HashSet<String>,
    properties: Vec<Property>,
    generators: Vec<(Type, String)>,
    objects: HashSet<u32>,
    shape_checks: HashMap<u32, Vec<Dim>>,
    records: Vec<(String, Vec<(String, Type)>)>,
    bound: HashMap<(usize, String), Type>,
    grads: Vec<tensors::GradSite>,
    /// Variables of the current function whose tensor shape was written down (it never changes), and
    /// the dimension variables that can be used as numbers.
    pinned: HashSet<String>,
    dim_names: HashSet<String>,
}

impl<'m> Checker<'m> {
    fn new(module: &'m Module) -> Self {
        Checker {
            module,
            errors: Vec::new(),
            structs: OrderedMap::new(),
            enums: OrderedMap::new(),
            funcs: OrderedMap::new(),
            consts: OrderedMap::new(),
            scopes: vec![HashMap::new()],
            loop_depth: 0,
            jumps: Vec::new(),
            ret: NONE,
            types: vec![None; module.expr_count as usize],
            calls: HashMap::new(),
            attrs: HashMap::new(),
            names: HashMap::new(),
            par_loops: Vec::new(),
            tops: HashMap::new(),
            top_reads: HashMap::new(),
            read_at_exit: HashSet::new(),
            in_try: HashSet::new(),
            depths: HashMap::new(),
            current: String::new(),
            own_names: HashSet::new(),
            properties: Vec::new(),
            generators: Vec::new(),
            shape_checks: HashMap::new(),
            objects: HashSet::new(),
            records: Vec::new(),
            bound: HashMap::new(),
            grads: Vec::new(),
            pinned: HashSet::new(),
            dim_names: HashSet::new(),
        }
    }

    // ---- reporting errors ----

    fn error(
        &mut self,
        code: &'static str,
        title: impl Into<String>,
        span: Span,
        label: impl Into<String>,
        help: impl Into<String>,
    ) -> Type {
        self.errors
            .push(Diagnostic::new(code, title, span, label, help));
        Type::Error
    }

    fn run(mut self) -> (Checked, Vec<Diagnostic>) {
        self.declare_names();
        self.resolve_signatures();
        self.check_bodies();
        if self.errors.is_empty() {
            self.errors = self.check_races();
            let grads = self.check_grads();
            self.errors.extend(grads);
        }
        self.errors.sort_by_key(|d| d.span.start); // stable: ties keep their order
        let errors = std::mem::take(&mut self.errors);
        (self.finish(), errors)
    }

    /// E0415 and E0416 (race.rs), on a program that type-checked.
    fn check_races(&mut self) -> Vec<Diagnostic> {
        let loops = std::mem::take(&mut self.par_loops);
        crate::race::check_races(&self.race_inputs(), &loops)
    }

    /// The types in a struct or an enum.
    fn types_inside(&self, name: &str) -> Vec<Type> {
        let fields = self.structs.get(name).map(|s| s.fields.entries.clone());
        let fields = fields.into_iter().flatten().map(|(_, t)| t);
        let variants = self.enums.get(name).map(|e| e.variants.entries.clone());
        let payloads = variants.into_iter().flatten().flat_map(|(_, p)| p);
        fields.chain(payloads).collect()
    }

    /// The structs and enums that can have an object of Python in them.
    fn with_objects(&self) -> HashSet<String> {
        let inside = |name: &str| self.types_inside(name);
        let names = self.structs.keys().into_iter().chain(self.enums.keys());
        names
            .filter(|n| Type::Struct(n.clone()).holds_object(&inside))
            .collect()
    }

    /// The structs and enums with something in them that can be changed: a list, a dict, a set or a struct.
    fn with_changing_parts(&self) -> HashSet<String> {
        fn has(t: &Type, found: &HashSet<String>) -> bool {
            match t {
                Type::List(_) | Type::Dict(..) | Type::Set(_) | Type::Struct(_) => true,
                Type::Enum(n) => found.contains(n),
                Type::Option(e) => has(e, found),
                Type::Result(a, b) => has(a, found) || has(b, found),
                _ => false,
            }
        }
        let names: Vec<String> = self
            .structs
            .keys()
            .into_iter()
            .chain(self.enums.keys())
            .collect();
        let mut found = HashSet::new();
        loop {
            let new: Vec<String> = names
                .iter()
                .filter(|n| !found.contains(*n))
                .filter(|n| self.types_inside(n).iter().any(|t| has(t, &found)))
                .cloned()
                .collect();
            if new.is_empty() {
                return found;
            }
            found.extend(new);
        }
    }

    /// Every function and method (`Struct.method`), every struct with default values, the constants and more.
    fn race_inputs(&self) -> crate::race::Program<'_> {
        use crate::race::Func;
        let params = |node: &'m FuncDef| node.params.iter().map(|p| p.name.clone()).collect();
        let mut funcs: HashMap<String, Func<'_>> = HashMap::new();
        for sig in self.funcs.values() {
            let f = Func {
                params: params(sig.node),
                body: &sig.node.body,
                defaults: Vec::new(),
                is_struct: false,
            };
            funcs.insert(sig.node.name.clone(), f);
        }
        for info in self.structs.values() {
            for (m, sig) in &info.methods.entries {
                let f = Func {
                    params: params(sig.node),
                    body: &sig.node.body,
                    defaults: Vec::new(),
                    is_struct: false,
                };
                funcs.insert(format!("{}.{m}", info.name), f);
            }
        }
        for info in self.structs.values() {
            let f = Func {
                params: Vec::new(),
                body: &[],
                defaults: self.default_values(&info.name),
                is_struct: true,
            };
            if !f.defaults.is_empty() {
                funcs.insert(info.name.clone(), f);
            }
        }
        crate::race::Program {
            funcs,
            consts: self.consts.keys().into_iter().collect(),
            types: &self.types,
            names: &self.names,
            objects: self.with_objects(),
            holders: self.with_changing_parts(),
        }
    }

    /// What the fields of a struct are if nobody says so.
    fn default_values(&self, name: &str) -> Vec<&'m Expr> {
        let item = self.module.items.iter().find_map(|i| match i {
            Item::Struct(s) if s.name == name => Some(s),
            _ => None,
        });
        let fields = item.into_iter().flat_map(|s| &s.fields);
        fields.filter_map(|f| f.default.as_ref()).collect()
    }

    fn finish(self) -> Checked {
        let has_main = self.funcs.contains("main");
        let structs = self
            .structs
            .values()
            .map(|s| StructInfo {
                name: s.name.clone(),
                fields: s.fields.entries.clone(),
                defaults: s
                    .fields
                    .entries
                    .iter()
                    .filter(|(n, _)| s.defaults.contains(n))
                    .map(|(n, _)| n.clone())
                    .collect(),
                methods: s.methods.values().map(|m| m.sig.clone()).collect(),
                is_model: s.node.is_model,
            })
            .collect();
        let enums = self
            .enums
            .values()
            .map(|e| EnumInfo {
                name: e.name.clone(),
                variants: e.variants.entries.clone(),
            })
            .collect();
        Checked {
            types: self
                .types
                .into_iter()
                .map(|t| t.unwrap_or(Type::Error))
                .collect(),
            structs,
            enums,
            funcs: self.funcs.values().map(|f| f.sig.clone()).collect(),
            consts: self.consts.entries,
            calls: self.calls,
            attrs: self.attrs,
            names: self.names,
            shape_checks: self.shape_checks,
            objects: self.objects,
            has_main,
            tops: program::shared(&self.tops, &self.top_reads),
            read_at_exit: self.read_at_exit,
            in_try: self.in_try,
            depths: self.depths,
            properties: self.properties,
            generators: self.generators,
            records: self.records,
            bound: self.bound,
        }
    }

    // ================= pass 1: declare names =================

    fn declare_global(&mut self, name: &str, span: Span) -> bool {
        let taken = self.structs.contains(name)
            || self.enums.contains(name)
            || self.funcs.contains(name)
            || self.consts.contains(name);
        if taken {
            self.error(
                "E0302",
                format!("`{name}` is already defined"),
                span,
                "this name is used twice",
                "",
            );
        } else if is_builtin_function(name)
            || primitive_by_name(name).is_some()
            || is_builtin_type_name(name)
        {
            self.error(
                "E0302",
                format!("`{name}` is a built-in name"),
                span,
                "choose another name",
                "",
            );
        } else {
            return true;
        }
        false
    }

    fn declare_names(&mut self) {
        let module = self.module;
        for (index, item) in module.items.iter().enumerate() {
            match item {
                Item::Import { .. } => {} // the module loader has merged the imports already
                Item::Func(f) => {
                    if self.declare_global(&f.name, f.name_span) {
                        let sig = FuncSig {
                            name: f.name.clone(),
                            params: vec![],
                            ret: NONE,
                        };
                        self.funcs.insert(&f.name, Sig { sig, node: f });
                    }
                }
                Item::Struct(s) => {
                    if self.declare_global(&s.name, s.name_span) {
                        self.structs.insert(
                            &s.name,
                            SInfo {
                                name: s.name.clone(),
                                node: s,
                                fields: OrderedMap::new(),
                                defaults: HashSet::new(),
                                methods: OrderedMap::new(),
                            },
                        );
                    }
                }
                Item::Enum(e) => {
                    if self.declare_global(&e.name, e.name_span) {
                        self.enums.insert(
                            &e.name,
                            EInfo {
                                name: e.name.clone(),
                                variants: OrderedMap::new(),
                                node_index: index,
                            },
                        );
                    }
                }
                Item::Const(c) => {
                    if self.declare_global(&c.name, c.name_span) {
                        self.consts.insert(&c.name, Type::Error); // real type in pass 2
                    }
                }
            }
        }
    }

    // ================= pass 2: resolve signatures =================

    /// Turn a type written in the source into a `Type` (or report E0303).
    fn resolve_type(&mut self, r: &TypeRef) -> Type {
        let name = r.name.as_str();
        if let Some(p) = primitive_by_name(name) {
            return self.no_args(r, Type::Prim(p));
        }
        match name {
            "list" => {
                return if self.arity(r, 1) {
                    Type::list(self.type_arg(&r.args[0]))
                } else {
                    Type::Error
                };
            }
            "Option" => {
                return if self.arity(r, 1) {
                    Type::option(self.type_arg(&r.args[0]))
                } else {
                    Type::Error
                };
            }
            "Result" => {
                if !self.arity(r, 2) {
                    return Type::Error;
                }
                let ok = self.type_arg(&r.args[0]);
                let err = self.type_arg(&r.args[1]);
                return Type::result(ok, err);
            }
            "Tensor" => return self.resolve_tensor(r),
            "vec" => {
                if let [TypeArg::Type(t), TypeArg::Int { value, .. }] = &r.args[..]
                    && let Some(p) = primitive_by_name(&t.name).filter(Prim::in_vector)
                    && [2, 4, 8, 16].contains(value)
                {
                    return Type::Vec(p, *value as u32);
                }
                return self.error(
                    "E0303",
                    "not a vector type",
                    r.span,
                    "",
                    "write `vec[f32, 8]`: lanes of f32, f64, i32 or i64, and 2, 4, 8 or 16 of them",
                );
            }
            "dict" | "set" => {
                if !self.arity(r, if name == "dict" { 2 } else { 1 }) {
                    return Type::Error;
                }
                let key = self.type_arg(&r.args[0]);
                if !key.is_error() && !key.is_hashable() {
                    let what = if name == "dict" { "keys" } else { "items" };
                    let span = r.args[0].span();
                    return self.error(
                        "E0303",
                        format!("`{name}` {what} must be integers, bool or str"),
                        span,
                        format!("found {key}"),
                        "",
                    );
                }
                if name == "set" {
                    return if key.is_error() {
                        Type::Error
                    } else {
                        Type::Set(Box::new(key))
                    };
                }
                let val = self.type_arg(&r.args[1]);
                if key.is_error() || val.is_error() {
                    return Type::Error;
                }
                return Type::Dict(Box::new(key), Box::new(val));
            }
            _ => {}
        }
        if self.structs.contains(name) {
            return self.no_args(r, Type::Struct(name.to_string()));
        }
        if self.enums.contains(name) {
            return self.no_args(r, Type::Enum(name.to_string()));
        }
        let mut known: Vec<String> = primitive_names()
            .into_iter()
            .map(ToString::to_string)
            .collect();
        known
            .extend(["list", "Option", "Result", "Tensor", "dict", "set"].map(ToString::to_string));
        known.extend(self.structs.keys());
        known.extend(self.enums.keys());
        let guess = suggest(name, &known);
        self.error(
            "E0303",
            format!("unknown type `{name}`"),
            r.span,
            "this type does not exist",
            did_you_mean(guess),
        )
    }

    fn no_args(&mut self, r: &TypeRef, t: Type) -> Type {
        if !r.args.is_empty() {
            return self.error(
                "E0303",
                format!("`{}` takes no type arguments", r.name),
                r.span,
                "",
                "",
            );
        }
        t
    }

    fn arity(&mut self, r: &TypeRef, n: usize) -> bool {
        if r.args.len() != n {
            self.error(
                "E0303",
                format!("`{}` takes {n} type argument{}", r.name, plural(n)),
                r.span,
                format!("found {}", r.args.len()),
                "",
            );
            return false;
        }
        true
    }

    fn type_arg(&mut self, arg: &TypeArg) -> Type {
        match arg {
            TypeArg::Int { span, .. } => {
                self.error("E0303", "expected a type, found a number", *span, "", "")
            }
            TypeArg::Any { span } | TypeArg::Rest { span, .. } => {
                self.error("E0303", "expected a type, found a dimension", *span, "", "")
            }
            TypeArg::Type(t) => self.resolve_type(t),
        }
    }

    fn resolve_signatures(&mut self) {
        let module = self.module;
        for name in self.enums.keys() {
            let Some(info) = self.enums.get(&name) else {
                continue;
            };
            let Item::Enum(node) = &module.items[info.node_index] else {
                continue;
            };
            for variant in &node.variants {
                if self
                    .enums
                    .get(&name)
                    .is_some_and(|e| e.variants.contains(&variant.name))
                {
                    self.error(
                        "E0302",
                        format!("variant `{}` is defined twice", variant.name),
                        variant.span,
                        "",
                        "",
                    );
                    continue;
                }
                let payload: Vec<Type> = variant
                    .payload
                    .iter()
                    .map(|t| self.resolve_type(t))
                    .collect();
                if let Some(e) = self.enums.get_mut(&name) {
                    e.variants.insert(&variant.name, payload);
                }
            }
        }
        for name in self.structs.keys() {
            self.resolve_struct(&name);
        }
        for name in self.funcs.keys() {
            let node = self.funcs.get(&name).map(|s| s.node);
            if let Some(node) = node {
                let (params, ret) = self.resolve_function(node, false);
                if let Some(s) = self.funcs.get_mut(&name) {
                    s.sig.params = params;
                    s.sig.ret = ret;
                }
            }
        }
        for item in &module.items {
            if let Item::Const(c) = item
                && self.consts.contains(&c.name)
            {
                let t = self.resolve_type(&c.ty);
                self.consts.insert(&c.name, t);
            }
        }
    }

    fn resolve_struct(&mut self, name: &str) {
        let Some(node) = self.structs.get(name).map(|s| s.node) else {
            return;
        };
        for fld in &node.fields {
            if self
                .structs
                .get(name)
                .is_some_and(|s| s.fields.contains(&fld.name))
            {
                self.error(
                    "E0302",
                    format!("field `{}` is defined twice", fld.name),
                    fld.span,
                    "",
                    "",
                );
                continue;
            }
            let t = self.resolve_type(&fld.ty);
            if let Some(s) = self.structs.get_mut(name) {
                s.fields.insert(&fld.name, t);
                if fld.default.is_some() {
                    s.defaults.insert(fld.name.clone());
                }
            }
        }
        for method in &node.methods {
            let dup = self.structs.get(name).is_some_and(|s| {
                s.methods.contains(&method.name) || s.fields.contains(&method.name)
            });
            if dup {
                self.error(
                    "E0302",
                    format!("`{}` is defined twice", method.name),
                    method.name_span,
                    "",
                    "",
                );
                continue;
            }
            let (params, ret) = self.resolve_function(method, true);
            let sig = FuncSig {
                name: method.name.clone(),
                params,
                ret,
            };
            if let Some(s) = self.structs.get_mut(name) {
                s.methods.insert(&method.name, Sig { sig, node: method });
            }
        }
    }

    /// The parameter types (without `self`) and the return type of a function or method.
    fn resolve_function(&mut self, node: &'m FuncDef, is_method: bool) -> (Vec<Type>, Type) {
        let mut params: &[scepter_syntax::ast::Param] = &node.params;
        if is_method {
            if params.is_empty() || params[0].name != "self" || params[0].ty.is_some() {
                self.error(
                    "E0402",
                    "a method must take `self` as its first parameter",
                    node.name_span,
                    "",
                    "write `def name(self, ...)`",
                );
            }
            params = if params.is_empty() {
                params
            } else {
                &params[1..]
            };
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let mut types = Vec::new();
        for param in params {
            if param.name == "self" {
                self.error(
                    "E0402",
                    "`self` is only the first parameter of a method",
                    param.span,
                    "",
                    "",
                );
            } else if seen.contains(param.name.as_str()) {
                self.error(
                    "E0302",
                    format!("parameter `{}` is defined twice", param.name),
                    param.span,
                    "",
                    "",
                );
            }
            seen.insert(&param.name);
            types.push(match &param.ty {
                Some(t) => self.resolve_type(t),
                None => Type::Error,
            });
        }
        let ret = match &node.ret {
            Some(t) => self.resolve_type(t),
            None => NONE,
        };
        (types, ret)
    }

    // ================= pass 3: check the bodies =================

    fn check_bodies(&mut self) {
        let module = self.module;
        self.check_program();
        for item in &module.items {
            match item {
                Item::Const(c) => {
                    if let Some(t) = self.consts.get(&c.name).cloned() {
                        self.check(&c.value, &t);
                    }
                }
                Item::Struct(s) => self.check_struct(s),
                _ => {}
            }
        }
        for name in self.funcs.keys() {
            if let Some(s) = self.funcs.get(&name).cloned()
                && !s.node.top_level
            {
                self.check_function(&s, None);
            }
        }
        self.check_order();
        self.find_in_try();
        self.check_exports();
        self.check_properties();
        self.check_main();
    }

    fn check_struct(&mut self, node: &'m StructDef) {
        let Some(info) = self.structs.get(&node.name).cloned() else {
            return;
        };
        if !std::ptr::eq(info.node, node) {
            return;
        }
        for fld in &node.fields {
            if let Some(default) = &fld.default
                && let Some(t) = info.fields.get(&fld.name)
            {
                self.check(default, t);
            }
        }
        for method in &node.methods {
            if let Some(sig) = info.methods.get(&method.name)
                && std::ptr::eq(sig.node, method)
            {
                self.check_function(sig, Some(&info));
            }
        }
    }

    fn check_main(&mut self) {
        match self.funcs.get("main").cloned() {
            // What has `@export` is for Python: `scepter build --python-module`.
            None if self.has_exports() => {}
            None => {
                self.error(
                    "E0304",
                    "no `main` function",
                    Span {
                        line: 1,
                        col: 1,
                        start: 0,
                        end: 0,
                    },
                    "the program has nothing to run",
                    "add `def main():`",
                );
            }
            Some(main) => {
                if !main.sig.params.is_empty() || main.sig.ret != NONE {
                    self.error(
                        "E0402",
                        "`main` takes no parameters and returns nothing",
                        main.node.name_span,
                        "",
                        "",
                    );
                }
            }
        }
    }

    fn check_function(&mut self, sig: &Sig<'m>, owner: Option<&SInfo<'m>>) {
        let node = sig.node;
        self.scopes = vec![HashMap::new()];
        self.loop_depth = 0;
        self.ret = sig.sig.ret.clone();
        if let Some(owner) = owner {
            self.scopes[0].insert("self".to_string(), Type::Struct(owner.name.clone()));
        }
        let params = if owner.is_some() && !node.params.is_empty() {
            &node.params[1..]
        } else {
            &node.params[..]
        };
        for (param, ptype) in params.iter().zip(&sig.sig.params) {
            self.scopes[0].insert(param.name.clone(), ptype.clone());
        }
        self.pinned.clear();
        self.dim_names.clear();
        self.declare_dims(&sig.sig.params);
        self.current = match owner {
            Some(owner) => format!("{}::{}", owner.name, node.name),
            None => node.name.clone(),
        };
        self.own_names = node.params.iter().map(|p| p.name.clone()).collect();
        assigned(&node.body, &mut self.own_names);
        self.check_statements(&node.body);
        self.current.clear();
        if sig.sig.ret != NONE && !sig.sig.ret.is_error() && !returns(&node.body) {
            self.error(
                "E0411",
                format!(
                    "function `{}` can reach its end without returning a value",
                    node.name
                ),
                node.name_span,
                format!("it should return {} on every path", sig.sig.ret),
                "add a `return` at the end",
            );
        }
    }

    // ================= scopes =================

    fn lookup_var(&self, name: &str) -> Option<Type> {
        self.scopes.iter().rev().find_map(|s| s.get(name).cloned())
    }

    fn declare_var(&mut self, name: &str, t: Type, span: Span) {
        if self.lookup_var(name).is_some() || self.consts.contains(name) {
            self.error(
                "E0302",
                format!("`{name}` is already defined"),
                span,
                "a name in an inner block cannot reuse an outer name",
                "choose another name, or assign to the existing variable",
            );
            return;
        }
        self.bound.insert((span.start, name.to_string()), t.clone());
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), t);
        }
    }

    fn visible_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.scopes.iter().flat_map(|s| s.keys().cloned()).collect();
        names.extend(self.consts.keys());
        names.extend(self.funcs.keys());
        names.extend(self.structs.keys());
        names.extend(self.enums.keys());
        names.extend(builtin_function_names());
        names.push("Nothing".to_string());
        names
    }

    fn enum_variants(&self, name: &str) -> Option<Vec<(String, Vec<Type>)>> {
        self.enums.get(name).map(|e| e.variants.entries.clone())
    }

    fn variants_of(&self, t: &Type) -> Option<Vec<(String, Vec<Type>)>> {
        variants_of(t, &|name| self.enum_variants(name))
    }

    fn set_type(&mut self, e: &Expr, t: Type) {
        self.types[e.id as usize] = Some(t);
    }

    // ================= statements =================

    fn check_statements(&mut self, stmts: &'m [Stmt]) {
        for s in stmts {
            self.check_stmt(s);
        }
    }

    /// A block opens a scope: names declared inside are not visible after it.
    fn check_block(&mut self, stmts: &'m [Stmt]) {
        self.scopes.push(HashMap::new());
        self.check_statements(stmts);
        self.scopes.pop();
    }

    fn check_stmt(&mut self, s: &'m Stmt) {
        match &s.kind {
            StmtKind::Expr(e) => {
                self.infer(e, None);
            }
            StmtKind::Assign {
                target,
                annotation,
                value,
            } => {
                self.check_assign(target, annotation.as_ref(), value);
            }
            StmtKind::AugAssign { op, target, value } => {
                self.check_aug_assign(s.span, *op, target, value);
            }
            StmtKind::Return(value) => self.check_return(s, value.as_ref()),
            StmtKind::If { cond, body, orelse } => {
                self.check_condition(cond);
                let before = self.shapes_now();
                self.check_block(body);
                let after = self.shapes_now();
                self.set_shapes(&before);
                self.check_block(orelse);
                let other = self.shapes_now();
                // A path that has left does not reach the code after the `if`.
                let joined = match (leaves(body), leaves(orelse)) {
                    (true, false) => other,
                    (false, true) => after,
                    _ => Self::join_shapes(&after, &other),
                };
                self.set_shapes(&joined);
            }
            StmtKind::While { cond, body } => {
                self.check_loop(&mut |c| {
                    c.check_condition(cond);
                    c.loop_depth += 1;
                    c.check_block(body);
                    c.loop_depth -= 1;
                });
            }
            StmtKind::For {
                var,
                var_span,
                iterable,
                body,
                parallel,
            } => {
                if *parallel {
                    let mut outer: HashSet<String> =
                        self.scopes.iter().flat_map(|s| s.keys().cloned()).collect();
                    if !self.current.is_empty() {
                        // Those at the top level, which this function can read.
                        let mine = |n: &&String| !self.own_names.contains(*n);
                        outer.extend(self.tops.keys().filter(mine).cloned());
                    }
                    self.par_loops.push(crate::race::ParLoop { stmt: s, outer });
                }
                self.check_for(var, *var_span, iterable, body);
            }
            StmtKind::Match { subject, cases } => self.check_match(subject, cases),
            StmtKind::Comptime(body) => self.check_block(body),
            StmtKind::With { context, var, body } => self.check_with(context, var.as_ref(), body),
            StmtKind::Try { body, var, handler } => {
                let before = self.shapes_now();
                self.check_block(body);
                let after = self.shapes_now();
                // An exception can come before and after each assignment in the block.
                let caught = self.shapes_on_the_way(body, &before, &after);
                self.set_shapes(&caught);
                self.scopes.push(HashMap::new());
                if let Some((name, span)) = var {
                    self.declare_var(name, Type::Struct(PY_ERROR.to_string()), *span);
                }
                self.check_statements(handler);
                self.scopes.pop();
                let other = self.shapes_now();
                let joined = match (leaves(body), leaves(handler)) {
                    (true, false) => other,
                    (false, true) => after,
                    _ => Self::join_shapes(&after, &other),
                };
                self.set_shapes(&joined);
            }
            StmtKind::Break | StmtKind::Continue => {
                let shapes = self.shapes_now();
                if let Some(all) = self.jumps.last_mut() {
                    all[usize::from(matches!(s.kind, StmtKind::Continue))].push(shapes);
                }
                if self.loop_depth == 0 {
                    let word = if matches!(s.kind, StmtKind::Break) {
                        "break"
                    } else {
                        "continue"
                    };
                    self.error(
                        "E0305",
                        format!("`{word}` outside a loop"),
                        s.span,
                        "there is no loop here",
                        "",
                    );
                }
            }
            StmtKind::Pass => {}
        }
    }

    fn check_condition(&mut self, cond: &'m Expr) {
        let t = self.infer(cond, Some(&BOOL));
        // An object counts as true or false as it does in Python.
        if t != BOOL && t != PY && !t.is_error() {
            self.error(
                "E0408",
                "condition must be a bool",
                cond.span,
                format!("found {t}"),
                "compare explicitly, for example `x != 0`",
            );
        }
    }

    fn check_assign(&mut self, target: &'m Expr, annotation: Option<&'m TypeRef>, value: &'m Expr) {
        if let ExprKind::Name(name) = &target.kind {
            self.check_name_assign(target, name, annotation, value);
            return;
        }
        // `xs[i] = v` and `p.x = v`: the target is read as an expression to find its type.
        let target_type = self.infer(target, None);
        if let ExprKind::Index { obj, .. } | ExprKind::Attribute { obj, .. } = &target.kind
            && self.types[obj.id as usize] == Some(PY)
        {
            self.python_value(value);
            return;
        }
        if let ExprKind::Attribute { obj, .. } = &target.kind
            && let ExprKind::Name(n) = &obj.kind
            && self.enums.contains(n)
            && self.lookup_var(n).is_none()
        {
            self.error(
                "E0413",
                "cannot assign to an enum variant",
                target.span,
                "",
                "",
            );
        }
        if let (ExprKind::Index { obj, .. }, Type::Tensor { dtype, .. }) =
            (&target.kind, &target_type)
            && matches!(self.types[obj.id as usize], Some(Type::Tensor { .. }))
        {
            // `x[i] = 0.0` fills the item.
            let t = self.infer(value, Some(&Type::Prim(*dtype)));
            if t.is_error() || shapes::number_fits(*dtype, &t) {
                return;
            }
            if !self.accept(value, &t, &target_type) {
                self.mismatch(value.span, &target_type, &t);
            }
            return;
        }
        self.check(value, &target_type);
    }

    fn check_name_assign(
        &mut self,
        target: &'m Expr,
        name: &str,
        annotation: Option<&'m TypeRef>,
        value: &'m Expr,
    ) {
        let existing = self.lookup_var(name);
        if let Some(annotation) = annotation {
            let declared = self.resolve_type(annotation);
            let declared = self.open_dims(&declared);
            self.check(value, &declared);
            self.declare_var(name, declared.clone(), target.span);
            self.pinned.insert(name.to_string());
            self.set_type(target, declared);
        } else if let Some(existing) = &existing
            && self.reassign_tensor(name, existing, value)
        {
            self.set_type(target, existing.clone());
        } else if let Some(existing) = existing {
            self.check(value, &existing); // a reassignment keeps the type
            self.set_type(target, existing);
        } else if self.consts.contains(name) {
            self.infer(value, None);
            self.error(
                "E0413",
                format!("cannot assign to the constant `{name}`"),
                target.span,
                "constants cannot be changed",
                "",
            );
        } else {
            let mut t = self.infer(value, None);
            if t == NONE {
                t = self.error(
                    "E0401",
                    "this expression has no value",
                    value.span,
                    "it returns None, so there is nothing to store",
                    "",
                );
            }
            self.pinned.remove(name);
            // a new variable, visible to the end of this block
            if let Some(scope) = self.scopes.last_mut() {
                scope.insert(name.to_string(), t.clone());
            }
            self.set_type(target, t);
        }
    }

    fn check_aug_assign(&mut self, span: Span, op: BinOp, target: &'m Expr, value: &'m Expr) {
        if let ExprKind::Name(n) = &target.kind
            && self.consts.contains(n)
            && self.lookup_var(n).is_none()
        {
            self.error(
                "E0413",
                format!("cannot assign to the constant `{n}`"),
                target.span,
                "",
                "",
            );
            self.infer(value, None);
            return;
        }
        let tt = self.infer(target, None);
        let hint = if tt.is_numeric() { Some(&tt) } else { None };
        let vt = self.infer(value, hint);
        if tt.is_error() || vt.is_error() {
            return;
        }
        if tt == PY {
            self.python_binary([(target, &tt), (value, &vt)]);
            return;
        }
        if matches!(tt, Type::Tensor { .. }) && vt != PY {
            let result = self.tensor_binary(value, op, &tt, &vt);
            if !result.is_error() && shapes::compatible(&result, &tt) == shapes::Fit::No {
                self.mismatch(value.span, &tt, &result);
            }
            return;
        }
        if vt != tt {
            self.mismatch(value.span, &tt, &vt);
            return;
        }
        self.operator_result(span, op, &tt);
    }

    fn check_return(&mut self, s: &'m Stmt, value: Option<&'m Expr>) {
        let ret = self.ret.clone();
        let Some(value) = value else {
            if ret != NONE && !ret.is_error() {
                self.error(
                    "E0403",
                    "this `return` needs a value",
                    s.span,
                    format!("the function returns {ret}"),
                    "",
                );
            }
            return;
        };
        let t = self.infer(value, Some(&ret));
        if t.is_error() || ret.is_error() {
            return;
        }
        if ret != NONE && self.accept(value, &t, &ret) {
            return;
        }
        if self.tensor_mismatch(value.span, &ret, &t).is_some() {
            return;
        }
        if ret == NONE {
            self.error(
                "E0403",
                "this function returns nothing",
                value.span,
                "it has no `->` return type",
                "add `-> type` to the function, or remove the value",
            );
        } else if t != ret {
            self.error(
                "E0403",
                "mismatched return type",
                value.span,
                format!("expected {ret}, found {t}"),
                conversion_help(&ret, &t),
            );
        }
    }

    fn check_for(&mut self, var: &str, var_span: Span, it: &'m Expr, body: &'m [Stmt]) {
        let is_range = matches!(
            &it.kind,
            ExprKind::Call { func, .. }
                if matches!(&func.kind, ExprKind::Name(n) if n == "range")
                    && self.lookup_var("range").is_none()
        );
        let var_type = if is_range {
            self.calls.insert(it.id, CallKind::Range);
            self.range_type(it)
        } else {
            let t = self.infer(it, None);
            match t {
                Type::List(elem) | Type::Set(elem) | Type::Dict(elem, _) => *elem,
                Type::Error => Type::Error,
                PY => PY,
                other => self.error(
                    "E0407",
                    format!("cannot loop over a value of type {other}"),
                    it.span,
                    "a `for` loop needs a list, dict, set or `range(...)`",
                    "",
                ),
            }
        };
        self.check_loop(&mut |c| {
            c.scopes.push(HashMap::new());
            c.declare_var(var, var_type.clone(), var_span);
            c.loop_depth += 1;
            c.check_statements(body);
            c.loop_depth -= 1;
            c.scopes.pop();
        });
    }

    /// The type of the loop variable for `range(...)`: one integer type for all arguments.
    fn range_type(&mut self, call: &'m Expr) -> Type {
        let ExprKind::Call { args, .. } = &call.kind else {
            return Type::Error;
        };
        if !(1..=3).contains(&args.len()) || args.iter().any(|a| a.name.is_some()) {
            return self.error(
                "E0402",
                "`range` takes 1 to 3 arguments",
                call.span,
                "range(stop), range(start, stop) or range(start, stop, step)",
                "",
            );
        }
        // An argument with a known type decides the type; plain literals adapt to it.
        let mut anchor: Option<Type> = None;
        for a in args {
            if !literal_like(&a.value) {
                anchor = Some(self.infer(&a.value, None));
                break;
            }
        }
        let anchor = anchor.unwrap_or(I64);
        if anchor.is_error() {
            return Type::Error;
        }
        if !anchor.is_int() {
            return self.error(
                "E0401",
                "`range` needs integers",
                args[0].value.span,
                format!("found {anchor}"),
                "",
            );
        }
        for a in args {
            let known = self.types[a.value.id as usize].clone();
            let t = match known {
                Some(t) if !literal_like(&a.value) => t,
                _ => self.infer(&a.value, Some(&anchor)),
            };
            if t != anchor && !t.is_error() {
                self.mismatch(a.value.span, &anchor, &t);
            }
        }
        anchor
    }

    // ---- match ----

    fn check_match(&mut self, subject_expr: &'m Expr, cases: &'m [scepter_syntax::ast::Case]) {
        let subject = self.infer(subject_expr, None);
        let variants = self.variants_of(&subject);
        let mut covered: HashSet<String> = HashSet::new();
        let mut catch_all = false;
        let mut bools: HashSet<bool> = HashSet::new();
        for case in cases {
            self.scopes.push(HashMap::new());
            match self.check_pattern(&case.pattern, &subject, variants.as_deref()) {
                PatKind::All => catch_all = true,
                PatKind::Bool(b) => {
                    bools.insert(b);
                }
                PatKind::Variant(v) => {
                    covered.insert(v);
                }
                PatKind::Other => {}
            }
            self.check_statements(&case.body);
            self.scopes.pop();
        }
        if subject.is_error() || catch_all {
            return;
        }
        if let Some(variants) = &variants {
            let missing: Vec<&(String, Vec<Type>)> = variants
                .iter()
                .filter(|(v, _)| !covered.contains(v))
                .collect();
            if !missing.is_empty() {
                // Suggest the exact cases to add, for example `case Rect(_, _):`.
                let shown: Vec<String> = missing
                    .iter()
                    .take(3)
                    .map(|(v, payload)| {
                        if payload.is_empty() {
                            v.clone()
                        } else {
                            format!("{v}({})", vec!["_"; payload.len()].join(", "))
                        }
                    })
                    .collect();
                let cases_text = shown
                    .iter()
                    .map(|p| format!("`case {p}:`"))
                    .collect::<Vec<_>>()
                    .join(" and ");
                let names: Vec<&str> = missing.iter().map(|(v, _)| v.as_str()).collect();
                self.error(
                    "E0405",
                    "non-exhaustive match",
                    subject_expr.span,
                    format!("missing: {}", names.join(", ")),
                    format!("add {cases_text}, or a `case _:`"),
                );
            }
        } else if subject == BOOL {
            if !(bools.contains(&true) && bools.contains(&false)) {
                self.error(
                    "E0405",
                    "non-exhaustive match",
                    subject_expr.span,
                    "a bool needs both True and False",
                    "add the missing case, or a `case _:`",
                );
            }
        } else {
            self.error(
                "E0405",
                "non-exhaustive match",
                subject_expr.span,
                format!("matching a {subject} needs a final `case _:`"),
                "numbers and strings have too many values to list",
            );
        }
    }

    /// Check one pattern against the matched type and declare what it binds.
    fn check_pattern(
        &mut self,
        pat: &'m Pattern,
        subject: &Type,
        variants: Option<&[(String, Vec<Type>)]>,
    ) -> PatKind {
        let bad = subject.is_error();
        match &pat.kind {
            PatternKind::Wildcard => PatKind::All,
            PatternKind::Name(name) => {
                if let Some(variants) = variants
                    && let Some((_, payload)) = variants.iter().find(|(v, _)| v == name)
                {
                    if !payload.is_empty() {
                        self.error(
                            "E0412",
                            format!("variant `{name}` carries {} value(s)", payload.len()),
                            pat.span,
                            "this pattern ignores them",
                            format!("write `{name}({})`", vec!["_"; payload.len()].join(", ")),
                        );
                    }
                    return PatKind::Variant(name.clone());
                }
                self.declare_var(name, subject.clone(), pat.span); // binds the whole value
                PatKind::All
            }
            PatternKind::Literal(lit) => {
                let t = self.infer(lit, if bad { None } else { Some(subject) });
                if !bad && !t.is_error() && t != *subject {
                    self.error(
                        "E0412",
                        "pattern does not fit the matched value",
                        pat.span,
                        format!("expected {subject}, found {t}"),
                        "",
                    );
                }
                match lit.kind {
                    ExprKind::Bool(b) => PatKind::Bool(b),
                    _ => PatKind::Other,
                }
            }
            PatternKind::Variant {
                enum_name,
                variant,
                bindings,
            } => {
                if bad {
                    return PatKind::Other;
                }
                let Some(variants) = variants else {
                    self.error(
                        "E0412",
                        "pattern does not fit the matched value",
                        pat.span,
                        format!("a {subject} has no variants"),
                        "",
                    );
                    return PatKind::Other;
                };
                if let Some(en) = enum_name {
                    let expected_enum = match subject {
                        Type::Enum(n) => Some(n.as_str()),
                        _ => None,
                    };
                    if Some(en.as_str()) != expected_enum {
                        let shown = expected_enum.map_or_else(|| subject.to_string(), String::from);
                        self.error(
                            "E0412",
                            "pattern does not fit the matched value",
                            pat.span,
                            format!("expected {shown}, found {en}"),
                            "",
                        );
                        return PatKind::Other;
                    }
                }
                let Some((_, payload)) = variants.iter().find(|(v, _)| v == variant) else {
                    let names: Vec<&str> = variants.iter().map(|(v, _)| v.as_str()).collect();
                    let guess = suggest(variant, &names);
                    self.error(
                        "E0404",
                        format!("no variant `{variant}` in {subject}"),
                        pat.span,
                        "",
                        did_you_mean(guess),
                    );
                    return PatKind::Other;
                };
                if bindings.len() != payload.len() {
                    self.error(
                        "E0412",
                        format!("variant `{variant}` carries {} value(s)", payload.len()),
                        pat.span,
                        format!("this pattern has {}", bindings.len()),
                        "",
                    );
                    return PatKind::Variant(variant.clone());
                }
                for (name, ptype) in bindings.iter().zip(payload) {
                    if let Some(name) = name {
                        self.declare_var(name, ptype.clone(), pat.span);
                    }
                }
                PatKind::Variant(variant.clone())
            }
        }
    }

    // ================= expressions =================

    /// Infer `e` where `expected` is required, and report E0401 if it is something else.
    fn check(&mut self, e: &'m Expr, expected: &Type) -> Type {
        let t = self.infer(e, Some(expected));
        if t.is_error() || expected.is_error() || t == *expected || self.accept(e, &t, expected) {
            return t;
        }
        self.mismatch(e.span, expected, &t);
        Type::Error
    }

    fn mismatch(&mut self, span: Span, expected: &Type, found: &Type) {
        if self.tensor_mismatch(span, expected, found).is_some() {
            return;
        }
        self.error(
            "E0401",
            "mismatched types",
            span,
            format!("expected {expected}, found {found}"),
            conversion_help(expected, found),
        );
    }

    /// The type of `e`, also stored in the type table. `expected` is only a hint.
    fn infer(&mut self, e: &'m Expr, expected: Option<&Type>) -> Type {
        if expected == Some(&PY) && matches!(e.kind, ExprKind::List(_)) {
            // A list for Python may have anything in it.
            return if self.python_value(e) {
                PY
            } else {
                Type::Error
            };
        }
        let t = match &e.kind {
            ExprKind::Int { value, suffix } => self.infer_int(e, *value, suffix, expected, false),
            ExprKind::Float { suffix, .. } => infer_float(suffix, expected),
            ExprKind::Str(_) => STR,
            ExprKind::Bool(_) => BOOL,
            ExprKind::None => NONE,
            ExprKind::Name(_) => self.infer_name(e, expected),
            ExprKind::List(items) => self.infer_list(e, items, expected),
            ExprKind::Tuple(_) | ExprKind::Slice(_) => {
                let what = if matches!(e.kind, ExprKind::Slice(_)) {
                    "a slice"
                } else {
                    "more than one index"
                };
                self.error(
                    "E0209",
                    format!("{what} works only with objects of Python"),
                    e.span,
                    "",
                    "for a list, copy the items in a loop; for a text there is `std.string.slice`",
                )
            }
            ExprKind::Unary { op, operand } => self.infer_unary(*op, operand, expected),
            ExprKind::Binary { op, left, right } => {
                self.infer_binary(e, *op, left, right, expected)
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => self.infer_ternary(cond, then, otherwise, expected),
            ExprKind::Call { .. } => self.infer_call(e, expected),
            ExprKind::Index { obj, index } => self.infer_index(obj, index),
            ExprKind::Attribute { .. } => self.infer_attribute(e),
        };
        self.set_type(e, t.clone());
        t
    }

    // ---- literals ----

    fn infer_int(
        &mut self,
        e: &Expr,
        value: u128,
        suffix: &str,
        expected: Option<&Type>,
        negated: bool,
    ) -> Type {
        let t = if !suffix.is_empty() {
            primitive_by_name(suffix).map_or(I64, Type::Prim)
        } else if let Some(x) = expected.filter(|x| x.is_numeric()) {
            x.clone() // an integer literal can be any number type; a float type too
        } else {
            I64
        };
        if let Type::Prim(p) = &t
            && let Some((low, high)) = p.int_range()
        {
            let signed = i128::try_from(value)
                .ok()
                .map(|v| if negated { -v } else { v });
            if !signed.is_some_and(|v| low <= v && v <= high) {
                let shown = match signed {
                    Some(v) => v.to_string(),
                    None => format!("{}{value}", if negated { "-" } else { "" }),
                };
                return self.error(
                    "E0410",
                    "literal out of range",
                    e.span,
                    format!("{shown} does not fit in {t} ({low} to {high})"),
                    "",
                );
            }
        }
        t
    }

    // ---- names ----

    fn infer_name(&mut self, e: &Expr, expected: Option<&Type>) -> Type {
        let ExprKind::Name(name) = &e.kind else {
            return Type::Error;
        };
        if let Some(local) = self.lookup_var(name) {
            self.names.insert(e.id, NameKind::Local);
            return local;
        }
        if let Some(t) = self.consts.get(name) {
            let t = t.clone();
            self.names.insert(e.id, NameKind::Const);
            return t;
        }
        if let Some(t) = self.read_top(name) {
            self.names.insert(e.id, NameKind::Top);
            return t;
        }
        if name == "Nothing" {
            return match expected {
                Some(t @ Type::Option(_)) => {
                    self.names.insert(e.id, NameKind::Nothing);
                    t.clone()
                }
                Some(Type::Error) => Type::Error,
                _ => self.error(
                    "E0406",
                    "cannot infer the type of `Nothing`",
                    e.span,
                    "it could be an Option of anything",
                    "give the variable a type, for example `x: Option[i64] = Nothing`",
                ),
            };
        }
        if self.funcs.contains(name) || is_builtin_function(name) {
            return self.error(
                "E0401",
                format!("`{name}` is a function, not a value"),
                e.span,
                "functions can only be called, piped into or passed to `grad`",
                format!("call it: `{name}(...)`"),
            );
        }
        if self.structs.contains(name) || self.enums.contains(name) {
            return self.error(
                "E0401",
                format!("`{name}` is a type, not a value"),
                e.span,
                "use it to build a value",
                "",
            );
        }
        if self.tops.contains_key(name) && !self.current.is_empty() {
            return self.error(
                "E0301",
                format!("cannot find `{name}`"),
                e.span,
                "a function can read what is at the top level, but not change it",
                format!("`{name}` is a variable of this function, because it assigns it: use another name, or take it as a parameter and return the new value"),
            );
        }
        let guess = suggest(name, &self.visible_names());
        self.error(
            "E0301",
            format!("cannot find `{name}`"),
            e.span,
            "not defined in this scope",
            did_you_mean(guess),
        )
    }

    fn infer_list(&mut self, e: &'m Expr, items: &'m [Expr], expected: Option<&Type>) -> Type {
        if let Some(Type::Error) = expected {
            // the annotation was already reported
            for item in items {
                self.infer(item, None);
            }
            return Type::Error;
        }
        if let Some(t @ Type::List(elem)) = expected {
            for item in items {
                self.check(item, elem);
            }
            return t.clone();
        }
        if items.is_empty() {
            return self.error(
                "E0406",
                "cannot infer the type of an empty list",
                e.span,
                "it could hold anything",
                "give the variable a type, for example `xs: list[i64] = []`",
            );
        }
        let mut first = self.infer(&items[0], None);
        for item in &items[1..] {
            if let Type::Tensor { dtype, dims } = &first {
                // Tensors of different sizes make a list of tensors with `?`.
                let t = self.infer(item, Some(&first));
                first = match &t {
                    Type::Error => Type::Error,
                    Type::Tensor { dtype: d, dims: s } if d == dtype => Type::Tensor {
                        dtype: *d,
                        dims: shapes::join(dims, s),
                    },
                    _ => {
                        self.mismatch(item.span, &first, &t);
                        Type::Error
                    }
                };
            } else if !first.is_error() {
                self.check(item, &first);
            }
        }
        if first.is_error() {
            Type::Error
        } else {
            Type::list(first)
        }
    }

    // ---- operators ----

    fn infer_unary(&mut self, op: UnOp, operand: &'m Expr, expected: Option<&Type>) -> Type {
        let hint = expected.filter(|t| t.is_numeric());
        if op == UnOp::Not {
            let t = self.infer(operand, Some(&BOOL));
            if t == PY {
                return BOOL;
            }
            if t != BOOL && !t.is_error() {
                return self.error(
                    "E0408",
                    "`not` needs a bool",
                    operand.span,
                    format!("found {t}"),
                    "",
                );
            }
            return if t == BOOL { BOOL } else { Type::Error };
        }
        let t = match (&operand.kind, op) {
            (ExprKind::Int { value, suffix }, UnOp::Neg) => {
                let t = self.infer_int(operand, *value, suffix, hint, true); // so that -128i8 fits
                self.set_type(operand, t.clone());
                t
            }
            _ => self.infer(operand, hint),
        };
        if t.is_error() {
            return Type::Error;
        }
        if t == PY || op == UnOp::Neg && matches!(t, Type::Tensor { .. }) {
            return t;
        }
        if op == UnOp::Neg {
            if !t.is_numeric() || (t.is_int() && !t.is_signed_int()) {
                return self.error(
                    "E0407",
                    format!("cannot negate a value of type {t}"),
                    operand.span,
                    "unary `-` needs a signed integer or a float",
                    "",
                );
            }
            return t;
        }
        if !t.is_int() {
            // "~"
            return self.error(
                "E0407",
                format!("`~` needs an integer, found {t}"),
                operand.span,
                "",
                "",
            );
        }
        t
    }

    /// Type both operands. A plain literal adapts to the type of the other side.
    fn operand_types(
        &mut self,
        left: &'m Expr,
        right: &'m Expr,
        hint: Option<&Type>,
    ) -> (Type, Type) {
        if literal_like(left) && !literal_like(right) {
            let rt = self.infer(right, hint);
            let lt = self.infer(left, if rt.is_numeric() { Some(&rt) } else { hint });
            (lt, rt)
        } else {
            let lt = self.infer(left, hint);
            let rt = self.infer(right, if lt.is_numeric() { Some(&lt) } else { None });
            (lt, rt)
        }
    }

    fn infer_binary(
        &mut self,
        e: &'m Expr,
        op: BinOp,
        left: &'m Expr,
        right: &'m Expr,
        expected: Option<&Type>,
    ) -> Type {
        if matches!(op, BinOp::And | BinOp::Or) {
            for side in [left, right] {
                let t = self.infer(side, Some(&BOOL));
                if t != BOOL && t != PY && !t.is_error() {
                    self.error(
                        "E0408",
                        format!("`{}` needs bool operands", op.symbol()),
                        side.span,
                        format!("found {t}"),
                        "",
                    );
                }
            }
            return BOOL;
        }
        let numeric_expected = expected.filter(|t| t.is_numeric());
        let hint = if is_arithmetic(op) || is_bitwise(op) {
            numeric_expected
        } else {
            None
        };
        let (lt, rt) = self.operand_types(left, right, hint);
        if lt.is_error() || rt.is_error() {
            return Type::Error;
        }
        if lt == PY || rt == PY {
            return self.python_binary([(left, &lt), (right, &rt)]);
        }
        if matches!(lt, Type::Tensor { .. }) || matches!(rt, Type::Tensor { .. }) {
            return self.tensor_binary(e, op, &lt, &rt);
        }
        // `v * 2.0` and `2.0 * v`: the number goes into every lane.
        let fills = |v: &Type, x: &Type| matches!(v, Type::Vec(p, _) if x.prim() == Some(*p));
        if fills(&lt, &rt) {
            return self.operator_result(e.span, op, &lt);
        }
        if fills(&rt, &lt) {
            return self.operator_result(e.span, op, &rt);
        }
        if lt != rt {
            self.mismatch(right.span, &lt, &rt);
            return Type::Error;
        }
        self.operator_result(e.span, op, &lt)
    }

    /// `vec_load(xs, i)`, `vec_store(xs, i, v)` and `vec_fill(x)` (DQ-37). The vector type of a load
    /// or a fill comes from where the value goes.
    fn vec_builtin(
        &mut self,
        e: &'m Expr,
        args: &'m [Arg],
        name: &str,
        expected: Option<&Type>,
    ) -> Type {
        if name == "vec_store" {
            if let [xs, i, v] = args {
                let lt = self.infer(&xs.value, None);
                self.check(&i.value, &Type::Prim(Prim::I64));
                let vt = self.infer(&v.value, None);
                return match (&lt, &vt) {
                    (Type::Error, _) | (_, Type::Error) => Type::Error,
                    (Type::List(t), Type::Vec(p, _)) if t.prim() == Some(*p) => NONE,
                    _ => self.error(
                        "E0401",
                        format!("cannot store a {vt} into a {lt}"),
                        e.span,
                        "",
                        "store a vec[T, N] into a list[T]",
                    ),
                };
            }
        } else if matches!(name, "fma" | "select") {
            let given: Vec<Type> = args.iter().map(|a| self.infer(&a.value, None)).collect();
            if given.iter().any(Type::is_error) {
                return Type::Error;
            }
            let lanes = |t: &Type| match t {
                Type::Vec(p, n) => Some((*p, *n)),
                _ => None,
            };
            let picked = lanes(given.first().unwrap_or(&Type::Error));
            let fits = match (name, given.as_slice()) {
                // One rounded multiply-and-add per lane: a * b + c.
                ("fma", [x, y, z]) => picked.is_some_and(|(p, _)| p.is_float()) && y == x && z == x,
                // Lane by lane: `a` where the mask is not zero, `b` elsewhere.
                ("select", [m, a, b]) => lanes(m)
                    .zip(lanes(a))
                    .is_some_and(|((q, k), (p, n))| q == p.mask() && k == n && a == b),
                _ => false,
            };
            if fits {
                return given[if name == "fma" { 0 } else { 1 }].clone();
            }
            let found: Vec<String> = given.iter().map(ToString::to_string).collect();
            let help = if name == "fma" {
                "fma(a, b, c) is a * b + c on float vectors of one type, rounded once"
            } else {
                "select(mask, a, b) takes the mask a comparison of a and b gives"
            };
            return self.error(
                "E0402",
                format!("wrong arguments for `{name}`"),
                e.span,
                found.join(", "),
                help,
            );
        } else if let Some(Type::Vec(p, n)) = expected {
            let elem = Type::Prim(*p);
            match (name, args) {
                ("vec_load", [xs, i]) => {
                    self.check(&xs.value, &Type::list(elem));
                    self.check(&i.value, &Type::Prim(Prim::I64));
                    return Type::Vec(*p, *n);
                }
                ("vec_fill", [x]) => {
                    self.check(&x.value, &elem);
                    return Type::Vec(*p, *n);
                }
                _ => {}
            }
        } else if expected.is_some_and(Type::is_error) {
            self.infer_args(args);
            return Type::Error;
        } else {
            self.infer_args(args);
            return self.error(
                "E0406",
                format!("the vector type of `{name}` is unknown here"),
                e.span,
                "",
                format!("declare it: `v: vec[f32, 8] = {name}(...)`"),
            );
        }
        self.infer_args(args);
        self.error(
            "E0402",
            format!("wrong number of arguments for `{name}`"),
            e.span,
            "",
            "vec_load(list, index), vec_store(list, index, vector), vec_fill(number)",
        )
    }

    /// The result type of `t op t`, or E0407 if the operator is not defined for `t`.
    fn operator_result(&mut self, span: Span, op: BinOp, t: &Type) -> Type {
        if let Type::Vec(p, n) = t {
            // Lane by lane: arithmetic keeps the type, a comparison gives a mask (DQ-66). Whole
            // numbers have no `/`: one lane dividing by zero would stop the whole program.
            let arithmetic = match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul => true,
                BinOp::Div => p.is_float(),
                BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => p.is_int(),
                _ => false,
            };
            if arithmetic {
                return t.clone();
            }
            if op.is_comparison() {
                return Type::Vec(p.mask(), *n);
            }
            let help = if p.is_int() && op == BinOp::Div {
                "whole-number lanes have no `/`: convert them to f32 or f64 first"
            } else {
                "vectors have + - * /, comparisons, and & | ^ on whole numbers"
            };
            let title = format!("`{}` is not defined for {t}", op.symbol());
            return self.error("E0407", title, span, "", help);
        }
        let (ok, result) = if is_equality(op) {
            (t.is_numeric() || *t == BOOL || *t == STR, BOOL)
        } else if is_ordering(op) {
            (t.is_numeric() || *t == STR, BOOL)
        } else if op == BinOp::Add {
            (t.is_numeric() || *t == STR, t.clone())
        } else if matches!(
            op,
            BinOp::Sub | BinOp::Mul | BinOp::Pow | BinOp::FloorDiv | BinOp::Mod
        ) {
            (t.is_numeric(), t.clone())
        } else if op == BinOp::Div {
            (t.is_float(), t.clone())
        } else if is_bitwise(op) {
            (t.is_int(), t.clone())
        } else {
            // "@"
            return self.error(
                "E0407",
                "`@` is only defined for tensors",
                span,
                format!("found {t}"),
                "use loops, or Tensor types",
            );
        };
        if ok {
            return result;
        }
        let help = if op == BinOp::Div && t.is_int() {
            "use `//` for integer division, or convert with f64(x) first"
        } else {
            ""
        };
        self.error(
            "E0407",
            format!("`{}` is not defined for {t}", op.symbol()),
            span,
            format!("operands are {t}"),
            help,
        )
    }

    fn infer_ternary(
        &mut self,
        cond: &'m Expr,
        then: &'m Expr,
        otherwise: &'m Expr,
        expected: Option<&Type>,
    ) -> Type {
        self.check_condition(cond);
        let (tt, ot);
        if literal_like(then) && !literal_like(otherwise) {
            ot = self.infer(otherwise, expected);
            tt = self.infer(then, if ot.is_numeric() { Some(&ot) } else { expected });
        } else {
            tt = self.infer(then, expected);
            ot = self.infer(otherwise, if tt.is_error() { expected } else { Some(&tt) });
        }
        if tt.is_error() || ot.is_error() {
            return Type::Error;
        }
        if tt != ot {
            if ot == PY && self.accept(then, &tt, &ot)
                || tt == PY && self.accept(otherwise, &ot, &tt)
            {
                return PY;
            }
            if let (Type::Tensor { dtype: a, dims: x }, Type::Tensor { dtype: b, dims: y }) =
                (&tt, &ot)
                && a == b
            {
                return Type::Tensor {
                    dtype: *a,
                    dims: shapes::join(x, y),
                };
            }
            self.mismatch(otherwise.span, &tt, &ot);
            return Type::Error;
        }
        tt
    }

    // ---- index and attribute ----

    fn infer_index(&mut self, obj: &'m Expr, index: &'m Expr) -> Type {
        let ot = self.infer(obj, None);
        if let Type::Dict(key, val) = &ot {
            let (key, val) = ((**key).clone(), (**val).clone());
            let kt = self.infer(index, Some(&key));
            if kt.is_error() {
                return Type::Error;
            }
            if kt != key {
                self.mismatch(index.span, &key, &kt);
                return Type::Error;
            }
            return val;
        }
        if ot == PY {
            self.python_value(index);
            return PY;
        }
        let it = self.infer(index, None);
        if ot.is_error() || it.is_error() {
            return Type::Error;
        }
        if let Type::Tensor { dtype, dims } = &ot
            && it.is_int()
        {
            // x[i]: the i-th item of the first dimension
            return match dims.split_first() {
                None => self.error(
                    "E0418",
                    "a tensor without dimensions has no items",
                    obj.span,
                    format!("this is {ot}"),
                    "use .item() for its number",
                ),
                Some((Dim::Rest(_), _)) => Type::Tensor {
                    dtype: *dtype,
                    dims: shapes::unknown(),
                },
                Some((_, rest)) => Type::Tensor {
                    dtype: *dtype,
                    dims: rest.to_vec(),
                },
            };
        }
        if let Type::Vec(p, _) = ot
            && it.is_int()
        {
            return Type::Prim(p);
        }
        let Type::List(elem) = ot else {
            return self.error(
                "E0407",
                format!("cannot index a value of type {ot}"),
                obj.span,
                "only lists have items",
                "",
            );
        };
        if !it.is_int() {
            return self.error(
                "E0401",
                "an index must be an integer",
                index.span,
                format!("found {it}"),
                "",
            );
        }
        *elem
    }

    /// If `e` is the bare name of an enum (so `e.Variant` is a variant), that enum.
    fn enum_namespace(&self, e: &Expr) -> Option<EInfo> {
        if let ExprKind::Name(n) = &e.kind
            && self.lookup_var(n).is_none()
        {
            return self.enums.get(n).cloned();
        }
        None
    }

    fn infer_attribute(&mut self, e: &'m Expr) -> Type {
        let ExprKind::Attribute {
            obj,
            name,
            name_span,
        } = &e.kind
        else {
            return Type::Error;
        };
        if let Some(en) = self.enum_namespace(obj) {
            let Some(payload) = en.variants.get(name) else {
                return self.unknown_variant(&en, name, *name_span);
            };
            if !payload.is_empty() {
                let n = payload.len();
                return self.error(
                    "E0401",
                    format!("variant `{name}` needs {n} value(s)"),
                    e.span,
                    "",
                    format!("write `{}.{name}(...)`", en.name),
                );
            }
            self.attrs.insert(
                e.id,
                AttrKind::Variant {
                    enum_name: en.name.clone(),
                    variant: name.clone(),
                },
            );
            return Type::Enum(en.name.clone());
        }
        let ot = self.infer(obj, None);
        if ot.is_error() || ot == PY {
            return ot;
        }
        if let Type::Struct(sname) = &ot
            && let Some((_, fields)) = self.records.iter().find(|(n, _)| n == sname)
        {
            if let Some((_, t)) = fields.iter().find(|(n, _)| n == name) {
                self.attrs.insert(e.id, AttrKind::Field);
                return t.clone();
            }
            let names: Vec<&str> = fields.iter().map(|(n, _)| n.as_str()).collect();
            let label = format!("it has {}", names.join(", "));
            return self.error(
                "E0404",
                format!("a gradient record has no field `{name}`"),
                *name_span,
                label,
                "",
            );
        }
        if let Type::Struct(sname) = &ot {
            let Some(info) = self.structs.get(sname).cloned() else {
                return Type::Error;
            };
            if let Some(t) = info.fields.get(name) {
                self.attrs.insert(e.id, AttrKind::Field);
                return shapes::map_dims(t, &tensors::loosen);
            }
            if info.methods.contains(name) {
                return self.error(
                    "E0404",
                    format!("`{name}` is a method"),
                    *name_span,
                    "methods must be called",
                    format!("write `.{name}(...)`"),
                );
            }
            let mut candidates = info.fields.keys();
            candidates.extend(info.methods.keys());
            let guess = suggest(name, &candidates);
            return self.error(
                "E0404",
                format!("`{ot}` has no field `{name}`"),
                *name_span,
                "",
                did_you_mean(guess),
            );
        }
        self.error(
            "E0404",
            format!("a value of type {ot} has no field `{name}`"),
            *name_span,
            "",
            "",
        )
    }

    fn unknown_variant(&mut self, en: &EInfo, name: &str, span: Span) -> Type {
        let guess = suggest(name, &en.variants.keys());
        self.error(
            "E0404",
            format!("enum `{}` has no variant `{name}`", en.name),
            span,
            "",
            did_you_mean(guess),
        )
    }

    // ---- calls ----

    fn infer_call(&mut self, e: &'m Expr, expected: Option<&Type>) -> Type {
        let ExprKind::Call { func, args } = &e.kind else {
            return Type::Error;
        };
        if let Some(t) = self.python_function(e, func, args, expected) {
            return t;
        }
        if let ExprKind::Name(name) = &func.kind
            && self.lookup_var(name).is_none()
        {
            if let Some(sig) = self.funcs.get(name).cloned() {
                self.calls.insert(e.id, CallKind::Func(name.clone()));
                return self.call_signature(e, args, &sig.sig.params, &sig.sig.ret, name);
            }
            if let Some(info) = self.structs.get(name).cloned() {
                self.calls.insert(e.id, CallKind::Construct(name.clone()));
                return self.construct(e, args, &info);
            }
            if name == "grad" || name == "value_and_grad" {
                return self.grad(e, name, args);
            }
            if let Some(op) = tensors::model_op(name) {
                return self.model_call(e, op, args);
            }
            if let Some(op) = name.strip_prefix("orb.")
                && shapes::is_primitive(op)
            {
                return self.tensor_call(e, op, None, args);
            }
            if is_builtin_function(name) {
                self.calls.insert(e.id, CallKind::Builtin(name.clone()));
                return self.builtin(e, args, name, expected);
            }
            if matches!(
                name.as_str(),
                "vec_load" | "vec_store" | "vec_fill" | "fma" | "select"
            ) {
                self.calls.insert(e.id, CallKind::Builtin(name.clone()));
                return self.vec_builtin(e, args, name, expected);
            }
            if let Some((params, ret)) = crate::intrinsics::intrinsic(name) {
                self.calls.insert(e.id, CallKind::Intrinsic(name.clone()));
                return self.call_signature(e, args, &params, &ret, name);
            }
            if self.enums.contains(name) {
                return self.error(
                    "E0409",
                    format!("`{name}` is an enum, not a function"),
                    func.span,
                    "",
                    format!("build a value with `{name}.Variant(...)`"),
                );
            }
            // Reports E0301 with a suggestion for an unknown name. (A constant is a name, too:
            // calling it is E0409. The prototype let this through; fixed with this port.)
            let t = self.infer_name(func, None);
            if t.is_error() {
                return Type::Error;
            }
            if t == PY {
                return self.python_call(e, func, args);
            }
            self.infer_args(args);
            return self.error(
                "E0409",
                format!("a value of type {t} is not callable"),
                func.span,
                "",
                "",
            );
        }
        if let ExprKind::Attribute { .. } = &func.kind {
            return self.call_attribute(e, func, args);
        }
        let ft = self.infer(func, None);
        if ft.is_error() {
            self.infer_args(args);
            return Type::Error;
        }
        if ft == PY {
            return self.python_call(e, func, args);
        }
        if matches!(ft, Type::Grad { .. }) {
            return self.call_grad(e, args, &ft);
        }
        if let Type::Func { params, ret } = &ft {
            self.calls.insert(e.id, CallKind::Value);
            return self.call_signature(e, args, params, ret, "this function");
        }
        self.infer_args(args);
        self.error(
            "E0409",
            format!("a value of type {ft} is not callable"),
            func.span,
            "",
            "",
        )
    }

    /// Type the arguments of a call whose callee already had an error.
    fn infer_args(&mut self, args: &'m [Arg]) {
        for a in args {
            self.infer(&a.value, None);
        }
    }

    fn positional_only(&mut self, args: &[Arg], what: &str) -> bool {
        for a in args {
            if a.name.is_some() {
                self.error(
                    "E0402",
                    format!("{what} does not take keyword arguments"),
                    a.span,
                    "keyword arguments only work when building a struct",
                    "",
                );
                return false;
            }
        }
        true
    }

    /// `xs.pop()`, `xs.sort()` ... (std.list, P3-M5).
    fn list_method(
        &mut self,
        e: &'m Expr,
        args: &'m [Arg],
        lt: &Type,
        elem: &Type,
        name: &str,
        name_span: Span,
    ) -> Type {
        let eq = elem.is_numeric() || matches!(elem, Type::Prim(Prim::Bool | Prim::Str));
        let ord = elem.is_numeric() || *elem == STR;
        let need = match name {
            "remove" | "index" | "contains" if !eq => Some("items that can be compared with `==`"),
            "sort" if !ord => Some("items that have an order"),
            _ => None,
        };
        if let Some(need) = need {
            self.infer_args(args);
            return self.error(
                "E0407",
                format!("`{name}` needs {need}"),
                name_span,
                format!("the items are {elem}"),
                "",
            );
        }
        let (params, ret) = match name {
            "pop" => (vec![], elem.clone()),
            "insert" => (vec![I64, elem.clone()], NONE),
            "remove" | "contains" => (vec![elem.clone()], BOOL),
            "index" => (vec![elem.clone()], I64),
            "extend" => (vec![lt.clone()], NONE),
            "copy" => (vec![], lt.clone()),
            _ => (vec![], NONE), // sort, reverse, clear
        };
        self.calls
            .insert(e.id, CallKind::ListMethod(name.to_string()));
        self.call_signature(e, args, &params, &ret, name);
        ret
    }

    fn call_signature(
        &mut self,
        e: &'m Expr,
        args: &'m [Arg],
        params: &[Type],
        ret: &Type,
        what: &str,
    ) -> Type {
        if !self.positional_only(args, &format!("`{what}`")) {
            self.infer_args(args);
            return ret.clone();
        }
        if args.len() != params.len() {
            self.infer_args(args);
            self.error(
                "E0402",
                format!(
                    "`{what}` takes {} argument{}",
                    params.len(),
                    plural(params.len())
                ),
                e.span,
                format!("{} given", args.len()),
                "",
            );
            return ret.clone(); // keep the declared type, so one mistake does not cause more errors
        }
        if params.iter().any(tensors::mentions_tensor) {
            return self.call_tensors(args, params, ret);
        }
        for (arg, ptype) in args.iter().zip(params) {
            self.check(&arg.value, ptype);
        }
        shapes::map_dims(ret, &tensors::loosen)
    }

    fn construct(&mut self, e: &'m Expr, args: &'m [Arg], info: &SInfo<'m>) -> Type {
        let errors_before = self.errors.len();
        let mut given: Vec<(String, &'m Arg)> = Vec::new();
        let names = info.fields.keys();
        let mut seen_keyword = false;
        for (i, arg) in args.iter().enumerate() {
            let Some(arg_name) = &arg.name else {
                if seen_keyword {
                    self.error(
                        "E0402",
                        "positional argument after a keyword argument",
                        arg.span,
                        "",
                        "",
                    );
                } else if i >= names.len() {
                    self.error(
                        "E0402",
                        format!(
                            "`{}` has {} field{}",
                            info.name,
                            names.len(),
                            plural(names.len())
                        ),
                        arg.span,
                        "this is one value too many",
                        "",
                    );
                    self.infer(&arg.value, None);
                } else {
                    set_given(&mut given, &names[i], arg);
                }
                continue;
            };
            seen_keyword = true;
            if !info.fields.contains(arg_name) {
                let guess = suggest(arg_name, &names);
                self.error(
                    "E0404",
                    format!("`{}` has no field `{arg_name}`", info.name),
                    arg.span,
                    "",
                    did_you_mean(guess),
                );
                self.infer(&arg.value, None);
            } else if given.iter().any(|(n, _)| n == arg_name) {
                self.error(
                    "E0402",
                    format!("field `{arg_name}` is given twice"),
                    arg.span,
                    "",
                    "",
                );
            } else {
                set_given(&mut given, arg_name, arg);
            }
        }
        for (name, arg) in &given {
            if let Some(t) = info.fields.get(name) {
                self.check(&arg.value, &shapes::map_dims(t, &tensors::loosen));
            }
        }
        let missing: Vec<&String> = names
            .iter()
            .filter(|n| !given.iter().any(|(g, _)| g == *n) && !info.defaults.contains(*n))
            .collect();
        if !missing.is_empty() && self.errors.len() == errors_before {
            // not on top of other errors
            let list: Vec<&str> = missing.iter().map(|s| s.as_str()).collect();
            self.error(
                "E0414",
                format!("missing field{} in `{}`", plural(missing.len()), info.name),
                e.span,
                format!("missing: {}", list.join(", ")),
                "",
            );
        }
        Type::Struct(info.name.clone())
    }

    fn call_attribute(&mut self, e: &'m Expr, func: &'m Expr, args: &'m [Arg]) -> Type {
        let ExprKind::Attribute {
            obj,
            name,
            name_span,
        } = &func.kind
        else {
            return Type::Error;
        };
        if let Some(en) = self.enum_namespace(obj) {
            // Shape.Circle(1.0)
            let Some(payload) = en.variants.get(name).cloned() else {
                self.infer_args(args);
                return self.unknown_variant(&en, name, *name_span);
            };
            if payload.is_empty() {
                self.infer_args(args);
                return self.error(
                    "E0402",
                    format!("variant `{name}` takes no values"),
                    e.span,
                    "remove the ( )",
                    "",
                );
            }
            self.calls.insert(
                e.id,
                CallKind::Variant {
                    enum_name: en.name.clone(),
                    variant: name.clone(),
                },
            );
            self.call_signature(e, args, &payload, &NONE, &format!("{}.{name}", en.name));
            return Type::Enum(en.name.clone());
        }
        let ot = self.infer(obj, None);
        if ot.is_error() {
            self.infer_args(args);
            return Type::Error;
        }
        if ot == PY {
            return self.python_call(e, func, args);
        }
        if let Type::Struct(sname) = &ot {
            let Some(info) = self.structs.get(sname).cloned() else {
                return Type::Error;
            };
            let Some(method) = info.methods.get(name) else {
                self.infer_args(args);
                let mut candidates = info.methods.keys();
                candidates.extend(info.fields.keys());
                let guess = suggest(name, &candidates);
                return self.error(
                    "E0404",
                    format!("`{ot}` has no method `{name}`"),
                    *name_span,
                    "",
                    did_you_mean(guess),
                );
            };
            self.calls.insert(
                e.id,
                CallKind::Method {
                    struct_name: sname.clone(),
                    method: name.clone(),
                },
            );
            return self.call_signature(
                e,
                args,
                &method.sig.params,
                &method.sig.ret,
                &format!("{ot}.{name}"),
            );
        }
        if matches!(ot, Type::Tensor { .. }) {
            if let Some(t) = self.tensor_to_python(e, name, &ot, args) {
                return t;
            }
            if shapes::is_method(name) {
                return self.tensor_call(e, name, Some((obj, ot)), args);
            }
            self.infer_args(args);
            let known: Vec<String> = shapes::NAMES.iter().map(ToString::to_string).collect();
            return self.error(
                "E0404",
                format!("a tensor has no method `{name}`"),
                *name_span,
                "",
                did_you_mean(suggest(name, &known)),
            );
        }
        if let Type::List(elem) = &ot
            && name == "append"
        {
            self.calls.insert(e.id, CallKind::Append);
            self.call_signature(e, args, std::slice::from_ref(elem), &NONE, "append");
            return NONE;
        }
        if let Some((params, ret)) = map_method(&ot, name) {
            self.calls.insert(e.id, CallKind::MapMethod(name.clone()));
            self.call_signature(e, args, &params, &ret, name);
            return ret;
        }
        if let Type::List(elem) = &ot
            && LIST_METHODS.contains(&name.as_str())
        {
            let (lt, elem) = (ot.clone(), (**elem).clone());
            return self.list_method(e, args, &lt, &elem, name, *name_span);
        }
        self.infer_args(args);
        self.error(
            "E0404",
            format!("a value of type {ot} has no method `{name}`"),
            *name_span,
            "",
            "",
        )
    }

    // ---- built-in functions ----

    fn builtin(
        &mut self,
        e: &'m Expr,
        args: &'m [Arg],
        name: &str,
        expected: Option<&Type>,
    ) -> Type {
        if !self.positional_only(args, &format!("`{name}`")) {
            self.infer_args(args);
            return Type::Error;
        }
        let exprs: Vec<&'m Expr> = args.iter().map(|a| &a.value).collect();

        match name {
            "print" => {
                for a in &exprs {
                    let t = self.infer(a, None);
                    if matches!(t, Type::Func { .. }) {
                        self.error("E0401", "cannot print a function", a.span, "", "");
                    }
                }
                return NONE;
            }
            "dict" | "set" => {
                if !exprs.is_empty() {
                    self.infer_args(args);
                    self.error(
                        "E0402",
                        format!("`{name}` takes 0 arguments"),
                        e.span,
                        format!("{} given", exprs.len()),
                        "",
                    );
                    return Type::Error;
                }
                match (name, expected) {
                    ("dict", Some(t @ Type::Dict(..))) | ("set", Some(t @ Type::Set(_))) => {
                        return t.clone();
                    }
                    (_, Some(Type::Error)) => return Type::Error,
                    _ => {}
                }
                let example = if name == "dict" {
                    "m: dict[str, i64] = dict()"
                } else {
                    "s: set[i64] = set()"
                };
                return self.error(
                    "E0406",
                    format!("cannot infer the type of `{name}()`"),
                    e.span,
                    "it could hold anything",
                    format!("give the variable a type, for example `{example}`"),
                );
            }
            "range" => {
                self.infer_args(args);
                return self.error(
                    "E0409",
                    "`range` can only be used in a `for` loop",
                    e.span,
                    "write `for i in range(n):`",
                    "",
                );
            }
            _ => {}
        }
        let wanted = match name {
            "min" | "max" => 2,
            _ => 1,
        };
        if exprs.len() != wanted {
            self.infer_args(args);
            self.error(
                "E0402",
                format!("`{name}` takes {wanted} argument{}", plural(wanted)),
                e.span,
                format!("{} given", exprs.len()),
                "",
            );
            return Type::Error;
        }
        match name {
            "Some" | "Ok" | "Err" => return self.builtin_wrapper(e, name, exprs[0], expected),
            "min" | "max" => return self.builtin_min_max(e, name, &exprs, expected),
            _ => {}
        }
        let arg = exprs[0];
        match name {
            "str" => {
                self.infer(arg, None);
                STR
            }
            "len" => {
                let t = self.infer(arg, None);
                if t.is_error() {
                    return Type::Error;
                }
                if !matches!(t, Type::List(_) | Type::Dict(..) | Type::Set(_))
                    && t != STR
                    && t != PY
                {
                    return self.error(
                        "E0401",
                        format!("`len` needs a list, dict, set or str, found {t}"),
                        arg.span,
                        "",
                        "",
                    );
                }
                I64
            }
            "abs" => {
                let t = self.infer(arg, expected.filter(|t| t.is_numeric()));
                if t.is_error() {
                    return Type::Error;
                }
                if !t.is_numeric() {
                    return self.error(
                        "E0401",
                        format!("`abs` needs a number, found {t}"),
                        arg.span,
                        "",
                        "",
                    );
                }
                t
            }
            "sqrt" => {
                let mut hint = expected.filter(|t| t.is_float()).cloned();
                if hint.is_none() && literal_like(arg) {
                    hint = Some(F64);
                }
                let t = self.infer(arg, hint.as_ref());
                if t.is_error() {
                    return Type::Error;
                }
                if !t.is_float() {
                    let help = if t.is_int() {
                        "convert with f64(x)"
                    } else {
                        ""
                    };
                    return self.error(
                        "E0401",
                        format!("`sqrt` needs a float, found {t}"),
                        arg.span,
                        "",
                        help,
                    );
                }
                t
            }
            _ => {
                // the numeric conversions i8(x) ... f64(x), int(x), float(x)
                let target = primitive_by_name(name).map_or(Type::Error, Type::Prim);
                let t = self.infer(arg, None);
                if t.is_error() {
                    return target;
                }
                if !t.is_numeric() && t != PY {
                    self.error(
                        "E0401",
                        format!("cannot convert a {t} to {name}"),
                        arg.span,
                        "",
                        "",
                    );
                }
                target
            }
        }
    }

    fn builtin_min_max(
        &mut self,
        e: &Expr,
        name: &str,
        args: &[&'m Expr],
        expected: Option<&Type>,
    ) -> Type {
        let hint = expected.filter(|t| t.is_numeric());
        let (lt, rt) = self.operand_types(args[0], args[1], hint);
        if lt.is_error() || rt.is_error() {
            return Type::Error;
        }
        if lt != rt {
            self.mismatch(args[1].span, &lt, &rt);
            return Type::Error;
        }
        if !lt.is_numeric() {
            return self.error(
                "E0401",
                format!("`{name}` needs numbers, found {lt}"),
                e.span,
                "",
                "",
            );
        }
        lt
    }

    fn builtin_wrapper(
        &mut self,
        e: &Expr,
        name: &str,
        arg: &'m Expr,
        expected: Option<&Type>,
    ) -> Type {
        if name == "Some" {
            if let Some(t @ Type::Option(elem)) = expected {
                self.check(arg, elem);
                return t.clone();
            }
            let t = self.infer(arg, None);
            return if t.is_error() {
                Type::Error
            } else {
                Type::option(t)
            };
        }
        // Ok and Err only know one half of a Result: the expected type has to supply the other.
        if let Some(Type::Error) = expected {
            self.infer(arg, None);
            return Type::Error;
        }
        if let Some(t @ Type::Result(ok, err)) = expected {
            self.check(arg, if name == "Ok" { ok } else { err });
            return t.clone();
        }
        self.infer(arg, None);
        self.error(
            "E0406",
            format!("cannot infer the full type of this `{name}(...)`"),
            e.span,
            "a Result needs both an ok type and an error type",
            "give the variable or return type a type, for example `Result[i64, str]`",
        )
    }
}

fn set_given<'a>(given: &mut Vec<(String, &'a Arg)>, name: &str, arg: &'a Arg) {
    if let Some(slot) = given.iter_mut().find(|(n, _)| n == name) {
        slot.1 = arg;
    } else {
        given.push((name.to_string(), arg));
    }
}

fn infer_float(suffix: &str, expected: Option<&Type>) -> Type {
    if !suffix.is_empty() {
        return primitive_by_name(suffix).map_or(F64, Type::Prim);
    }
    match expected {
        Some(t) if t.is_float() => t.clone(),
        _ => F64, // a float literal never becomes an integer type
    }
}

/// Does this block end by leaving (so the code after the surrounding `if` is not reached from it)?
fn leaves(stmts: &[Stmt]) -> bool {
    matches!(
        stmts.last().map(|s| &s.kind),
        Some(StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue)
    )
}

fn conversion_help(expected: &Type, found: &Type) -> String {
    if *found == PY {
        return python::conversion_from_python(expected);
    }
    if expected.is_numeric() && found.is_numeric() {
        return format!("convert explicitly, for example `{expected}(x)`");
    }
    if *expected == STR && (found.is_numeric() || *found == BOOL) {
        return "turn the value into text with `str(x)`".to_string();
    }
    String::new()
}

// ---- "does every path return?" ----

fn returns(stmts: &[Stmt]) -> bool {
    stmts.iter().any(stmt_returns)
}

fn stmt_returns(s: &Stmt) -> bool {
    match &s.kind {
        StmtKind::Return(_) => true,
        StmtKind::If { body, orelse, .. } => !orelse.is_empty() && returns(body) && returns(orelse),
        // Judged on the arms only. A missing case is reported as E0405 on its own, so it is not
        // reported a second time as a missing return.
        StmtKind::Match { cases, .. } => {
            !cases.is_empty() && cases.iter().all(|c| returns(&c.body))
        }
        StmtKind::Comptime(body) | StmtKind::With { body, .. } => returns(body),
        StmtKind::Try { body, handler, .. } => returns(body) && returns(handler),
        _ => false,
    }
}

//! What hover says about names that are part of the language: how to write them, and what they do.

use scepter_sema::shapes;

/// (name, how it is written, what it does)
const FUNCTIONS: &[(&str, &str, &str)] = &[
    (
        "print",
        "print(...)",
        "Write the values to standard output, with spaces between them.",
    ),
    (
        "str",
        "str(x) -> str",
        "The value as text, as `print` shows it.",
    ),
    (
        "len",
        "len(x) -> i64",
        "How many items a list, dict, set or tensor has, or characters a str.",
    ),
    ("abs", "abs(x)", "The value without its sign."),
    ("min", "min(a, b)", "The smaller of two values."),
    ("max", "max(a, b)", "The larger of two values."),
    ("sqrt", "sqrt(x: f64) -> f64", "The square root."),
    (
        "range",
        "range(stop), range(start, stop), range(start, stop, step)",
        "The numbers a `for` loop counts through; `stop` is not one of them.",
    ),
    (
        "grad",
        "grad(f)",
        "A function that computes the gradient of `f` for its first float or tensor parameter.",
    ),
    (
        "value_and_grad",
        "value_and_grad(f)",
        "Like `grad`, with the result of `f` too: a record with `value` and `grad`.",
    ),
    (
        "Some",
        "Some(x) -> Option[T]",
        "An `Option` that holds a value.",
    ),
    (
        "Nothing",
        "Nothing: Option[T]",
        "An `Option` without a value.",
    ),
    ("Ok", "Ok(x) -> Result[T, E]", "A `Result` that worked."),
    ("Err", "Err(e) -> Result[T, E]", "A `Result` that failed."),
    (
        "dict",
        "dict[K, V]",
        "A map from keys to values, in insertion order. `dict()` makes an empty one.",
    ),
    (
        "set",
        "set[T]",
        "Distinct items, in insertion order. `set()` makes an empty one.",
    ),
    ("list", "list[T]", "A growable array."),
    ("Option", "Option[T]", "`Some(value)` or `Nothing`."),
    ("Result", "Result[T, E]", "`Ok(value)` or `Err(error)`."),
    (
        "Tensor",
        "Tensor[dtype, dims...]",
        "A tensor. A dimension is a number, a name, `?` (known at run time) or `*S` (any number of them).",
    ),
    (
        "vec",
        "vec[T, N]",
        "A SIMD vector of N numbers of type f32, f64, i32 or i64.",
    ),
    (
        "vec_load",
        "vec_load(xs, i) -> vec[T, N]",
        "N items of a list, from position `i`.",
    ),
    (
        "vec_store",
        "vec_store(xs, i, v)",
        "Write the lanes of `v` into a list, from position `i`.",
    ),
    (
        "vec_fill",
        "vec_fill(x) -> vec[T, N]",
        "The same number in every lane.",
    ),
    (
        "fma",
        "fma(a, b, c)",
        "`a * b + c` in every lane, rounded once.",
    ),
    (
        "select",
        "select(mask, a, b)",
        "Lane by lane: `a` where the mask is set, else `b`.",
    ),
    (
        "orb.parameters",
        "orb.parameters(model) -> list[Tensor[f32, *S]]",
        "Every f32 tensor inside the model, in the order of its fields.",
    ),
    (
        "orb.parameter_names",
        "orb.parameter_names(model) -> list[str]",
        "The names of the parameters, as in PyTorch.",
    ),
    (
        "orb.set_parameters",
        "orb.set_parameters(model, tensors)",
        "Replace the parameters. The shapes must stay the same.",
    ),
    (
        "orb.update",
        "orb.update(model, grads, optimizer)",
        "One step of an optimizer.",
    ),
    (
        "orb.save",
        "orb.save(model, path)",
        "Write the parameters to a safetensors file.",
    ),
    (
        "orb.load",
        "orb.load(model, path)",
        "Read the parameters from a safetensors file.",
    ),
    (
        "orb.step",
        "with orb.step():",
        "One training step: memory that the block used is kept for the next one.",
    ),
    ("bool", "bool", "`True` or `False`."),
    (
        "None",
        "None",
        "The type of a function that returns nothing.",
    ),
];

const METHODS: &[(&str, &str, &str)] = &[
    ("list.append", "xs.append(v)", "Add `v` at the end."),
    (
        "list.pop",
        "xs.pop() -> T",
        "Remove the last item and return it. The list must not be empty (E0502).",
    ),
    (
        "list.insert",
        "xs.insert(i, v)",
        "Put `v` before position `i`.",
    ),
    (
        "list.remove",
        "xs.remove(v) -> bool",
        "Remove the first item equal to `v`; False if there is none.",
    ),
    (
        "list.index",
        "xs.index(v) -> i64",
        "The position of the first item equal to `v`, or -1.",
    ),
    (
        "list.contains",
        "xs.contains(v) -> bool",
        "Is there an item equal to `v`?",
    ),
    (
        "list.sort",
        "xs.sort()",
        "Sort in place, smallest first. Equal items keep their order.",
    ),
    ("list.reverse", "xs.reverse()", "Reverse in place."),
    ("list.clear", "xs.clear()", "Remove everything."),
    ("list.extend", "xs.extend(ys)", "Append every item of `ys`."),
    (
        "list.copy",
        "xs.copy() -> list[T]",
        "A new list with the same items.",
    ),
    (
        "dict.get",
        "m.get(key) -> Option[V]",
        "The value of a key, or `Nothing`.",
    ),
    (
        "dict.get_or",
        "m.get_or(key, default) -> V",
        "The value of a key, or `default`.",
    ),
    (
        "dict.contains",
        "m.contains(key) -> bool",
        "Is the key there?",
    ),
    (
        "dict.remove",
        "m.remove(key) -> bool",
        "Remove a key; False if it was not there.",
    ),
    (
        "dict.keys",
        "m.keys() -> list[K]",
        "The keys, in insertion order.",
    ),
    (
        "dict.values",
        "m.values() -> list[V]",
        "The values, in insertion order.",
    ),
    ("dict.clear", "m.clear()", "Remove everything."),
    (
        "dict.copy",
        "m.copy() -> dict[K, V]",
        "A new dict with the same items.",
    ),
    ("set.add", "s.add(v)", "Put `v` in the set."),
    (
        "set.contains",
        "s.contains(v) -> bool",
        "Is `v` in the set?",
    ),
    (
        "set.remove",
        "s.remove(v) -> bool",
        "Remove `v`; False if it was not there.",
    ),
    (
        "set.items",
        "s.items() -> list[T]",
        "The items, in insertion order.",
    ),
    ("set.clear", "s.clear()", "Remove everything."),
    (
        "set.copy",
        "s.copy() -> set[T]",
        "A new set with the same items.",
    ),
    ("vec.sum", "v.sum() -> T", "The sum of the lanes."),
    ("vec.max", "v.max() -> T", "The largest lane."),
    ("vec.min", "v.min() -> T", "The smallest lane."),
];

const TENSOR: &str = "A tensor operation (docs/tensors.md).";

/// The names that can be used everywhere, with `true` for a type.
pub fn names() -> impl Iterator<Item = (&'static str, bool)> {
    const TYPES: [&str; 8] = [
        "dict", "set", "list", "Option", "Result", "Tensor", "vec", "bool",
    ];
    let functions = FUNCTIONS.iter().map(|r| r.0);
    let functions = functions.filter(|n| !n.contains('.') && *n != "None" && *n != "Nothing");
    let types = scepter_sema::types::primitive_names().into_iter();
    let types = types.filter(|n| !matches!(*n, "None" | "bool"));
    functions
        .map(|n| (n, TYPES.contains(&n)))
        .chain(types.map(|n| (n, true)))
}

/// The methods of a built-in type.
pub fn methods(family: &str) -> Vec<&'static str> {
    if family == "Tensor" {
        let more = ["tolist", "detach", "to", "device_of", "rand_like"];
        let all = shapes::NAMES.into_iter().chain(more);
        return all.filter(|n| shapes::is_method(n)).collect();
    }
    let rows = METHODS.iter().filter_map(|r| r.0.split_once('.'));
    rows.filter(|(f, _)| *f == family).map(|(_, n)| n).collect()
}

/// What `orb.` offers besides the functions that are written in Scepter.
pub fn orb_names() -> Vec<&'static str> {
    let models = FUNCTIONS.iter().filter_map(|r| r.0.strip_prefix("orb."));
    let more = ["device", "memory", "save_tensors", "load_tensors"];
    shapes::NAMES
        .into_iter()
        .chain(more)
        .chain(models)
        .collect()
}

/// How a built-in name is written, and what it does.
pub fn describe(name: &str) -> Option<(String, String)> {
    let row = FUNCTIONS.iter().find(|r| r.0 == name);
    if let Some((_, text, doc)) = row {
        return Some(((*text).to_string(), (*doc).to_string()));
    }
    if let Some(op) = name
        .strip_prefix("orb.")
        .filter(|n| shapes::is_primitive(n))
    {
        return Some((usage(op, "orb"), TENSOR.to_string()));
    }
    if let Some((params, ret)) = scepter_sema::intrinsics::intrinsic(name) {
        let params: Vec<String> = params.iter().map(ToString::to_string).collect();
        let text = format!("{name}({}) -> {ret}", params.join(", "));
        return Some((text, "Internal to the standard library.".to_string()));
    }
    let prim = scepter_sema::types::primitive_by_name(name)?;
    let what = match (prim.is_float(), prim.int_range()) {
        (true, _) => format!("A {}-bit floating-point number.", prim.bits()),
        (_, Some((low, high))) => format!("A whole number from {low} to {high}."),
        _ => String::new(),
    };
    Some((prim.name().to_string(), what))
}

/// The same for a method of a built-in type (`list`, `Tensor` ...).
pub fn describe_method(family: &str, name: &str) -> Option<(String, String)> {
    if family == "Tensor" {
        let known = shapes::is_method(name);
        return known.then(|| (usage(name, "x"), TENSOR.to_string()));
    }
    let full = format!("{family}.{name}");
    let row = METHODS.iter().find(|r| r.0 == full);
    row.map(|(_, text, doc)| ((*text).to_string(), (*doc).to_string()))
}

fn usage(op: &str, on: &str) -> String {
    match shapes::usage(op) {
        // One text for many operations: put the name in.
        "x.name() without arguments" => format!("{on}.{op}()"),
        text if op == "mean" || op == "max" || op == "min" => text.replace("sum", op),
        text => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_is_described() {
        let names = "print str len abs min max sqrt range grad Some Ok Err dict set i8 i64 u64 f32 int float";
        for name in names.split(' ') {
            assert!(scepter_sema::is_builtin_function(name), "{name}");
            assert!(describe(name).is_some(), "{name}");
        }
        for op in shapes::NAMES {
            assert!(describe(&format!("orb.{op}")).is_some(), "{op}");
        }
        assert_eq!(describe("nope"), None);
    }

    #[test]
    fn tensor_operations_show_their_own_name() {
        let text = |r: Option<(String, String)>| r.unwrap().0;
        assert_eq!(text(describe_method("Tensor", "exp")), "x.exp()");
        assert!(text(describe_method("Tensor", "mean")).starts_with("x.mean()"));
        assert_eq!(text(describe("orb.exp")), "orb.exp()");
        assert_eq!(text(describe_method("list", "pop")), "xs.pop() -> T");
        assert_eq!(describe_method("list", "nope"), None);
    }
}

//! Tensor shapes at compile time (P4-M2): programs that must be accepted, and programs that must be
//! rejected with a certain code and a message that names the sizes.

use scepter_sema::check;
use scepter_syntax::modules::{SourceMap, load_program};
use scepter_syntax::source::Source;

/// Check `body` as the body of a function with tensors of many shapes; the diagnostics, one per line:
/// `code|title|label|help`.
fn errors(body: &str) -> Vec<String> {
    let indented: String = body.lines().map(|l| format!("    {l}\n")).collect();
    let text = format!(
        "import orb\n\ndef use(x: Tensor[f32, B, 784], w: Tensor[f32, 784, 10], b: Tensor[f32, 10],\n        \
         m: Tensor[f32, 3, 4], v: Tensor[f32, 4], d: Tensor[f64, 3, 4], i: Tensor[i64, B],\n        \
         q: Tensor[f32, ?, 4], a: Tensor[f32, *S, N], h: Tensor[f32, B, H, T, K], n: i64):\n\
         {indented}\n\
         def linear(x: Tensor[f32, B, I], w: Tensor[f32, I, O], b: Tensor[f32, O]) -> Tensor[f32, B, O]:\n    \
         return x @ w + b\n\n\
         def same(x: Tensor[f32, *S], y: Tensor[f32, *S]) -> Tensor[f32, *S]:\n    return x * y\n\n\
         def fixed(x: Tensor[f32, 2, 2]) -> Tensor[f32, 2]:\n    return x.sum(0)\n\n\
         def loss(w: Tensor[f32, N], x: Tensor[f32, B, N], k: i64) -> Tensor[f32]:\n    \
         return (x @ w).sum()\n\n\
         model Net:\n    w: Tensor[f32, 4, 2]\n    s: str\n\n    \
         def forward(self, x: Tensor[f32, B, 4]) -> Tensor[f32, B, 2]:\n        return x @ self.w\n\n\
         def net_loss(net: Net, x: Tensor[f32, B, 4]) -> f32:\n    return net.forward(x).sum().item()\n\n\
         def noisy(x: Tensor[f32, N]) -> Tensor[f32]:\n    print(x)\n    return x.sum()\n\n\
         def main():\n    pass\n"
    );
    let source = Source::new("shapes.scep", &text);
    let mut files = SourceMap::new(source);
    let empty = |_: &[String]| Ok(("orb.scep".to_string(), String::new()));
    let module =
        load_program(&mut files, &empty).unwrap_or_else(|e| panic!("{:?}\n{text}", e.diagnostics));
    match check(&module) {
        Ok(_) => vec![],
        Err(e) => e
            .diagnostics
            .iter()
            .map(|d| format!("{}|{}|{}|{}", d.code, d.title, d.label, d.help))
            .collect(),
    }
}

/// Programs that are right. A declared type at the end of a line states the shape that must come out.
const GOOD: &[&str] = &[
    "y: Tensor[f32, B, 10] = x @ w + b",
    "y: Tensor[f32, 3, 4] = m * v",
    "y: Tensor[f32, 3, 4] = m * 2.0 + 1",
    "y: Tensor[f32, 3, 4] = -m / v - 0.5",
    "y: Tensor[f32, 3, 4] = (m > 0.0) * m ** 2.0",
    "y: Tensor[f32, 3] = m @ v",
    "y: Tensor[f32, 3, 3] = m @ m.transpose(0, 1)",
    "y: Tensor[f32, B, H, T, T] = h @ h.transpose(-2, -1)",
    "y: Tensor[f32, 4] = m.sum(0)",
    "y: Tensor[f32, 3, 1] = m.max(-1, keepdim=True)",
    "y: Tensor[f32] = m.mean()",
    "y: f32 = m.sum().item()",
    "y: Tensor[i64, 3] = m.argmax(1)",
    "y: Tensor[f32, 12] = m.reshape(-1)",
    "y: Tensor[f32, 2, 6] = m.reshape(2, 6)",
    "y: Tensor[f32, B, 28, 28] = x.reshape(B, 28, 28)",
    "y: Tensor[f32, B, 784] = x.reshape(B, 28, 28).reshape(B, -1)",
    "y: Tensor[f32, 4, 3] = m.permute(1, 0)",
    "y: Tensor[f32, 1, 3, 4] = m.unsqueeze(0)",
    "y: Tensor[f32, 3, 4, 1] = m.unsqueeze(-1)",
    "y: Tensor[f32, 3, 4] = m.unsqueeze(1).squeeze(1)",
    "y: Tensor[f32, 3, 4] = v.expand(3, 4)",
    "y: Tensor[f32, 3, 2] = m.slice(1, 1, 3)",
    "y: Tensor[f32, 4] = m[2]",
    "y: Tensor[f32, 3] = m.select(1, 0)",
    "y: Tensor[f32, B, 784] = w.transpose(0, 1).take(i)",
    "y: Tensor[f64, 3, 4] = m.to_f64() + d",
    "y: Tensor[f32, 2, B] = orb.zeros(2, B)",
    "y: Tensor[f32, 3] = orb.tensor([1.0, 2.0, 3.0])",
    "y: Tensor[f32, 3, 4] = orb.where(m > 0.0, m, 0.0)",
    "y: Tensor[f32, *S, N] = a.exp() * a + a.sum(-1, keepdim=True)",
    "y: Tensor[f32, *S] = a.sum(-1)",
    // sizes behind `?` are checked at run time
    "y: Tensor[f32, 3, 4] = q",
    "y: Tensor[f32, ?, ?] = m",
    "y: Tensor[f32, 3, 4] = q + m",
    // calls solve the dimension variables
    "y: Tensor[f32, B, 10] = linear(x, w, b)",
    "y: Tensor[f32, 3, 4] = same(m, m)",
    "y: Tensor[f32, 3, 4] = same(m, q)",
    // a variable may change its shape
    "y = x\ny = y @ w\nz: Tensor[f32, B, 10] = y",
    "y = m\nfor k in range(3):\n    y = y.unsqueeze(0)\nz: Tensor[f32, 3, 4] = y",
    "y = m\nif n > 0:\n    y = m.slice(0, 0, 2)\nz: Tensor[f32, ?, 4] = y",
    "y = m\nfor k in range(3):\n    y = y * 2.0\nz: Tensor[f32, 3, 4] = y",
    // gradients
    "g: Tensor[f32, 4] = grad(loss)(v, m, 1)",
    "r = value_and_grad(loss)(v, m, 1)\ny: Tensor[f32] = r.value\nz: Tensor[f32, 4] = r.grad",
    "f = grad(loss, wrt=[0, 1])\nr = f(v, m, 1)\nz: Tensor[f32, 3, 4] = r.g1",
    "net = Net(orb.zeros(4, 2), \"a\")\ng: Net = grad(net_loss)(net, m)",
    "with orb.step():\n    y = m * 2.0",
];

/// Programs that are wrong: the code of the only error, and a part of its text.
const BAD: &[(&str, &str, &str)] = &[
    ("y = m @ m", "E0417", "got K=4 vs 3"),
    ("y = x @ m", "E0417", "got K=784 vs 3"),
    ("y = x @ x", "E0417", "[B, 784] @ [B, 784]"),
    ("y = m + b", "E0417", "[3, 4] and [10]"),
    ("y = m + b", "E0417", "4 meets 10"),
    ("y = m * m.sum(1)", "E0417", "4 meets 3"),
    ("y = x + w", "E0417", "784 meets 10"),
    ("y = a + v", "E0417", "N meets 4"),
    (
        "y = m + d",
        "E0419",
        "Tensor[f32, 3, 4] and Tensor[f64, 3, 4]",
    ),
    (
        "y = m @ d.transpose(0, 1)",
        "E0419",
        "float tensors of the same type",
    ),
    ("y = i @ i", "E0419", "float tensors"),
    ("y = i / 2", "E0407", "to_f32"),
    ("y = i * 0.5", "E0407", "not defined"),
    ("y = m + \"a\"", "E0407", "str"),
    ("y = m and True", "E0408", "bool"),
    (
        "y: Tensor[f32, 3, 5] = m",
        "E0417",
        "dimension 1 must be 5, found 4",
    ),
    (
        "y: Tensor[f32, 3] = m",
        "E0418",
        "expected Tensor[f32, 3], found Tensor[f32, 3, 4]",
    ),
    ("y: Tensor[f64, 3, 4] = m", "E0419", "to_f64"),
    ("y: Tensor[f32, B, 784] = m", "E0417", "must be B"),
    ("y = m.sum(2)", "E0418", "dimension 2 of [3, 4]"),
    ("y = m.sum(-3)", "E0418", "2 dimensions"),
    ("y = m.sum(n)", "E0402", "must be written as a number"),
    ("y = a.sum(0)", "E0418", "not known here"),
    ("y = i.mean()", "E0419", "needs a float tensor"),
    ("y = i.exp()", "E0419", "to_f32"),
    (
        "y = m.reshape(5, 2)",
        "E0417",
        "[3, 4] has 12 items, [5, 2] has 10",
    ),
    ("y = m.reshape(5, -1)", "E0417", "keep the number of items"),
    ("y = m.permute(0)", "E0418", "every dimension once"),
    ("y = m.permute(0, 0)", "E0418", "every dimension once"),
    ("y = m.transpose(0, 5)", "E0418", "does not exist"),
    ("y = m.squeeze(0)", "E0417", "is 3"),
    (
        "y = m.expand(6, 4)",
        "E0417",
        "only dimensions of size 1 grow",
    ),
    ("y = m.slice(1, 2, 7)", "E0417", "slice out of range"),
    ("y = m.slice(1, 3, 2)", "E0417", "slice out of range"),
    (
        "y = m.select(0, 3)",
        "E0417",
        "position 3 of a dimension of size 3",
    ),
    ("y = m.item()", "E0417", "one item"),
    ("y = m.tolist()", "E0418", "one dimension"),
    ("y = m.take(m)", "E0419", "holds integers"),
    ("y = m.gather(1, i)", "E0418", "as many dimensions"),
    ("y = m.sum()[0]", "E0418", "no items"),
    ("y = m.softmax()", "E0404", "no method `softmax`"),
    ("y = m.sums(0)", "E0404", "did you mean `sum`"),
    ("y = m.exp(1)", "E0402", "too many arguments"),
    ("y = m.sum(0, keep=True)", "E0402", "no argument `keep`"),
    (
        "y = linear(x, w, v)",
        "E0417",
        "`O` is 10 in an earlier argument",
    ),
    (
        "y = linear(x, m, v)",
        "E0417",
        "`I` is 784 in an earlier argument",
    ),
    ("y = linear(v, w, b)", "E0418", "this parameter is [B, I]"),
    (
        "y = same(m, x)",
        "E0417",
        "`*S` is [3, 4] in an earlier argument",
    ),
    ("y = fixed(m)", "E0417", "got 3 where 2 is needed"),
    ("y = linear(x, d, b)", "E0419", "expected Tensor[f32, I, O]"),
    (
        "y: Tensor[f32, 4] = v\ny = m",
        "E0418",
        "wrong number of dimensions",
    ),
    ("y: Tensor[f32, *S, *R] = m", "E0303", "at most one"),
    ("y: Tensor[str, 3] = m", "E0303", "a tensor holds"),
    ("y: Tensor[f32, list[i64]] = m", "E0303", "a dimension is"),
    ("y: packed = 3", "E0303", "unknown type `packed`"),
    (
        "y = orb._map(\"f\") + 1.0",
        "E0419",
        "convert it with .to_f32()",
    ),
    ("y = m * orb._map(\"f\")", "E0419", "a packed tensor cannot"),
    (
        "y = orb._map(\"f\").exp()",
        "E0419",
        "a packed tensor cannot",
    ),
    (
        "y = orb._map(\"f\").to_i64()",
        "E0419",
        "a packed tensor cannot",
    ),
    (
        "y = orb.concat([orb._map(\"f\")], 0)",
        "E0419",
        "a packed tensor cannot",
    ),
    ("y = m.format()", "E0402", "`x` is Tensor[f32, 3, 4]"),
    (
        "y = m\nfor k in range(3):\n    y = y.unsqueeze(0) @ m",
        "E0417",
        "got K=4 vs 3",
    ),
    (
        "net = Net(m, \"a\")",
        "E0417",
        "dimension 0 must be 4, found 3",
    ),
    (
        "net = Net(orb.zeros(4, 2), \"a\")\ny = net.forward(m.transpose(0, 1))",
        "E0417",
        "got 3 where 4",
    ),
    ("y = grad(linear)", "E0421", "does not return one number"),
    ("y = grad(loss, wrt=2)", "E0421", "has no gradient"),
    ("y = grad(loss, wrt=7)", "E0402", "has 3 parameters"),
    ("y = grad(noisy)", "E0420", "input or output"),
    ("y = grad(m)", "E0401", "needs a function"),
    ("y = grad(loss)(b, m, 1)", "E0417", "`N` is 10"),
    (
        "r = value_and_grad(loss)(v, m, 1)\ny = r.gradient",
        "E0404",
        "it has value, grad, g0",
    ),
    ("with n:\n    pass", "E0407", "__enter__"),
];

#[test]
fn right_shapes_are_accepted() {
    for body in GOOD {
        let e = errors(body);
        assert!(e.is_empty(), "{body}\n{}", e.join("\n"));
    }
}

#[test]
fn wrong_shapes_are_errors() {
    let mut failed = Vec::new();
    for (body, code, text) in BAD {
        let e = errors(body);
        if e.len() != 1 || !e[0].starts_with(code) || !e[0].contains(text) {
            failed.push(format!(
                "{body}\n  wanted {code} ... {text}\n  got {}",
                e.join("\n      ")
            ));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {}:\n{}",
        failed.len(),
        BAD.len(),
        failed.join("\n")
    );
}

/// One full diagnostic, as the user sees its parts.
#[test]
fn a_matmul_error_explains_itself() {
    let e = errors("y = x @ m");
    assert_eq!(
        e,
        [
            "E0417|tensor shapes do not fit for `@`|[B, 784] @ [3, 4]|matmul needs A[..., M, K] @ \
          B[..., K, N]; got K=784 vs 3"
        ]
    );
}

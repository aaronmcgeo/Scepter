# Errors

What the codes mean, and what to do. In a terminal: `scepter explain E0401`. Examples of typical mistakes are in [mistakes.md](mistakes.md).

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | everything is fine |
| 2 | the command line is wrong, or a file cannot be read |
| 65 | the program has mistakes (E01 to E04) |
| 70 | the program has stopped with an error while it ran (E05), or it has crashed |
| 71 | debug builds: the program has not freed all of its memory, which is a mistake in Scepter |
| 74 | the output cannot be written: the disk is full, or nobody reads it any more |
| 101 | Scepter cannot build or start the program |
| 130 | the program was stopped with Ctrl+C. On Windows, a program that was started without `scepter run` ends with 0xC000013A |
| others | what the program gives to `exit(...)`; 128 and the number of the signal when Linux or macOS has ended it |

## Reading the text

### E0101: tab in indentation

A tab character appears in a line's indentation. Only spaces are allowed.

Use four spaces for each step. In VS Code: *Convert Indentation to Spaces*.

### E0102: unindent does not match any outer indentation level

A line dedents to a width that no open block uses.

Give the line the same indentation as one of the lines above it that start a statement.

### E0103: unterminated string

A string has no closing quote before the end of its line.

Close the text with `"` on the same line. For a line break inside of it, write `\n`.

### E0104: unknown escape

A backslash is followed by a character that is not a valid escape.

Write `\\` for a backslash, for example in paths: `"C:\\data"`. In `r"C:\data"` backslashes have no meaning.

### E0105: invalid number literal

Bad `_` separator, bad digit for the base, or an invalid or mismatched type suffix.

Numbers look like `42`, `1_000`, `0xff`, `2.5`, `1e-3`, `5u8`, `2.0f32`.

### E0106: unexpected character

A character that cannot start any token, such as `$`, `!` alone, `\` or a non-ASCII letter.

Often it is a quote or a blank that was copied from a website or a word processor. Type it again.

### E0107: unbalanced bracket

An unmatched or unclosed `(`, `[` or `{`.

Look for the bracket that has no partner. The mark shows the one that was opened, which can be far above.

### E0108: reserved word

A word reserved for a future version is used as a name.

As the name of a variable: choose another one. For something from another language, see [common mistakes](mistakes.md).

## Grammar

### E0201: unexpected token

The parser found a token the grammar does not allow here. The label says what was expected.

The label says what was found. The mistake is there or directly in front of it: a missing `:`, a bracket, a comma.

### E0202: expected an indented block

A `:` that opens a block is not followed by an indented line.

Indent the lines that belong to it by four spaces. If there is nothing to do, write `pass`.

### E0203: unexpected indent

A line is indented deeper than the code before it, outside a block.

Remove the additional blanks, or the line above needs a `:` at its end.

### E0204: invalid assignment target

The left side of `=` is not a name, an index or a field.

On the left of `=` stands a name, `xs[i]` or `p.x`. For comparing, write `==`.

### E0205: chained comparison

`a < b < c`. Comparisons cannot be chained; use `and`.

Write `a < b and b < c`.

### E0206: expected a type

A type was expected, for example after `:` or `->`.

After `:` and `->` stands a type: `i64`, `f64`, `bool`, `str`, `list[i64]`, the name of a struct ...

### E0207: invalid pattern

A `case` pattern is not one of the allowed forms.

A pattern is a number, a text, `True`, `Some(x)`, a case of an enum, or `_` for everything else.

### E0208: statement not allowed at the top level

A statement at the top level of a file that is imported, or a `return` there.

Only the program itself can have statements at the top level. In a module, put them into a function and call that.

### E0209: not supported yet

Syntax that is reserved but not part of v0, such as a user-defined generic.

It is not there yet. The label says what to use instead.

### E0210: nested too deeply

Expressions or blocks nested more than 100 levels deep (a guard against stack overflow).

Split the expression, or move a part into a function of its own.

## Names and modules

### E0301: undefined name

A name that is not a variable, function, type or built-in in this scope.

Is it spelled right, and is it defined before this line? Functions of the standard library need an import.

### E0302: name already defined

A duplicate function, type, field, variant or parameter, or an annotation on a visible variable.

Choose another name, or remove one of the two. A variable gets its type only the first time.

### E0303: unknown type

A type name that does not exist.

The types are `i8` to `i64`, `u8` to `u64`, `f32`, `f64`, `bool`, `str`, `list[T]`, `dict[K, V]`, `set[T]`, `Option[T]`, `Result[T, E]`, `Tensor[...]` and your own.

### E0304: no `main` function

There is nothing to run, or two things: `def main():` and statements at the top level.

A small program is just its statements, one below the other. A larger one can put them into `def main():`; then nothing else may stand outside of functions.

### E0305: `break` or `continue` outside a loop

`break` and `continue` belong to a `for` or `while`. To leave a function, use `return`.

### E0306: module not found

An `import` names a module that has no file.

`import shapes` needs a file `shapes.scep` next to the program. The standard library is `std.math`, `std.io` and so on.

### E0307: import cycle

Modules import each other in a circle.

Put what both of them need into a third module.

### E0308: name not found in module

`from m import x` or `m.x` where `m` has no `x`.

Look into the module how it is called. Names that start with `_` belong to the module alone.

### E0309: old file extension

The file is called `.sct`. `scepter migrate` renames it to `.scep`.

Run `scepter migrate` in the folder.

### E0310: `@export`

A line with `@` that is unknown or in the wrong place, or something for Python with a type that Python cannot get.

There are `@export`: numbers, `bool`, `str`, tensors, lists, dicts, `Option` and structs that have `@export` themselves can go through ([python-modules.md](python-modules.md)); and `@property_test` and `@generator` for tests ([testing.md](testing.md)).

## Types

### E0401: mismatched types

A value has a different type from the one required.

Convert the value: `str(x)`, `f64(x)`, `i64(x)`. Scepter never converts by itself.

### E0402: wrong number of arguments

A call has too many or too few arguments.

Compare the call with the definition of the function.

### E0403: wrong return type

A `return` value does not match the declared return type.

Return a value of the type after `->`, or correct that type.

### E0404: unknown field or method

The struct has no such field or method.

The label names the type. Methods of a struct are in its definition; what can be done with texts is in `std.string`.

### E0405: non-exhaustive match

A `match` does not cover every variant.

Add the missing cases that are named, or `case _:` for all others.

### E0406: cannot infer type

An empty list, `Nothing` or `Err(...)` with no expected type.

Say what it is: `xs: list[i64] = []`, `x: Option[i64] = Nothing`.

### E0407: operator not supported

An operator is not defined for these operand types.

Convert one of the two, or call a function that does it.

### E0408: condition is not bool

A condition or logic operand is not a `bool`.

Compare: `x != 0`, `len(xs) > 0`, `s != ""`.

### E0409: not callable

The called value is not a function, method or constructor.

Remove the brackets, or call a function of another name.

### E0410: literal out of range

A number literal does not fit its type.

Use a larger type, for example `i64` in place of `i8`.

### E0411: missing return

A function with a return type can reach its end without returning.

Every way through the function needs a `return`, also the one after the last `if`.

### E0412: pattern does not fit

A `case` pattern does not match the matched value's type.

Compare the pattern with the type of the value after `match`.

### E0413: cannot assign

Assignment to a constant or to something that is not assignable.

Constants stay as they are. Use a variable inside of a function.

### E0414: missing field

A struct is constructed without a value for a field that has no default.

Give a value for the field, or give the field a default in the struct: `x: i64 = 0`.

### E0415: possible data race

A `par for` body writes to something shared between iterations, or does input/output.

Every turn of the loop may write only to its own place, for example `out[i]`. Collect there, and add up after the loop.

### E0416: not allowed in a `par for` body

`return`, or `break` of the `par for` itself.

Use a normal `for` when the loop has to end early.

### E0417: shapes do not fit

Two tensor shapes that an operation, a call or an assignment needs to agree.

The label shows both shapes. For `a @ b`, the last size of `a` has to be the last but one of `b`.

### E0418: wrong number of dimensions

An operation needs a tensor with more or fewer dimensions.

`x.reshape(...)`, `x.unsqueeze(0)` and `x.squeeze(0)` change the number of dimensions.

### E0419: dtypes differ

Tensors of different element types meet, or an operation is not defined for one.

Convert one of them, for example with `x.to_f32()`.

### E0420: input or output in a gradient

`grad` of a function that prints, reads or writes.

Compute the value first, and print it outside of the function.

### E0421: no derivative

`grad` of something that cannot be differentiated.

Only functions of tensors and floating point numbers have a gradient. The label says which part has none.

## While the program runs

### E0501: division by zero

`/`, `//` or `%` with a zero divisor.

Test for zero before: `if b != 0:`.

### E0502: index out of range

A list index is negative or too large.

The label shows the index and the length. The last item has the index `len(xs) - 1`.

### E0503: integer overflow

A result does not fit its integer type.

Use a larger type. With `--release` a result that is too large starts again from below, without a message; `--release --overflow-checks` keeps this error (docs/overflow.md).

### E0504: stack overflow

Recursion is too deep.

Is there a case in which the function does not call itself? For very deep recursion, use a loop.

### E0505: invalid operation

A negative integer exponent, a zero `range` step, `sqrt` of a negative number, a shift too large.

The label says which value was not possible.

### E0506: not implemented

Tensors and `grad` are syntax-only in v0.

It is not there yet.

### E0507: key not found

`m[k]` where the dict has no key `k` (use `m.get(k)` or `m.contains(k)`).

`m.get(k)` gives an `Option`, `m.get_or(k, 0)` a value of your choice.

### E0511: shape mismatch

Tensor sizes that were only known at run time do not fit.

The label shows both sizes. Print `x.size(0)` before the line.

### E0512: built for another kind of processor

The program needs instructions that this processor does not have. Build it with `--portable`.

Build it with `--release --portable`, or on the computer on which it runs.

### E0513: the program has crashed

It used memory that is not its own, or an instruction that the processor does not have. Without `--unchecked` that is a mistake in Scepter.

With `--unchecked`: run it without that, and it says what is wrong and where. Otherwise it is a mistake in Scepter; [please report it](https://github.com/aaronmcgeo/Scepter/issues) with the program.

### E0514: Python

An exception of Python that nobody caught, or there is no Python that can be used.

Above it is the traceback of Python. To go on in spite of it, catch it: `try:` and `except PyError as e:`. For "Python cannot be used", `scepter doctor` says which one was found; `SCEPTER_PYTHON` names another one. See [python.md](python.md).

## Model files

### E0601: cannot open

A model file is not there or cannot be read.

Is the path right? In the text of a program, `\\` is one backslash; `/` works on every system.

### E0602: not a model file

Another kind of file, or a version or byte order that is not supported.

Models are `.gguf` or `.safetensors` files. A small file is often the page of a website that was saved instead of the model.

### E0603: damaged file

A count, a position or a name in a model file is not possible.

Download the file again: usually the download was interrupted.

### E0604: unsupported tensor type

A tensor is stored in a format that Scepter cannot read.

Look for the same model in another format, for example Q4_K_M, Q8_0 or F16.

### E0605: unsupported architecture

The model is of a kind that Scepter cannot run.

[docs/llm](llm/README.md) lists the kinds of models that run.

### E0606: unusable configuration

Sizes of the model are missing or make no sense.

The file `config.json` next to a `.safetensors` file has to be the one of this model.

### E0607: unusable tokenizer

The tokenizer of a model is damaged, or of a kind that Scepter does not have.

The file `tokenizer.json` next to a `.safetensors` file has to be the one of this model.

### E0608: incomplete model

A tensor of a model is missing or has another shape than its configuration says.

Large models are in several files. All of them have to be in the folder, with `model.safetensors.index.json`.

### E0609: the session cannot do that

The model that guesses ahead has another vocabulary or remembers too little, or early exit has no such layer. Or the context is too small
for a text without an end (`go_on`).

Use a small model of the same family, or leave guessing out. For `go_on`, make the context larger, or keep fewer tokens.

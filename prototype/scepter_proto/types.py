"""Type representations used by the checker (milestone M5).

A Type is a small immutable value. Two types are the same type when they compare equal, so the
checker can simply write `actual == expected`. Struct and enum types are identified by name.

`name` gives the short name the interpreter uses to ask "is this an integer type, a float type?".
`str(type)` gives the text shown in error messages, like `list[i64]` or `Tensor[f32, B, 10]`.
"""

from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class Type:
    @property
    def name(self) -> str:
        return str(self)


@dataclass(frozen=True)
class Prim(Type):
    """i8..u64, f32, f64, bool, str and None."""

    pname: str

    @property
    def name(self) -> str:
        return self.pname

    def __str__(self) -> str:
        return self.pname


@dataclass(frozen=True)
class DictT(Type):
    """dict[K, V]: a hash map that remembers insertion order (P3-M5)."""

    key: Type
    val: Type

    @property
    def name(self) -> str:
        return "dict"

    def __str__(self) -> str:
        return f"dict[{self.key}, {self.val}]"


@dataclass(frozen=True)
class SetT(Type):
    """set[T]: a hash set that remembers insertion order (P3-M5)."""

    elem: Type

    @property
    def name(self) -> str:
        return "set"

    def __str__(self) -> str:
        return f"set[{self.elem}]"


@dataclass(frozen=True)
class ListT(Type):
    elem: Type

    @property
    def name(self) -> str:
        return "list"

    def __str__(self) -> str:
        return f"list[{self.elem}]"


@dataclass(frozen=True)
class OptionT(Type):
    elem: Type

    @property
    def name(self) -> str:
        return "Option"

    def __str__(self) -> str:
        return f"Option[{self.elem}]"


@dataclass(frozen=True)
class ResultT(Type):
    ok: Type
    err: Type

    @property
    def name(self) -> str:
        return "Result"

    def __str__(self) -> str:
        return f"Result[{self.ok}, {self.err}]"


@dataclass(frozen=True)
class StructT(Type):
    sname: str

    @property
    def name(self) -> str:
        return self.sname

    def __str__(self) -> str:
        return self.sname


@dataclass(frozen=True)
class EnumT(Type):
    ename: str

    @property
    def name(self) -> str:
        return self.ename

    def __str__(self) -> str:
        return self.ename


@dataclass(frozen=True)
class TensorT(Type):
    dtype: Prim
    dims: tuple[int | str, ...]  # integer sizes, or names for symbolic dimensions

    @property
    def name(self) -> str:
        return "Tensor"

    def __str__(self) -> str:
        return f"Tensor[{', '.join([str(self.dtype), *map(str, self.dims)])}]"


@dataclass(frozen=True)
class FuncT(Type):
    params: tuple[Type, ...]
    ret: Type

    @property
    def name(self) -> str:
        return "function"

    def __str__(self) -> str:
        return f"fn({', '.join(map(str, self.params))}) -> {self.ret}"


@dataclass(frozen=True)
class ErrorT(Type):
    """The type of an expression that already has an error. It matches everything, so one mistake
    does not cause a chain of follow-up errors."""

    @property
    def name(self) -> str:
        return "error"

    def __str__(self) -> str:
        return "<error>"


I8, I16, I32, I64 = Prim("i8"), Prim("i16"), Prim("i32"), Prim("i64")
U8, U16, U32, U64 = Prim("u8"), Prim("u16"), Prim("u32"), Prim("u64")
F32, F64 = Prim("f32"), Prim("f64")
BOOL, STR, NONE = Prim("bool"), Prim("str"), Prim("None")
ERROR = ErrorT()

# Every primitive type by the name used in the source. `int` and `float` are aliases (DQ-14).
PRIMITIVES: dict[str, Prim] = {
    t.pname: t for t in (I8, I16, I32, I64, U8, U16, U32, U64, F32, F64, BOOL, STR, NONE)
}
PRIMITIVES["int"] = I64
PRIMITIVES["float"] = F64

INT_TYPES = frozenset({I8, I16, I32, I64, U8, U16, U32, U64})
SIGNED_TYPES = frozenset({I8, I16, I32, I64})
FLOAT_TYPES = frozenset({F32, F64})

INT_RANGES: dict[Prim, tuple[int, int]] = {
    I8: (-(2**7), 2**7 - 1),
    I16: (-(2**15), 2**15 - 1),
    I32: (-(2**31), 2**31 - 1),
    I64: (-(2**63), 2**63 - 1),
    U8: (0, 2**8 - 1),
    U16: (0, 2**16 - 1),
    U32: (0, 2**32 - 1),
    U64: (0, 2**64 - 1),
}


def is_int(t: Type) -> bool:
    return t in INT_TYPES


def is_float(t: Type) -> bool:
    return t in FLOAT_TYPES


def is_numeric(t: Type) -> bool:
    return is_int(t) or is_float(t)

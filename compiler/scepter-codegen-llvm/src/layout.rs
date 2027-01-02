//! The memory layout of Scepter values, exactly as the C compiler lays out the C types the C back
//! end declares (the IR and the C helpers share memory). The helper file checks every size and
//! offset used here with `_Static_assert`, so a mistake is a build error, not a wrong answer.

use scepter_codegen_c::Helpers;
use scepter_sema::{Prim, Type};

/// How a value of a type is held in IR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An integer: bits and signedness.
    Int(u32, bool),
    F32,
    F64,
    /// `bool` and `None`: one byte (C's `_Bool` and `uint8_t`).
    Byte,
    /// A pointer: a list, struct, dict or set object, a function value, a tensor.
    Ptr,
    /// `str`: {bytes, length, owner}, 24 bytes.
    Str,
    /// An enum, Option or Result value: a tag and a union (only helpers look inside).
    Agg,
}

pub fn kind(ty: &Type) -> Kind {
    match ty {
        Type::Prim(p) => match p {
            Prim::I8 => Kind::Int(8, true),
            Prim::I16 => Kind::Int(16, true),
            Prim::I32 => Kind::Int(32, true),
            Prim::I64 => Kind::Int(64, true),
            Prim::U8 => Kind::Int(8, false),
            Prim::U16 => Kind::Int(16, false),
            Prim::U32 => Kind::Int(32, false),
            Prim::U64 => Kind::Int(64, false),
            Prim::F32 => Kind::F32,
            Prim::F64 => Kind::F64,
            Prim::Bool | Prim::None | Prim::Packed => Kind::Byte,
            Prim::Str => Kind::Str,
            Prim::Py => Kind::Ptr,
        },
        Type::Vec(..) | Type::Enum(_) | Type::Option(_) | Type::Result(..) => Kind::Agg,
        _ => Kind::Ptr,
    }
}

fn align_up(x: u64, a: u64) -> u64 {
    x.div_ceil(a) * a
}

/// Size and alignment of a value of `ty` (C's sizeof and _Alignof).
pub fn size_align(ty: &Type, h: &Helpers) -> (u64, u64) {
    if let Type::Vec(p, n) = ty {
        let (s, a) = size_align(&Type::Prim(*p), h);
        return (s * u64::from(*n), a);
    }
    match kind(ty) {
        Kind::Int(bits, _) => (u64::from(bits) / 8, u64::from(bits) / 8),
        Kind::F32 => (4, 4),
        Kind::F64 | Kind::Ptr => (8, 8),
        Kind::Byte => (1, 1),
        Kind::Str => (24, 8),
        Kind::Agg => {
            let variants = h.variants(ty);
            let (mut usize_, mut ualign) = (0, 1);
            let mut any = false;
            for payload in &variants {
                if payload.is_empty() {
                    continue;
                }
                any = true;
                let fields: Vec<(u64, u64)> = payload
                    .iter()
                    .map(|(t, boxed)| if *boxed { (8, 8) } else { size_align(t, h) })
                    .collect();
                let (s, a) = struct_size(&fields);
                usize_ = usize_.max(s);
                ualign = ualign.max(a);
            }
            if !any {
                return (4, 4);
            }
            let off = align_up(4, ualign);
            (align_up(off + usize_, ualign.max(4)), ualign.max(4))
        }
    }
}

/// Size and alignment of a C struct with these members, in order.
fn struct_size(fields: &[(u64, u64)]) -> (u64, u64) {
    let (mut off, mut align) = (0, 1);
    for (s, a) in fields {
        off = align_up(off, *a) + s;
        align = align.max(*a);
    }
    (align_up(off, align), align)
}

/// The size of `sct_obj`, the header of every heap object: {u32 rc, u8 flags, u8 cls, u16 call, type},
/// plus three debug-build pointers (the live list and the allocation site).
pub fn header(release: bool) -> u64 {
    if release { 16 } else { 40 }
}

/// Offsets of the fields of a struct object (after the header), and the object's size.
pub fn struct_fields(fields: &[Type], release: bool, h: &Helpers) -> (Vec<u64>, u64) {
    let mut off = header(release);
    let mut align = 8;
    let mut offs = Vec::new();
    for t in fields {
        let (s, a) = size_align(t, h);
        off = align_up(off, a);
        offs.push(off);
        off += s;
        align = align.max(a);
    }
    (offs, align_up(off, align))
}

/// The members of list objects (`SCT_DEFINE_LIST`): data, len and cap after the header.
pub fn list_data(release: bool) -> u64 {
    header(release)
}

pub fn list_len(release: bool) -> u64 {
    header(release) + 8
}

/// `len` of a dict or set object (`SCT_DEFINE_DICT`: e, n, cap, len, idx, mask).
pub fn map_len(release: bool) -> u64 {
    header(release) + 24
}

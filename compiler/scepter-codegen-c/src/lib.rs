//! The C back end: SIR to C11, plus the runtime that every compiled program is linked with.
//!
//! The runtime (`runtime/scepter_rt.h` and `runtime/scepter_rt.c`) is embedded in the compiler with
//! `include_str!`, so a `scepter` binary needs nothing next to it: the driver writes both files
//! beside the generated C and calls the C compiler.

mod ctypes;
mod emit;
mod tensors;

pub use emit::{Helpers, Options, generate};
pub use tensors::{kernels, uses_tensors};

/// The runtime header, included by every generated program.
pub const RUNTIME_H: &str = include_str!("../../../runtime/scepter_rt.h");

/// The runtime source: errors, the allocator, text formatting.
pub const RUNTIME_C: &str = include_str!("../../../runtime/scepter_rt.c");

/// The tensor runtime, linked into programs that use tensors.
pub const TENSOR_FILES: &[(&str, &str)] = &[
    (
        "sct_tensor.h",
        include_str!("../../../runtime/tensor/sct_tensor.h"),
    ),
    (
        "sct_tensor_impl.h",
        include_str!("../../../runtime/tensor/sct_tensor_impl.h"),
    ),
    (
        "sct_kmath.h",
        include_str!("../../../runtime/tensor/sct_kmath.h"),
    ),
    (
        "sct_tensor.c",
        include_str!("../../../runtime/tensor/sct_tensor.c"),
    ),
    (
        "sct_kernels.c",
        include_str!("../../../runtime/tensor/sct_kernels.c"),
    ),
    (
        "sct_file.c",
        include_str!("../../../runtime/tensor/sct_file.c"),
    ),
    (
        "sct_grad.c",
        include_str!("../../../runtime/tensor/sct_grad.c"),
    ),
];

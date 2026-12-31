//! The C back end: SIR to C11, plus the runtime that every compiled program is linked with.
//!
//! The runtime (`runtime/scepter_rt.h` and `runtime/scepter_rt.c`) is embedded in the compiler with
//! `include_str!`, so a `scepter` binary needs nothing next to it: the driver writes both files
//! beside the generated C and calls the C compiler.

use std::borrow::Cow;

mod ctypes;
mod emit;
mod python;
mod tensors;

pub use emit::{Helpers, Options, generate};
pub use python::uses_python;
pub use tensors::{kernels, uses_device, uses_tensors};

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
        "sct_level.h",
        include_str!("../../../runtime/tensor/sct_level.h"),
    ),
    (
        "sct_kmath.h",
        include_str!("../../../runtime/tensor/sct_kmath.h"),
    ),
    (
        "sct_map.c",
        include_str!("../../../runtime/tensor/sct_map.c"),
    ),
    (
        "sct_quant.c",
        include_str!("../../../runtime/tensor/sct_quant.c"),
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
    (
        "sct_tune.c",
        include_str!("../../../runtime/tensor/sct_tune.c"),
    ),
];

/// Chooses the kernels when a portable program starts.
pub const DISPATCH_FILE: (&str, &str) = (
    "sct_dispatch.c",
    include_str!("../../../runtime/tensor/sct_dispatch.c"),
);

/// The files with kernels: a portable program has them once for each level (`sct_level.h`).
pub const LEVEL_FILES: &[&str] = &["sct_kernels.c", "sct_quant.c", "kernels.c"];

/// The bridge to Python (`runtime/python/`); the last file only for programs that use tensors too.
pub const PYTHON_FILES: &[(&str, &str)] = &[
    ("sct_py.h", include_str!("../../../runtime/python/sct_py.h")),
    ("sct_py.c", include_str!("../../../runtime/python/sct_py.c")),
    (
        "sct_py_tensor.c",
        include_str!("../../../runtime/python/sct_py_tensor.c"),
    ),
    (
        "sct_py_module.h",
        include_str!("../../../runtime/python/sct_py_module.h"),
    ),
];

/// `scepter test`: what draws values, runs the cases and makes failures smaller.
pub const TEST_FILE: (&str, &str) = (
    "sct_test.c",
    include_str!("../../../runtime/testing/sct_test.c"),
);

/// The Vulkan back end, linked into programs that ask for a device (`runtime/gpu/`).
pub const GPU_FILES: &[(&str, &str)] = &[
    (
        "vk_platform.h",
        include_str!("../../../runtime/third_party/vulkan/vk_platform.h"),
    ),
    (
        "vulkan_core.h",
        include_str!("../../../runtime/third_party/vulkan/vulkan_core.h"),
    ),
    ("sct_gpu.c", include_str!("../../../runtime/gpu/sct_gpu.c")),
];

/// A runtime file as a program is built with it: the text embedded above. A debug build of the
/// compiler prefers the file in the repository it was built from, so that an edit under `runtime/`
/// reaches programs, and the build cache's hash, without rebuilding the compiler first.
pub fn runtime_text(name: &str, embedded: &'static str) -> Cow<'static, str> {
    if cfg!(debug_assertions) {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime");
        let folders = [
            "",
            "tensor/",
            "gpu/",
            "python/",
            "testing/",
            "third_party/vulkan/",
        ];
        let places = folders.map(|f| format!("{root}/{f}{name}"));
        if let Some(text) = places.iter().find_map(|p| std::fs::read_to_string(p).ok()) {
            return Cow::Owned(text);
        }
    }
    Cow::Borrowed(embedded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_debug_build_reads_the_runtime_from_the_repository() {
        // The embedded text is a decoy here: getting it back would mean the file was not read.
        assert!(runtime_text("scepter_rt.c", "old").contains("sct_par_for"));
        assert!(runtime_text("sct_kernels.c", "old").contains("sct_t_matmul"));
        assert_eq!(runtime_text("no_such_file.c", "old"), "old");
    }

    #[test]
    fn the_runtime_prints_sizes_as_every_c_library_can() {
        // The printf that gcc 13 of MinGW checks against does not know `%zu` (nor `j` and `t`): cast to `unsigned long long`.
        let one = [
            ("scepter_rt.c", RUNTIME_C),
            ("scepter_rt.h", RUNTIME_H),
            TEST_FILE,
            DISPATCH_FILE,
        ];
        let more = [TENSOR_FILES, GPU_FILES, PYTHON_FILES];
        for (name, text) in one.iter().chain(more.into_iter().flatten()) {
            for bad in ["%zu", "%zd", "%zx", "%ju", "%jd", "%tu", "%td"] {
                let text = runtime_text(name, text);
                assert!(!text.contains(bad), "{name} has {bad} in it");
            }
        }
    }
}

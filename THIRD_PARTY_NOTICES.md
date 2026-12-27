# Third-party notices

Scepter is Apache-2.0 (LICENSE). The repository also contains, or its build uses, the following.

| Component | Where | License |
| --- | --- | --- |
| Space Grotesk (font) | assets/brand/fonts/SpaceGrotesk.ttf | SIL Open Font License 1.1 (SpaceGrotesk-OFL.txt) |
| Vulkan-Headers (vulkan_core.h without the extensions, vk_platform.h) | runtime/third_party/vulkan/, and in programs that choose a device | Apache-2.0 (LICENSE-Apache-2.0.txt) |
| Properties of characters from the Unicode Character Database | stdlib/orb/text/unicode_data.scep, and in programs that use a tokenizer | Unicode-3.0 (runtime/third_party/unicode/LICENSE-UNICODE.txt) |
| Inter (font) | assets/brand/fonts/Inter.ttf | SIL Open Font License 1.1 (Inter-OFL.txt) |

In the archives of a release for Windows, folder `link/x86_64-windows-gnu`, and in programs that are built with them:

| Component | License |
| --- | --- |
| The runtime of MinGW-w64 (crt2.obj, libmingw32.lib, import libraries), compiled by zig 0.17.1 | [Zope Public License 2.1 and others](https://github.com/mingw-w64/mingw-w64/blob/master/COPYING.MinGW-w64-runtime/COPYING.MinGW-w64-runtime.txt) |
| compiler_rt.lib and zigc.lib of zig 0.17.1 (copyright Zig contributors) | MIT |

zig itself is not part of Scepter. If there is no C compiler, Scepter downloads it from ziglang.org, with its license file.

Linked into `scepter` and `scepter-lsp` (the language server):

| Crate | License |
| --- | --- |
| lsp-server, crossbeam-channel, crossbeam-utils, log, serde, serde_core, serde_json, itoa, bitflags | MIT or Apache-2.0 |
| lsp-types, fluent-uri, zmij | MIT |
| memchr | MIT or Unlicense |
| rspirv, spirv | Apache-2.0 |
| bitflags 2, rustc-hash | MIT or Apache-2.0 |
| block-buffer, cfg-if, const-oid, cpufeatures, crc32fast, crypto-common, digest, equivalent, filetime, flate2, getrandom, hashbrown, hybrid-array, indexmap, sha2, tar, typed-path, typenum, windows-link, windows-sys, zeroize (only `scepter`) | MIT or Apache-2.0 |
| constant_time_eq (only `scepter`) | CC0-1.0, MIT-0 or Apache-2.0 |
| lzma-rust2 (only `scepter`) | Apache-2.0 |
| zip (only `scepter`) | MIT |
| zlib-rs (only `scepter`) | Zlib |
| The Rust standard library (copyright The Rust Project Developers) | MIT or Apache-2.0 |

Used only while building them: serde_derive, serde_repr, zeroize_derive, proc-macro2, quote, syn (MIT or Apache-2.0) and
unicode-ident (MIT or Apache-2.0, and Unicode-3.0).

The VS Code extension bundles vscode-languageclient and what it needs; their licenses are in
editors/vscode/THIRD_PARTY_NOTICES.md, which is part of the package.

Rust crates are listed with their versions in Cargo.lock. Tools that are used only for development and
not distributed (Python packages in requirements-dev.txt, resvg, hyperfine) keep their own licenses.

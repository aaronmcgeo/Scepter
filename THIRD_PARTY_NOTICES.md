# Third-party notices

Scepter is Apache-2.0 (LICENSE). The repository also contains, or its build uses, the following.

| Component | Where | License |
| --- | --- | --- |
| Space Grotesk (font) | assets/brand/fonts/SpaceGrotesk.ttf | SIL Open Font License 1.1 (SpaceGrotesk-OFL.txt) |
| Vulkan-Headers (vulkan_core.h without the extensions, vk_platform.h) | runtime/third_party/vulkan/, and in programs that choose a device | Apache-2.0 (LICENSE-Apache-2.0.txt) |
| Properties of characters from the Unicode Character Database | stdlib/orb/text/unicode_data.scep, and in programs that use a tokenizer | Unicode-3.0 (runtime/third_party/unicode/LICENSE-UNICODE.txt) |
| Inter (font) | assets/brand/fonts/Inter.ttf | SIL Open Font License 1.1 (Inter-OFL.txt) |

Linked into `scepter` and `scepter-lsp` (the language server):

| Crate | License |
| --- | --- |
| lsp-server, crossbeam-channel, crossbeam-utils, log, serde, serde_core, serde_json, itoa, bitflags | MIT or Apache-2.0 |
| lsp-types, fluent-uri, zmij | MIT |
| memchr | MIT or Unlicense |
| rspirv, spirv | Apache-2.0 |
| bitflags 2, rustc-hash | MIT or Apache-2.0 |
| The Rust standard library (copyright The Rust Project Developers) | MIT or Apache-2.0 |

Used only while building them: serde_derive, serde_repr, proc-macro2, quote, syn (MIT or Apache-2.0) and
unicode-ident (MIT or Apache-2.0, and Unicode-3.0).

The VS Code extension bundles vscode-languageclient and what it needs; their licenses are in
editors/vscode/THIRD_PARTY_NOTICES.md, which is part of the package.

Rust crates are listed with their versions in Cargo.lock. Tools that are used only for development and
not distributed (Python packages in requirements-dev.txt, resvg, hyperfine) keep their own licenses.

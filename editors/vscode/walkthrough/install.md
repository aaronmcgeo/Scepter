# Two programs

- **`scepter`**, the compiler
- **`scepter-lsp`**, which tells the editor what the compiler knows. On Windows x64 it is included.

With [Rust](https://rustup.rs) and a C compiler installed:

```sh
git clone https://github.com/aaronmcgeo/Scepter
cd Scepter
cargo install --path compiler/scepter-driver
cargo install --path compiler/scepter-lsp
```

Are they somewhere else? Set `scepter.compilerPath` and `scepter.serverPath`.

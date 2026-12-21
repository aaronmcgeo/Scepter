# Phase 2, M6: the driver, the build cache and the checks

Code: `compiler/scepter-driver/src/` (`main.rs`: the command line, `build.rs`: the C compiler call and the
cache, `cc.rs`: finding the C compiler), `tasks.py`, `.github/workflows/ci.yml`.

## What it does

`scepter run | build | check | emit-c`, with `--release`, `--unchecked`, `--cc`, `-o`, `--keep-c`,
`--debug-lines`, `--verbose`, and `-- program arguments`. Exit codes match the prototype: 0, 65 for a
compile error, 70 for a run-time error. 101 means a bug in the compiler.

## How it works

1. **Finding a C compiler:** `--cc`, then `SCEPTER_CC`, then `clang`, `gcc`, `zig cc`. The driver
   searches `PATH` itself and asks the compiler for its target (`-dumpmachine`) to choose link flags
   (MinGW, Microsoft or Unix).
2. **A content-hash cache.** The program, the runtime, the compiler version, the C compiler and all
   flags go into a 64-bit FNV hash. The build goes in `.scepter-build/<hash>/`; if `prog` is already
   there, nothing is compiled. Running an unchanged example takes a few milliseconds.
3. **A big stack for the compiler itself.** The compiler is recursive, so it runs on a 256 MB thread;
   a crash there is reported as an internal error (101) and not as a segmentation fault.
4. **Tensor syntax.** Tensor types, `model`, `grad(f)`, `par for` and `comptime` are checked; a tensor
   operation or a call of a `grad` value stops the program with E0506 at run time, exactly like the
   prototype (the spec says run time, and example 20 must run).
5. **`python tasks.py conformance`** is the safety net: the front end against the prototype (including
   150 mutated programs), the 95 programs on both backends, the same in release mode, and every runnable
   program of the prototype's tests. CI runs it on Linux (clang, then gcc) and Windows (MinGW gcc).

## Key ideas

- **A cache key is everything that can change the result**, and nothing else.
- **Exit codes are an interface.** Tests and scripts depend on 65 and 70.
- **Test the compiler like a user would:** write the program, run it, compare.

## Three things to try changing

1. Run an example with `-v` twice and watch the cache hit. Change the `--cc` and see the miss.
2. Add `--emit-sir` as an alias of `check --dump-sir`.
3. Make `build` print the size of the executable. Compare debug and `--release`.

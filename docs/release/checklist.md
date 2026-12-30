# Before a release

In this order. A tag is never moved or made again: what is wrong after it gets a new version.

## Before the commit

1. `python tasks.py check` is green on exactly the files that will be committed.
2. **Real programs with every C compiler that is supported:** `python tools/compilers_test.py`. It builds and runs programs as a user does, in four ways, and looks which compiler was really used. On Windows
   these are gcc, the clang of LLVM with the headers and libraries of Visual Studio, clang-cl, and zig, which Scepter fetches; on Linux clang, gcc and zig; on a Mac clang and zig. A compiler that is not on this computer
   is tested by the CI, and has to be green there.
3. `python tasks.py install-test` and `python tasks.py vsix --test`.
4. `python tasks.py bench-compare`: no row more than 5% slower, or the reason is in the report.
5. The version is the same in `Cargo.toml`, `Cargo.lock` and `editors/vscode/package.json`, and CHANGELOG.md has a part for it. The readme, the changelog and the known issues say what is slower or missing.

## Before the tag

6. Every job of the CI is green on exactly the commit that gets the tag. That includes the jobs *llvm-clang*, *clang-cl* and *zig* on Windows.
7. A trial of the packages on the same commit, which publishes nothing: `gh workflow run release.yml --ref main`. It installs each package on a machine without a compiler, and then builds real programs with every compiler
   of a machine that has them (*every compiler on ...*).

## After the tag

8. `release.yml` publishes only when the packages, the extension and *every compiler on ...* are green. Then it runs the line from the readme on Windows, Linux and macOS.
9. If that fails, the release is public already: put a warning on top of its notes, and correct it in a new version.

## Why there is a list of compilers

v0.6.0 passed everything that was tested, and did not build a single program for people who had the clang of LLVM and Visual Studio on Windows: the CI had gcc there, and the test of the packages had no compiler at all. A warning of the
headers of Microsoft counted as an error, and behind it a function was missing that only other compilers bring along. Warnings are errors in the tests of Scepter only (`SCEPTER_WERROR=1`), and never for users.

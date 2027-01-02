# Changelog

All notable changes to Scepter. Versions follow [Semantic Versioning](https://semver.org).

## [Unreleased]

### Added

- `scepter test --timeout SECONDS`: a case that takes longer fails (10 seconds if you say nothing, 0: no limit). A test that never ends or crashes no longer stops the others.

### Fixed

- After an error in a function of a module for Python, and in a property test, the memory that the function had is freed: texts, lists, structs, tensors and objects of Python. Before, it was lost. Calls from Python take about 10 ns longer for that (docs/perf/phase6_5.md).
- A recursion that never ends is a `RecursionError` in modules for Python built without `--debug` too. Before, it ended Python. In `scepter test --release` it fails its own test only.
- An exception of Python in a function of the program that Python has called goes back to Python, and `try`, `attempt` or Python can catch it. Before, it ended the program, unless the function had been handed over inside of a `try`.
- In a module for Python, a default value of a struct that calls a function (`b: i64 = f()`) is work like any other: `with` blocks in it are closed after an error, `try` works, and an exception of Python ends it. Before, that could be a `SystemError` or a crash.
- A chain of hundreds of thousands of structs (`next: Option[Node]`) can be freed in a `par for`. Before, that was E0504.
- *Run with Scepter* in the Windows Explorer finds files with the name of a variable between two `%`, for example `%OS%.scep`. Install once more, over the old version, to get it. New for this: `scepter run --pause`, which waits for a key at the end.

## [0.6.1] - 2026-12-30

Programs build on Windows with the clang of LLVM and Visual Studio. Nothing else is new; everything about 0.6.0 is [further down](CHANGELOG.md#060---2026-12-30).

### Fixed

- **On Windows with the clang of LLVM and Visual Studio, no program could be built in v0.6.0** ("the C compiler rejected scepter_rt.c"). The headers of Microsoft call `getenv`, `fopen` and others deprecated, and Scepter took that
  warning for an error. Behind it were three more: a function for numbers of 128 bits that the libraries of Microsoft do not have,
  another kind of `setjmp` (modules for Python, `scepter test`), and a header that gives the word `small` another meaning (programs that choose a device).
- **A warning of the C compiler never stops a build any more.** The next version of a compiler will have new ones, and nobody who builds a program can do anything about them. Only the tests of Scepter itself still count warnings as errors.
- `SCEPTER_CC=clang-cl` works. It did not know the options that Scepter gives it.
- `scepter run` without `--release` works with gcc 13.2 of MinGW, which did not like the text of a message.
- A Scepter that was built from its source made modules for Python with zig that Python could not load, on Windows. (The packages of the release did not have this mistake.)

### Changed

- The tests of every change build and run all programs on Windows with the clang of LLVM, with clang-cl and with zig too, not only with gcc. And a release is only published after its packages have built real programs with
  every compiler that is supported, on Windows, Linux (x64) and macOS (Apple silicon) ([checklist](docs/release/checklist.md)).

## [0.6.0] - 2026-12-30

Install it with one line, use the libraries of Python in it, and call it from Python.

### Slower, or not reached

- **`fannkuch`, one of nine small programs, is 9% slower than in v0.5.0** (1.07 to 1.11 times the time). The code of the function is the same, but it stands at another place in memory. Three more of 30 rows were 5 to 10% slower in the first race (`matmul2d`, and a small network with 6 threads), but not when they were raced again. Reading with Llama 3.2 1B was 9% slower in one of two races.
- **Products of matrices on a server (a Xeon at Kaggle) are not always as fast as PyTorch's**, which was the goal. With 4 threads they are level or slightly ahead from 256 x 256 up. With 2 threads they are level at 256 and 512, 3% slower at 1,024, and 10 to 12% slower at 1,536 and 2,048.
  Products of 128 x 128 are 10 to 15% slower with 2 and 4 threads.
- **Threads of language models have cores of their own only on Windows**, on processors with fast and slow cores. On Linux and macOS the system decides, as before.
- The speed of the AVX-512 kernels is not measured: there was no computer with it.

### Added

- **The libraries of Python**: `from python import numpy as np` (docs/python.md). Calls, attributes, slices, operators and loops work as in Python; what comes back is converted when you
  say so, `int(x)`, `list[str](x)`. Tensors, NumPy and PyTorch share their memory. An exception shows the traceback and the line of Scepter; `try: ... except PyError as e:` catches it, and `std.python.attempt` makes a `Result` of it. Python 3.10 or
  newer is looked for when the program runs; programs without it stay as they are.
- **`main` is not needed any more**: a program can be one line, `print("Hello, world!")`. Functions read the variables at the top level.
- **`with`** for structs with `__enter__` and `__exit__`, for objects of Python, and for files: `fs.open(path, "r")` in `std.fs` (docs/language/with.md). They are closed on every way out, also by an error.
- **Property tests** (docs/testing.md): `@property_test` above a function that returns a `bool`, and `scepter test file.scep` looks for values for which it is not true, makes them as small as possible, and can repeat exactly
  that case with `--replay`. `@generator` for your own values, with `std.testing`.
- **Language models write with half of the threads as fast as before or a little faster** (between 1% slower and 7% faster in three races with three models). **Only on Windows**, on processors with fast and slow cores: every thread gets a core of its own when there are enough. Reading is as fast as before with 8 threads, and with 4 threads 30 to 41% faster when they are tied than when they are not (docs/tuning.md). `SCEPTER_PIN=off` turns it off.
- **A small GPT trains 8 to 12% faster than in v0.5.0, and its forward pass is 14 to 22% faster** (i3-1215U, 4 to 8 threads, bench/RESULTS-phase6.md).
- **Products of matrices are two to three times as fast when gcc builds the program**, as on many Linux computers: gcc kept the sums of the innermost loop in memory (measured with gcc 13.3 and 15.2, docs/perf/phase6.md). With clang nothing changes.
- Products of matrices read the left matrix where it is, without a copy (except when it is transposed, or when its rows are more than 1,024 numbers apart on a processor with less than 512 KB of second-level cache for a core). With this and four smaller changes Scepter matches or slightly beats PyTorch from 256 up, at 4 threads, on Kaggle
  (docs/perf/phase6.md; slower there: 128 x 128 by 10 to 15%, and 1,024 to 2,048 with 2 threads by 2 to 12%).
- Products of matrices use larger pieces of work on processors with less than 512 KB of second-level cache for each thread: up to 7% faster on Kaggle's Xeon (docs/perf/phase6.md).
- `orb.cpu.topology()`: how many fast and slow cores the processor has.
- A call from Python into a module costs a quarter to a third of what it did: 38 ns instead of 169 for a function that does nothing, 69 instead of 213 for one that adds two numbers (alone on a fast core of an i3-1215U).
- **Chats without an end** (docs/llm/endless.md): when the memory is full, the first tokens stay, the oldest quarter of the others goes, and the rest moves up, in most cases without being read again. 50,000 tokens in a row used the same 323 MB. `Session.go_on` in programs.
- **`--release --overflow-checks`** (docs/overflow.md): whole numbers that do not fit stop the program with E0503, as they do without `--release`. Loops still use vectors. On a fast core of an i3-1215U a sum of a million `i64`
  takes 1.12 times as long, `i64` matmul 1.42 times, `f64` matmul the same, a sum in the cache 2.16 times, and the worst case 3.9 times.
- **Modules for Python, written in Scepter**: `@export` above a function or a struct, and `scepter build --python-module NAME file.scep` makes a `.pyd` or `.abi3.so` for Python 3.10 and newer
  (docs/python-modules.md). Arrays of NumPy and PyTorch go in without a copy when their type and layout fit, and tensors come out as arrays of NumPy without one, errors are exceptions, structs are classes, and other threads of Python go on while Scepter works.
- `examples/python`: a plot with matplotlib, a table of pandas, JSON with requests, a race of two tokenizers.
- **`scepter guide`**: the manual in the program itself, without the internet. `scepter guide tensors` reads a page, `scepter guide errors E0401` explains an error, and `scepter guide sort` looks for a word on all pages.
- **For coding agents**: `skills/scepter/SKILL.md` is all that Claude Code and others need to write Scepter. Copy the folder `skills/scepter` into `.claude/skills` of a project, or into `~/.claude/skills`.
- **New icons for `.scep` files**: a page with the scepter in the Explorer and on Linux, and a small scepter in VS Code, for light and for dark themes.
- The installer tells the Windows Explorer and the Linux desktop what a `.scep` file is. A double click opens the editor; *Run with Scepter* is in the menu of the right mouse button.
- **Installing with one line** (docs/install.md), on Windows, Linux and macOS, without Rust, without an administrator and without a C compiler: if there is none that works, Scepter
  fetches one once (zig, 50 to 100 MB) and checks it. The extension for VS Code does the same with a button.
- **`scepter doctor`** looks at everything that Scepter needs and says how to correct what is wrong; `--json` for editors.
- `scepter toolchain install` fetches that compiler now, `--archive <file>` takes it from a file, for computers without internet, and `--again` replaces it.
- `--portable` with `zig cc`.
- **Help that fits what was meant**, for 77 typical mistakes of people who come from Python, C or JavaScript: `input()`, `import numpy`, `class`, `i++`, `&&` ... All of them are in docs/mistakes.md. In VS Code too.
- **`scepter explain E0401`**, and docs/errors.md: what every error means and what to do. docs/troubleshooting.md for everything else.
- Built programs wait for Enter when they were started by a double click (`SCEPTER_PAUSE=0` turns it off), show umlauts and emoji in every console of Windows, and read them from the keyboard.
- `std.env.free_memory()` and `orb.llm.memory(path, context)`. The chat says at the start when a model does not fit into the free memory.
- Programs for Windows say what they are (Properties > Details).
- `scepter migrate` renames `.sct` files to `.scep`, for a whole folder; `--dry-run` only says which.
- `scepter clean` deletes finished builds and says how much that was; `--project` only those of a folder, `--legacy` the `.scepter-build` folders that v0.4 left next to
  programs. `scepter cache info` says where they are and how many (docs/compiler-architecture.md).

### Changed

- `py` is the name of a type now, and `python` that of the modules of Python: a struct or a file of a program needs another name.
- To a terminal, `print` shows every line at once. It waited for 64 KB or the end of the program before.
- A crash is E0513 with a message, and exit code 70. Ctrl+C and the end of a pipe (`| head`) lose nothing that was printed, and a program that nobody reads any more ends.
- Programs use as many threads as a container, `taskset` or a job of Windows gives them.
- `scepter` alone shows the five most important commands. Mistakes on the command line get one line of help, not the whole list.
- When a virus scanner or Smart App Control stops a program that was just built, Scepter says so, and what helps.
- The build cache may have 2 GB before the oldest builds go (it was 500 MB). On a Mac it is in `~/Library/Caches/Scepter`; the old one in
  `~/.cache/scepter` can be deleted.
- A program that is built already starts faster: `scepter run` of "Hello, world!" took 130 ms instead of 176, taking turns (i3-1215U, 40 runs each).
- Another version of the C compiler, or another processor, no longer uses builds that were made for the old one.

### Fixed

- A chain of a million structs is freed without a crash (not in a `par for`, see KNOWN_ISSUES.md).
- After a `break` or `continue` in a branch that had given a tensor another shape, the compiler took the old shape for granted: it refused programs that were right, and
  left out a check in others.
- `scepter fmt` puts no empty lines above an `else` at the top level.
- `orb.save` and `orb.load` on Windows with umlauts in the path, and paths of more than 260 characters in all functions for files.
- Source files that start with a byte order mark, as Windows PowerShell writes them. For UTF-16 there is a message that says what it is.
- `scepter run` on Windows gave exit codes above 255 on wrongly: 256 became 0.
- The runtime did not compile on a Mac with an Intel processor.
- `scepter clean` right after a program has run no longer fails on Windows because a virus scanner still looks at it.
- A clang or gcc that is there but cannot build a program, for example clang without the libraries of Visual Studio, is no longer used.
- Two `scepter run` of the same program at the same time, before it was built, could start a program that was only half written.

### Removed

- `.sct` files, which v0.5 still took with a warning, are the error E0309 now.

## [0.5.0] - 2026-12-27

Real language models: Llama 3.2 1B with 4 bits chats on an i3 laptop with 8 GB of RAM, at 25 tokens per second and with 864 MB.

### Added

- **Model files** (docs/llm/files.md): `orb.io.gguf`, `orb.io.safetensors` and `orb.io.config` open GGUF and safetensors files
  without copying them; a 1B model takes about 50 ms. `scepter model-info <file>` says what is in one.
- `Tensor[packed, ...]` for numbers as a file stores them (docs/quantization.md): f16, bf16, Q8_0, Q6_K, Q5_1, Q5_0, Q4_K, Q4_1, Q4_0.
- **Tokenizer** (docs/tokenizer.md): `orb.text.bpe` for Llama 3, Qwen2 and SmolLM2 models, from GGUF files and `tokenizer.json`.
  The same tokens as Hugging Face `tokenizers` on 5,000 texts and every character of Unicode, 6 to 15 times as fast on one thread.
  `orb.text.chat_template` writes conversations like the templates of these models.
- **Language models** (docs/llm/README.md): `orb.llm` runs Llama, SmolLM2 and Qwen2 models with the weights as they are in the file, and `examples/llm/chat.scep` is a
  program to talk to them: streaming, a cache, temperature, top-k, top-p, min-p, repeat penalty, seeds. The same text as Hugging
  Face `transformers` on 50 prompts for SmolLM2-135M and Qwen2.5-0.5B, with logits at most 0.0002 apart.
- `python tools/llm_speed.py` races Scepter, PyTorch and llama.cpp (docs/llm/speed.md). On an i3-1215U Scepter
  writes 1 to 10% faster than llama.cpp with the same files, reads prompts 1.9 to 3.7 times as fast with Q8_0 and Q5_0 weights and 5 to 57% faster with real 4-bit ones, and needs less memory.
  All numbers: bench/RESULTS-phase5.md.
- `x.top(count)`, `orb.memory(3)`, `std.io.write`, `std.time.today`, `std.env.set_threads`, `std.env.cores`, `std.env.peak_memory`.
- `orb.io.json`, `std.env.exit`, `std.fs.folder`.
- `python tasks.py llm-test`: the readers against the reference ones, and with 1,000 damaged files.
- **Quantized models at full speed** (docs/quantization.md): products in whole numbers of 8 bits for Q8_0, Q6_K, Q5_0, Q5_1, Q4_K, Q4_0 and
  Q4_1, on processors with AVX2 (faster with VNNI) and ARM. The perplexity is within 0.1% of llama.cpp's for three models.
  `python tasks.py perplexity`.
- **Programs for every processor** (docs/tuning.md): `--portable` builds one program with kernels for plain x86-64, SSE4.2, AVX2, AVX2 with
  VNNI and AVX-512, or for ARM with and without `sdot`, and the best are chosen when it starts. The AVX-512 ones give
  the right results on a Xeon; their speed is not measured.
- A program that needs instructions which the processor does not have says so (E0512) instead of crashing.
- **`scepter tune`** finds the fastest block sizes and numbers of threads for a processor. The first language model that is
  opened does it too, once, in 3 to 4 seconds. No setting changes a result.
- `/stats` in the chat, `Session.read_speed` and `write_speed`, `orb.tuning`: how close a model is to what the processor can do.
- `std.env.processor`, `std.env.kernels`; `python tasks.py tune-test`.
- **Guessing ahead** (speculative decoding, docs/llm/speculative.md): `Session.guess_with(small)`, and `--draft` in the chat. A small model guesses
  the next tokens and the large one checks several at once: 1.6 times as fast for SmolLM2 1.7B, 1.5 for 360M and 1.2 for Qwen2.5 1.5B on an i3-1215U, with exactly the same text at
  temperature 0 and the same probabilities at any other.
- **Models of which only a part is computed** (docs/llm/sparse.md): mixtures of experts (Granite 3.1 1B-A400M), and models whose neurons are mostly
  silent (ProSparse-MiniCPM-1B). Writing is 2.9 times as fast as with all experts, and 1.4 times as fast as with all
  neurons. With the experts, Scepter reads a prompt 1.7 to 2.1 times as fast as llama.cpp and writes 10% faster.
- **Guesses from the text itself** (docs/llm/speculative.md): `Session.guess_from_text`; the chat does it by itself (`--no-lookup` turns it off). Without a second model, with exactly the same
  text at temperature 0. Llama 3.2 1B writes summaries 1.5 times as fast; SmolLM2 1.7B and Qwen2.5 1.5B return changed code 2.1 times as fast.
- **Profiles** (docs/profiles.md): `--profile` and `--use-profile`. The tokenizer became 9% faster, tight loops stay as they are.
- **`scepter tune --evolve matmul`** (docs/tuning.md) breeds a matrix kernel for this computer. Every variant has to give the right numbers, and the same bits as
  the normal kernel. On an i3-1215U it found one that is 9% faster.
- Builds are kept in one folder for the user, which tidies itself, and no longer in `.scepter-build` next to each program (docs/compiler-architecture.md).
- Tokenizers of the GPT-2 and SentencePiece kinds; the chat formats of Granite and MiniCPM; GGUF files whose tensors all have four dimensions.
- Early exit (docs/llm/early-exit.md), off by default: `Session.exit_early`. It changes the text, and is not worth it with the models tried.

### Fixed

- `par for` and tensors with more threads than free cores, as on a laptop on battery, no longer wait for threads that cannot run (5 times as fast
  with 4 threads on 3 cores).
- `exp`, `sin` and `cos` of an f32 that is infinite or not a number no longer depend on undefined behaviour in C.
- Programs build with gcc 15.

### Changed

- `b.x[i] = v` for a tensor in a field or list changes it in place, as documented; it used to copy the whole tensor.
- A product of a few rows with a large matrix (`x @ w.transpose(0, 1)`) reads the matrix once instead of packing it.
- **Source files end in `.scep`.** Rename your `.sct` files. They still compile, as the main file and as modules, with the
  warning E0309; Scepter 0.6 will no longer accept them (DQ-67).
- Programs with tensors build about twice as fast.
- **Less memory.** The cache of a language model grows with the text instead of being filled with zeros for the whole context: Llama 3.2 1B with room for
  8,192 tokens needs 857 MB instead of 1,391. Tokenizers, and every `dict` and `set`, are smaller.
- Checking several guesses in one step costs less, and how much is guessed depends on what the processor can do (docs/llm/speculative.md).
- Prompts are read 10 to 20% faster, and with the settings of `scepter tune` small models write up to 24% faster (docs/perf/speed-pass.md).
- Fast and slow cores share the work of a loop better (training a small GPT is 5% faster), and tasks of products are smaller (4% more).
- Prompts with quantized weights are read 2 to 3 times as fast with AVX2 but without VNNI. There are kernels for SSE4.2 and for ARM without `sdot`.
- New logo files (docs/brand.md) and an icon for `.scep` files.

### Known limits

- Language models run on the CPU only.
- On a Xeon at Kaggle, single products of matrices are 5 to 20% slower than PyTorch's; training a GPT is 1.2 times as fast.
- Products of 512 x 512 matrices on 8 threads are 2 to 3% slower than in v0.4.0, because threads share work in another way, which makes training faster.
- More in KNOWN_ISSUES.md.

## [0.4.0] - 2026-12-24

A faster Orb, GPUs through Vulkan, a formatter, a language server and an extension for VS Code.

### Added

- **GPUs** (docs/gpu.md): `orb.device("gpu")` computes on GPUs of every vendor through Vulkan, with nothing but the
  graphics driver. On chips where CPU and GPU share memory nothing is copied. `--gpu-report`, `SCEPTER_GPU`.
- **`scepter fmt`**: one style for `.sct` files, with `--check`.
- **`scepter lsp`** (docs/lsp.md): errors while typing, hover with tensor shapes, completion, rename, quick fixes and
  more, for every editor that speaks the Language Server Protocol.
- **An extension for VS Code**, `aaronmcgeo.scepter-lang` (editors/vscode/), for Windows x64 with the language server in it;
  settings for Neovim and Helix in docs/editors.md.
- `nn.CausalSelfAttention.extend` and `nn.attention_cache`: writing text costs one position per token.
- SIMD vectors: `vec[i32, 8]`, `vec[i64, 4]`, `fma`, comparisons and `select`, `& | ^`, `.max()`, `.min()` (DQ-66).
- `##` comments above a definition are its documentation, shown by editors.
- `python tasks.py bench-compare` races the last release against the working tree and fails when a row is more than 5%
  slower; bench/history.md keeps one set of results per release.

### Changed

- Attention, `LayerNorm`, linear layers with a bias and GELU are single operations on the CPU (docs/vizier.md). A small
  GPT trains and runs in about 0.6 of the time and two thirds of the memory of v0.3.0.
- `reshape` shows the same memory whenever that is possible, instead of copying.
- `orb.set_parameters` leaves every tensor on its device, so that it can move a model to the GPU.
- `with orb.step():` and gradient clipping wait for a GPU once, not once per tensor.

### Fixed

- A whole-number tensor and a whole number that is not known when compiling (`orb.arange(n) + at`) crashed the compiler.
  Present in v0.3.0.

### Known limits

- The fused operations are for the CPU only, GELU excepted. On laptops with an integrated GPU the CPU is usually faster.
- GPUs with memory of their own work, but slowly, and have not been tried.
- `grad` of a `grad` does not go through attention and matrix products (as before).
- More in KNOWN_ISSUES.md.

## [0.3.0] - 2026-12-22

Tensors, gradients and Orb, a library for neural networks, on the CPU.

### Added

- **Tensors** (docs/tensors.md): `Tensor[f32, B, 784]`, with shapes checked at compile time (E0417 to E0419)
  and sizes written `?` checked at run time (E0511).
- **`grad` and `value_and_grad`** (docs/grad.md): reverse-mode differentiation in the compiler, through
  loops, branches, structs and lists (E0420, E0421).
- **Orb** (docs/orb/): layers, losses, optimizers, data helpers and safetensors files.
- **Vizier** (docs/vizier.md), the optimizer as a crate of its own, fuses tensor operations;
  `--vizier-report` and `--no-fuse`.
- Demos in `examples/ai/`: two small networks and a GPT.
- `with orb.step():`, `from orb import nn`, `from std import math`.
- SIMD vectors: `vec[f32, 8]` and friends, `vec_load`, `vec_store`, `vec_fill`, `.sum()` (DQ-37).
- Bounds-check hoisting with aliasing proofs for loops over lists of numbers.
- `python tasks.py orb-test`, `bench-phase4` and `check --quick`.
- A logo (docs/brand.md).

### Changed

- Values are freed after their last use; functions that only read heap values do no counting.
- Reading other items of a list that a `par for` writes is E0415 (`out[i] = out[i - 1]` was accepted).
- Threads of the pool look for work briefly before they sleep.

### Fixed

- Memory: a value stored twice, or next to another moved value, at its last use could be freed too
  early (`[a, b, a]`, `P(q.name, q.xs)`). Present in v0.2.0.
- Memory: a struct or list could be freed between reading a value out of it for the last time and keeping
  that value.

### Not in this release

- GPUs: a Vulkan back end is planned for v0.4.0 (docs/gpu.md).

## [0.2.0] - 2026-12-22

Atom Economy memory, modules, a standard library, an LLVM back end and `par for`.

### Added

- **Modules** (DQ-36): `import a.b`, `from a.b import x, y`; E0306 to E0308.
- **Atom Economy memory** (DQ-31 to DQ-35, docs/memory-model.md): precise reference counting replaces
  the arena; every object is freed when its last reference goes. Layer 2 removes most count changes
  (borrowed parameters and reads, ownership transfer, in-place string append, empty-drop removal,
  drop specialization) and puts non-escaping structs on the stack. A size-class allocator with LIFO
  free lists reuses memory at once. Debug builds report leaks (exit 71).
- **Cycle collection**: synchronous trial deletion (Bacon-Rajan) for the object kinds the compiler
  finds can form cycles; acyclic programs pay nothing.
- **Standard library** (docs/stdlib/): `std.math`, `std.string`, `std.fmt`, `std.io`, `std.fs`,
  `std.time`, `std.random`, `std.env`; list methods (`pop`, `insert`, `remove`, `index`, `contains`,
  `sort`, `reverse`, `clear`, `extend`, `copy`); `dict[K, V]` and `set[T]` (DQ-45, E0507).
- **LLVM back end**: textual LLVM IR compiled by clang (no LLVM libraries), with C helpers generated
  from the C back end; the default when the C compiler is clang and `ld.lld` is installed. `--backend c|llvm`, `emit-llvm`.
  Release builds use LTO and the native CPU's features.
- **`par for`** (DQ-38): iterations of `range` loops run on a thread pool (`SCEPTER_THREADS`);
  reference counts are atomic while a loop runs. A compile-time race checker rejects bodies that
  write shared data or do I/O (E0415) and `return`/`break` of the loop (E0416).
- Tests: tests/memory (22), tests/stdlib (22), tests/par (12), RC fuzzing (tools/rc_fuzz.py), the
  C-vs-LLVM differential test (tools/backend_diff.py), sanitizer CI (ASan, LSan, UBSan).
- Benchmarks: nbody, spectral_norm, binary_trees, fannkuch, mandelbrot, word_freq (bench/, with C
  references); tools/atom_report.py and docs/atom-economy-report.md.

### Changed

- Exact float printing and parsing in the runtime (MinGW's printf and strtod were wrong in the last
  digit).
- `par for` bodies must be race-free (they used to run sequentially without checks).

### Fixed

- String concatenation read past its left operand; the free lists never reused memory; clang on
  Windows (target `x86_64-w64-windows-gnu`) never got the 64 MB stack; GCC `-march=native` release
  builds crashed on Windows; LLVM release builds on Windows ran without LTO and without inlining.

### Not done (see docs/phase3-report.md)

- SIMD `vec[f32, 8]` (moved to Phase 4); the benchmark target (geometric mean 1.41x C, not within
  10%); LLVM aliasing metadata and debug info; `map`/`filter`/`reduce`; f-strings.

## [0.1.0] - 2026-12-21

The Stage 0 compiler: Scepter v0 programs compile to native executables through C.

### Added

- `scepter`, a compiler written in Rust (`compiler/`): `run`, `build`, `check`, `emit-c`, with
  `--release`, `--unchecked`, `--cc`, `-o`, `--keep-c`, `--debug-lines`, `--verbose`, and the debug
  dumps `--dump-tokens`, `--dump-ast`, `--dump-types`, `--dump-sir`.
- Front end (lexer, Pratt parser, AST, diagnostics) whose output is byte-for-byte the Python
  prototype's; type checker with the same diagnostics and suggestions.
- SIR, a typed basic-block intermediate representation, with a validator and simple passes.
- C11 back end and a small C runtime (`runtime/`): checked arithmetic, Python-compatible float
  printing and `//`/`%`, lists, strings, structs, enums, `Option`, `Result`, recursive enums, an arena.
- Debug and release build modes (see docs/decisions.md for the safety policy), a content-hash build
  cache, C compiler detection (clang, gcc, zig cc).
- 75 conformance programs (`tests/conformance/`), a 348-program corpus from the prototype's tests,
  and differential testers that compare the compiler with the prototype (`tools/`).
- Benchmarks against hand-written C (`bench/`, results in `bench/RESULTS.md`).
- Docs: docs/compiler-architecture.md, docs/phase2-report.md.

### Changed (language, in the spec, the prototype and the compiler together)

- At most 20 syntax errors per file; nesting deeper than 100 levels is E0210.
- Calling a constant (`N(3)`) is E0409 (it used to pass the checker).
- `~x` on an unsigned type stays inside the type's width (`~5u8` is 250).

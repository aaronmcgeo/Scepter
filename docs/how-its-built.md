# How Scepter is built

Scepter is a solo project, and most of its code is written by an AI. This page says who does what, so that you can judge the result yourself.

## Who does what

**I (Aaron) design and decide.** What the language looks like, what is built next, what gets into a release and what does not. I set the goals and the limits of each phase, ask for changes, and nothing is committed or released without my okay.

**Claude Code implements.** The compiler, the runtime, the tests, the tools and most of the documentation are written by [Claude Code](https://claude.com/claude-code), the coding agent of Anthropic. Where I had left a detail open, it chose the default and wrote the reason down; those rows of the
[decision log](decisions.md) end with "autonomous default", and I can overrule each of them. Commits that it wrote say so, with a line `Co-Authored-By: Claude ...` at the end.

## Why you can check it

You do not have to believe either of us:

- **Decisions:** every choice, with its reason and its date, is in [decisions.md](decisions.md).
- **Tests:** they are in the repository, and [CI](https://github.com/aaronmcgeo/Scepter/actions) runs them for every push: most of them on Linux and Windows, those for language models, graphics processors and sanitizers on Linux only, the ones with Python also on macOS, with sanitizers and several C compilers. For the core of the language (as of v0.2) there is a second implementation in Python, the prototype: both have to give the same output, letter by letter.
- **Review:** since phase 6, each larger change is read by a second agent that did not write it and only looks for mistakes. What it finds gets a test that fails without the correction, where a test is possible. The [report of phase 6](phase6-report.md) says how much it was, and the worst of it. The reports also say what was not done.
- **Benchmarks:** the programs, the method and all results are in [bench/](../bench), also where Scepter is slower. Old numbers are never changed ([bench/history.md](../bench/history.md)).
- **What does not work** is in [KNOWN_ISSUES.md](../KNOWN_ISSUES.md).

## What that does not mean

- No other person has reviewed the whole compiler. Tests and a second agent find many mistakes, not all of them.
- It is young, and one person decides. Do not build something on it yet that must not break.

If you find a mistake, please [open an issue](https://github.com/aaronmcgeo/Scepter/issues): a small program that goes wrong is the best report there is.

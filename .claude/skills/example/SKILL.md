---
name: example
description: Draft or extend a Scepter sample program in examples/ with expected output, using only decided syntax. Use when a milestone needs sample programs, or Aaron says "write an example" or "add a sample".
---

# Example

1. Check which constructs the program needs. If any isn't decided yet, stop and say which
   design question must be answered first.
2. Write examples/NN_name.scep (NN = the number from Appendix 3 of PHASE1_PROMPT.md):
   - a header comment: what it shows, and the spec sections it uses
   - realistic code (no foo/bar), 10 to 40 lines, idiomatic for the spec as decided
   - `# expect:` lines for every expected output line; for error programs,
     `# expect error[E0xxx]` or `# expect runtime error[E05xx]`
3. Show it to Aaron. He approves or edits; the examples define the language.
4. If it can run, run it through tools/scep_test.py and report the result.

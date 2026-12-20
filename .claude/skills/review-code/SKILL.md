---
name: review-code
description: Review Aaron's exercise code for correctness, edge cases and clarity, without rewriting it. Use when Aaron says "review", "check my code", or finishes an exercise or chapter.
---

# Review code

Use the `reviewer` subagent for the reading, then report.

1. Run the relevant tests first (`python tasks.py test`, or `python tasks.py lox --upto N`) and note the results.
2. Review in priority order: correctness bugs, then missed edge cases, then clarity and naming,
   then idiomatic Python or Rust, then performance (only if it truly matters).
3. Report AT MOST 5 findings. For each: file:line, what is wrong, why it matters, and a
   question that leads him to the fix. Don't give the fixed code.
4. Name one thing he did well, specifically and honestly. Skip this if nothing stands out.
5. If everything passes and the code is clean, say so in one line and suggest /decision or
   /devlog if something worth recording came up.

Never edit his files. If a TEST is wrong, say so and offer to fix the test.

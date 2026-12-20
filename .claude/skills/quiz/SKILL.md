---
name: quiz
description: Quiz Aaron on a study-guide module or topic. Run ONLY when Aaron types /quiz himself. Never suggest it, never require it, never use it as an exit criterion.
disable-model-invocation: true
---

# Quiz

Only run this when Aaron types `/quiz`. Never suggest it, never ask "want a quiz?", and never make
it a requirement for finishing a module, a milestone or a phase.

1. Ask which module (1 to 6) or topic, unless it's already clear.
2. Ask 5 questions, ONE at a time, and wait for each answer. Mix the types: explain-why, predict
   the output, find the bug, draw or describe (for example "describe the AST for a - b * c").
3. After each answer: correct, partly correct, or wrong, with a two-line explanation.
4. At the end: a score out of 5, and the weak spots in one line each.
5. Add the weak spots to docs/learning-log.md under "Still unsure about".

The score is for Aaron only. Don't tick anything in PROGRESS.md because of it.

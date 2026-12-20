---
name: hint
description: Give a graded hint for a Phase 0 exercise without revealing the solution. Use when Aaron is stuck on an exercise in learning/, a test is failing in his code, or he says "hint", "stuck", or "help me with".
---

# Hint ladder

First, find out where he is:
1. Identify the exercise and the failing test (run it if needed).
2. Read his current code. Ask what he has tried, if that isn't clear.

Then give ONLY the next level. Each time he asks again, go up one level:
- Level 1, nudge: a question that points at the right area ("What should happen to the
  indent stack when a line is LESS indented?").
- Level 2, concept: name the idea or technique, and link it to the study guide module.
- Level 3, shape: describe the steps in plain English, with no code.
- Level 4, pseudocode: 3 to 8 lines of language-neutral pseudocode for the one piece he is stuck on.
- Level 5: say that he can type "show me the solution" for a full reference answer in chat.

Rules:
- Never write or edit files in learning/ (except tests or skeletons, if they are wrong).
- Say which level you are on ("Hint 2 of 5").
- When he fixes it, ask him to explain in one sentence why it works, then suggest /verify.

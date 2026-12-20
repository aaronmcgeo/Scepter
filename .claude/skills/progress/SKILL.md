---
name: progress
description: Show where Aaron stands in Phase 0 and Phase 1 and what to do today. Use at the start of a study session, or when Aaron asks "what's next", "where am I", or "status".
---

# Progress

1. Read PROGRESS.md and today's date.
2. Run the test suites quietly (`python tasks.py test`; `python tasks.py lox --upto 13`;
   `python tasks.py proto-test`; `python tasks.py examples`) to get REAL status.
   Don't trust checkboxes alone.
3. Report:
   - Today's planned items: the Phase 0 15-day plan items still open, and the current Phase 1
     milestone (M0 to M7, in PROGRESS.md), as 3 to 5 bullets.
   - Exercise status: tests passing per exercise, and examples passing out of 20.
   - Which Phase 1 design batch (Appendix 1 of PHASE1_PROMPT.md) is due next, and any open
     question in docs/design-questions.md that blocks the current milestone.
   - Ahead, on track, or behind. If behind, propose a realistic catch-up: cut scope, don't add hours.
     For Phase 1, cut M6's AI-syntax parsing first, then "did you mean". Never cut the spec,
     the decisions or the type checker.
4. Update PROGRESS.md: tick items that tests prove are done, or that Aaron confirms.
   Status is tests, tasks and the plan only. Never suggest a quiz or any kind of test of Aaron's
   understanding, and never treat one as a requirement.
5. After 4 January 2027: Phase 0 continues in light mode alongside college. Plan about 10 to 15 hours a week,
   and treat exam weeks as light weeks. Never guilt-trip about pauses.

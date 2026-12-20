---
name: spec
description: Update docs/syntax-spec-v0.md after a design decision, keeping the grammar, examples, keyword list, precedence table and error registry consistent. Use right after /decision, or when Aaron says "update the spec".
---

# Spec

1. Read the new decision and the current spec.
2. Update every affected part:
   - EBNF grammar (in a single code block, rule names in snake_case)
   - the construct's section: plain-English rule, at least one example, edge cases
   - keyword list, operator precedence table, indentation rules if touched
   - the "Errors" appendix if new errors are possible (code, title, one-line description)
3. Check that existing examples/ and tests still match the spec. List any that now conflict,
   and offer to update examples and tests (Claude may edit those; never core logic).
4. Show Aaron a short diff summary. Commit with message `docs(spec): <construct>` once he approves.

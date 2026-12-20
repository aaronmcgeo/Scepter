---
name: design
description: Present one Scepter language-design question with options, examples and trade-offs, so Aaron can decide. Use when a question from docs/design-questions.md is due, when Aaron asks "how should Scepter do X", or when a new design question comes up while coding.
---

# Design

1. Take ONE question (from docs/design-questions.md, or a new one, added to the queue first).
2. Explain in 2 to 3 lines why it matters for Scepter: readability, AI use, speed, Phase 2 compiler cost.
3. Give 2 to 4 options. For each:
   - the same small Scepter snippet written in that option's syntax
   - pros and cons, honestly
   - precedent: how Python, Rust, Mojo, Zig, Nim, Swift or Go do it, where relevant
   - the cost for the Phase 2 Rust compiler (parsing, type checking, codegen)
4. Check consistency with decisions already made (docs/decisions.md). Point out any conflict.
5. Give a recommendation, clearly labelled "My recommendation", with a one-line reason.
   Aaron may disagree; his choice wins.
6. Wait for his choice. Then run /decision, mark the question "decided" in
   docs/design-questions.md, and run /spec to update the spec.
7. If he wants to wait, mark it "deferred" with a reason and a target phase.

Rules: one question per message; no walls of text; never decide for him.

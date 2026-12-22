# Study note: `grad` (P4-M5)

**How it works.** For `y = f(x)` built from small steps, the chain rule multiplies the derivatives of the
steps. Going from the result back to the inputs needs one pass, however many inputs there are. micrograd
(learning/micrograd) records the steps while they run. Scepter reads them from the code and writes the
backward steps as code.

**Key ideas**

- *Adjoint*: for each value, how much the result changes when it changes. A value used twice gets the sum.
- *What to keep*: the rule for `a * b` needs `a` and `b`; the rule for `a + b` needs nothing.
- *Loops*: values made in a loop go on a list, and the way back takes them off in reverse order.
- *Shadows*: a struct can have two names, so its gradient is a second struct that follows it around.

**Three things to try**

1. Look at `fn grad0...` in `scepter run --dump-sir` for `x * x * x`. Find the forward and the backward half.
2. Change the rule of `sin` in `ad/rules.rs` on purpose and run `python tasks.py orb-test --quick`.
3. Compare `grad` of a function with an `if` with its derivative by hand, on both sides of the condition.

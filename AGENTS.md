# Code style

Priorities: readability, simplicity, maintainability. Biome (`biome.json`) checks formatting; review checks the other rules.

## Readability

1. **Separate steps with a blank line.** A guard clause, a computation and a result are separate paragraphs. Put a blank line before the final `return`, except in a block with a single statement.
2. **Name the result.** Assign a multi-line expression to a variable with a domain name, then return the variable.
3. **Keep ternaries short.** The condition is a variable or a call; the branches are simple values. Do not use a ternary after a multi-line expression.
4. **Use early return.** Remove unsuitable cases before the main scenario.
5. **Destructure a repeated path.** Instead of `run.output.a`, `run.output.b`, write `const { a, b } = run.output`.

## Simplicity

6. **Access data directly.** For the last N items, use `slice(-N)`; for the last item, use `at(-1)`. Do not compute an array of indexes to iterate over them.
7. **Do not nest callbacks deeper than one level.** Move a callback with several steps or with its own callback to a named function.
8. **Do not create abstractions for the future.** Extract a function or a constant for reuse or to name a non-obvious step. Do not add wrappers for future flexibility.

## Maintainability

9. **Name complex conditions.** For example, move a check for a finite positive number to `isPositiveNumber`.
10. **Name non-obvious literals.** A threshold, a window and a response code get a constant near their use.
11. **Explain the reason in a comment.** The code and the names must make the action clear.

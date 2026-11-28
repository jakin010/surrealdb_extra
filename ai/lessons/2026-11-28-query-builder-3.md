# Query builder 3 (F-003)

Five builder gaps from probes: document methods take an expression,
`Expr::group`, method calls, a `Statements` piece, and a build error for a
`RETURN` inside an `IF` used as a value. A Light feature: three tickets in
one worktree, one after another, then an adversarial review (four finders,
a skeptic each).

## Went wrong

- **A sealed-trait method leaked into users' compiler errors.** An
  `is_if` method on the private `Sealed` trait made rustc suggest it in
  "no method named `else_if`" and `condition` errors; the trybuild
  `.stderr` diffs showed it. A flag stored on the node replaced it. Next
  time: a new method on a trait the public types implement shows in
  "similar name" hints; read every `.stderr` diff, and keep such state off
  the trait.
- **An acceptance example contradicted a decision.** AC-4 said
  `name.uppercase()`, but D-10 escapes keyword method names and
  `uppercase` is a keyword. Next time: run each spec example through the
  spec's own rules before approval, as the "Every task" pitfall says.
- **Examples used keyword names by accident** (`m`, `session`): they
  render in backticks. Check names against the keyword list before
  writing expected SQL.
- **A plain `cargo` run in a new worktree built a second target folder**
  (768 MB). Every build in a worktree sets `CARGO_TARGET_DIR` to the main
  checkout's `target/`.

## Went right

- Probing every spec case on 4.0 before coding: all R-14/R-15 rules held,
  and the tests kept the probe results.
- One "whole value" mark consumed by the first expression rendered kept the
  per-row rule in one method (`Expr::render_whole_value`) used by every
  per-row clause.
- The review found an open record-id range receiver (`person:1...x()`)
  that no listed case covered.

## Next time

- For text-based grouping rules, probe the value types' text forms at both
  ends (leading `-`, trailing `..`), not only the start.

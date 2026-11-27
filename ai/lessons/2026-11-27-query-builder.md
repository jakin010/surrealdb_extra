# Query builder (F-001)

A SurrealQL query builder in `surrealdb_extra::query`: 28 tickets in eight
epics, built by ticket agents in one worktree, one commit per ticket, with a
review and fix pass after each epic.

## Went wrong

- **Spec examples broke the spec's own rules.** `->likes->post` and
  `OMIT password` use keywords that R-10 backticks; AC-11's full SELECT
  can't run on 4.0.1; R-16 rendered `a * (b / c)` flat, which changes the
  result under integer division. Agents found each one mid-build. Render
  every spec example through the spec's rules and run it on the database
  while writing the spec (pitfalls: "Probe the real system first").
- **Parallel tickets couldn't compile their own tests.** The session's
  prep step declared the modules but not the re-exports, and crate-private
  helpers carried `expect(dead_code)` until their first caller, so in each
  round the shared test binary failed until the integration step. Agents
  worked around it with throwaway copies of the worktree. The prep step
  now adds re-exports too (pitfalls: "Rounds of agents").
- **Parallel builders copied shared logic.** SELECT, UPDATE and DELETE
  each wrote their own index hint and EXPLAIN, CREATE and UPDATE their own
  SET rendering, and the test files their own helpers; reviews found the
  copies after they had drifted apart (append vs replace, different error
  names). Put every piece two parallel tickets need into the ticket before
  the round.
- **A fix agent committed a literal `F-001/T-xx` ticket line** when the
  fixes spanned several tickets. Name the ticket lines in the fix prompt.

## Went right

- **Each ticket probed the embedded database first** and kept the results
  as tests: the escaping rules, the clause combinations 4.0 rejects, the
  result slots of BEGIN and LET.
- **Rust as the oracle:** the arithmetic test computes each expression in
  Rust and expects the database to agree, which settled the parenthesis
  question (`3 * (7 / 2)` is 9, `3 * 7 / 2` is 10 on both).
- **Each review finding had a skeptic try to refute it** before the fix
  agent saw it; four review passes confirmed 31 findings and fixed them
  with tests.
- **A workflow per epic** kept the session's own context small, and a
  commit per ticket kept every step reviewable.

## Next time

- Check the spec's examples against its rules and the database before
  approval.
- In a parallel round, the session adds declarations, re-exports and the
  shared types first; tickets then only fill their own files.
- Collect the tickets' flags into one list for the human as the feature
  goes, not only at the end.

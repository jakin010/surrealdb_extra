# Query builder 2 (F-002)

Ten new statements (`UPSERT`, `INSERT`, `RELATE`, `RETURN`, `FOR`,
`BREAK`, `CONTINUE`, `SLEEP`, `LIVE SELECT`, `KILL`) and twelve builder gaps:
27 tickets in six epics, a foundation epic, then three parallel rounds of
ticket agents in one worktree, a review after each round, and a final
adversarial review (four reviewers, a skeptic per finding).

## Went wrong

- **The user, not a review, found a duplicate private trait.** T-04 added
  `TopLevelStatement` with its own `pub(crate) mod sealed` (a second
  `Sealed` trait and a forwarding blanket impl) beside `Statement`'s.
  Reviews looked for copied clause logic, not copied private modules and
  traits; T-27 removed it. A trait parallel to an existing one reuses the
  existing sealed trait (pitfalls: "Before writing a helper").
- **Copies again, despite the F-001 lesson.** Live copied Select's private
  `Projection` (T-15 said "copy nothing from select.rs"; the code was
  private, so the agent copied it instead of flagging it), and five new test
  files copied the run-a-query and read-a-record helpers. The final review
  moved `Projection` to `clause/` and the helpers to `embedded_db.rs`. The
  prep step before a round adds the test helpers too, and a ticket that needs
  another module's private code flags it (pitfalls: "Rounds of agents").
- **Inlining was tested on plain values only.** `inline_trusted_values`
  wrote `select:x`, `person:NaN` and `{ NaN: 1 }`, which 4.0 can't parse;
  the parity test had no keyword table, no `NaN`/`Infinity` key. Every value
  shape includes the odd names the escaping rules list (pitfalls: "List the
  cases").
- **Docs said what SurrealDB does without asking it.** "RELATE has no
  MERGE" (it has), "an UPSERT whose WHERE matches nothing creates the
  record" (not on an existing record id), "FOR gives NONE" (a RETURN in the
  body gives its value). The final review probed each and fixed them
  (pitfalls: "Docs").
- **Some forms R-30 asks to run were only checked as text:** `KILL $param`,
  `-=` and `+?=` in `ON DUPLICATE KEY UPDATE`; and R-5's trybuild guard
  covered For, Break, Return and Live, not Continue, Sleep or Kill.
- **LIVE notifications were tested for CREATE only.** The user asked for
  UPDATE and DELETE notifications (commit 9dc3aca). A streaming feature
  tests every action kind it can send (pitfalls: "List the cases").

## Went right

- **The statement folder (`query/statement/`, D-19) was decided mid-build**
  and done as one move ticket (T-27) between the foundation and the parallel
  rounds; the session rewrote the round tickets' `touches` to the new paths
  first, so no round ticket hit a move conflict.
- **Round agents in one worktree** saw `bin/check` fail on each other's
  half-done files every round. The rule "commit when only other tickets'
  files fail; the session runs `bin/check` after the round" worked: each
  round's review agent found the tree green.
- **A review after each round:** round 3's found a real `raw!` bug
  (temporaries in `{name:ident}` arguments, E0716); the later reviews found
  none.
- **Each ticket probed embedded 4.0 first** and kept the results as tests,
  as in F-001; the probe harness made the final review's skeptics fast.

## Next time

- Before a round, add every shared type, private helper and test helper the
  round's tickets will need; a ticket that still needs private code flags it.
- Review for duplicated private modules and traits, not only clause logic.
- Probe every behaviour a doc states about the database.
- For a stream or callback, test each event kind, and the "stop" path in
  every form (here `KILL` of a uuid and of a parameter).

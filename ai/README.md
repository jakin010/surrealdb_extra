# Lessons for AI agents

What earlier tasks taught, so the next one doesn't repeat it. Design belongs in
`docs/`; this folder holds only what the code and docs don't show.

| File | What |
|---|---|
| [pitfalls.md](pitfalls.md) | What applies to every task, then tool and environment traps |
| [lessons/2026-11-27-query-builder.md](lessons/2026-11-27-query-builder.md) | F-001 query builder: spec examples vs rules, parallel rounds in one worktree |
| [lessons/2026-11-28-query-builder-2.md](lessons/2026-11-28-query-builder-2.md) | F-002 query builder 2: copies of private traits and helpers, docs vs database, a mid-build folder move |
| [lessons/2026-11-28-query-builder-3.md](lessons/2026-11-28-query-builder-3.md) | F-003 query builder 3: sealed-trait methods in compiler hints, spec examples vs decisions, keyword names in examples |

## Adding a lesson

Only for a major task or a big mistake; small fixes and routine changes get
none.

- One file per task in `lessons/`, named `YYYY-MM-DD-topic.md`, with
  **Went wrong**, **Went right** and **Next time**, and a row in the table
  above.
- Each point says what happened, why, and what to do instead. Keep it short.
- What applies beyond one task goes in `pitfalls.md` instead: a tool trap in
  its tool section, a way of working in "Every task". The lesson keeps what
  happened and points there.
- Keep "Every task" short: merge a new point into an existing one when it
  is the same advice.
- Delete a lesson when the code or docs make it obsolete.

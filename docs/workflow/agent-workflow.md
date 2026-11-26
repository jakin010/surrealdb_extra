> **Where to find things.** The spec is `__features/F-xxx-<name>/spec.md`,
> and the folder structure is in `docs/workflow/project-context.md`. Each feature's
> folder holds its `PLAN.md`, epics and tickets. Ticket frontmatter has
> `feature: F-xxx`, and spec IDs carry the feature prefix (`F-002/R-3`).
> `__features/` is local: git ignores it, and it lives only in the main
> checkout (`CLAUDE.md`, Feature workflow).

This project is built by AI agents using a file-based ticket system. There's no external tracker: tickets are markdown files in the feature's folder, and they stay on this machine. Agents follow these rules exactly unless the human says otherwise.

### Roles
- **Feature session:** one session per feature. It plans the feature (spec, then tickets), then works through the tickets, alone or with subagents. It owns its feature's folder; no other session edits it.
- **Ticket agent:** a subagent of the feature session that does one ticket and keeps the ticket file up to date. The session can also do a ticket itself.
- **Human:** approves the spec and the plan, reviews the feature branch, commits, resolves blockers, and decides on spec changes.

### Ground rules
- The spec is the source of truth. Never invent requirements, behaviour, or decisions that aren't in it.
- Agents never edit an approved spec. If something needs to change, flag it for the human (see Blockers and spec issues).
- Every ticket traces back to spec IDs: requirements (R-x), edge cases (E-x), and acceptance criteria (AC-x).
- All files go where the spec's folder structure says. If a file doesn't fit, flag it rather than inventing a new location.
- Code changes go in the feature's worktree. The ticket files stay in the main checkout's `__features/`.

### Ticket files
```
__features/F-001-<name>/
  spec.md
  PLAN.md
  EPIC-01-<step-name>/
    epic.md
    T-01-<short-name>.md
    T-02-<short-name>.md
  EPIC-02-<step-name>/
    ...
```
- Each epic is exactly one step from the spec's implementation guide: Step 1 → EPIC-01.
- Epic and ticket IDs are numbered per feature (EPIC-01, T-01, T-02, …), so sessions planning at the same time can't collide. Elsewhere, write them with the feature prefix: `F-001/T-02`. Never reuse or renumber an ID. To drop a ticket, set `status: cancelled`.
- Names use lowercase-with-hyphens.

### Planning phase
Planning writes only `PLAN.md`, the epics and the tickets. It changes no code, tests or config.

1. Read the entire spec.
2. Create one epic per implementation step, using that step's Depends on, Touches, and Can run in parallel with values.
3. Split each epic into tickets. Each ticket must be:
   - **Small:** finishable by one agent without losing context
   - **Self-contained:** a ticket agent only needs the ticket and the spec IDs it references
   - **Traceable:** lists the R-, E-, and AC- IDs it covers
   - **Testable:** has concrete acceptance criteria taken from the spec
   - **Explicit:** lists its dependencies and the files it will touch
4. Check coverage. Together, the tickets must cover every R- and E- ID that the epic's step covers.
5. If a ticket depends on a `[NEEDS INPUT]` item or an open question, create it with `status: blocked` and name the item.
6. Write `PLAN.md` with:
   - the spec version the plan is based on
   - the epics and their ticket order
   - which tickets can run in parallel (no overlap in `touches`, no dependency between them)
   - a coverage table mapping spec IDs to tickets
   - overlaps with other features (see `feature-workflow.md`, Step 5)
   - open questions
7. Stop and wait for the human to approve the plan. Don't start implementation.

### Epic format (`epic.md`)
```md
---
id: EPIC-01
feature: F-001
title: <step name>
step: 1
status: todo          # todo | in_progress | done
depends_on: []        # other epics
---
## Goal
<from the step's "What to do">

## Covers
R-1, R-2, E-1

## Tickets
- T-01 <title>
- T-02 <title>

## Done when
<from the step's "Done when", with AC-x IDs>
```

### Ticket format
```md
---
id: T-02
feature: F-001
title: <short title>
epic: EPIC-01
status: todo          # todo | in_progress | done | blocked | cancelled
covers: [R-4, E-2]
acceptance: [AC-3]
depends_on: [T-01]
touches: [src/<module>/..., ...]
---
## Goal
One or two sentences.

## Spec context
The relevant R-, E-, and D- items, quoted or summarised, so the ticket agent doesn't need the whole spec.

## Acceptance criteria
- [ ] <specific, checkable criterion from the spec>
- [ ] Tests written and passing

## Out of scope
- <things this ticket deliberately doesn't do>

## Progress log
<!-- one line per meaningful step -->

## Notes for later tickets
<!-- decisions, interfaces, or gotchas other tickets need -->

## Flags for the human
<!-- spec gaps, contradictions, or decisions that need to be recorded in the spec -->
```

### Working the tickets (feature session)
1. Set the feature to `In progress` in `__features/README.md`.
2. **Ready tickets** are `todo` with every `depends_on` ticket `done`.
3. Pick a round of ready tickets whose `touches` lists don't overlap. Run one alone, or give each to a ticket agent in parallel. Tell each agent the ticket file's absolute path and the worktree it works in.
4. When a round ends, run `bin/check --fast` in the worktree. Every agent builds the same worktree, so a failure may come from any ticket of the round: find which, and fix it before the next round.
5. Repeat until no ticket is `todo`. An epic is `done` when all its tickets are done and its "Done when" check passes.
6. Then follow `feature-workflow.md`, Step 6.

Set a ticket's `status` yourself as you hand it out and get it back; ticket agents don't pick tickets.

### Ticket agent workflow
- Set `status: in_progress` before writing code.
- Stay within the ticket's scope and its `touches` list. If you need to touch other files, explain why in the progress log, and don't touch files another ticket of the round lists.
- After each meaningful step, add one line to the progress log saying what's done and what's next.
- **Finishing:**
  1. Tick every acceptance criterion and make sure the tests that cover the change pass.
  2. Fill in "Notes for later tickets" and "Flags for the human".
  3. Set `status: done`.
  4. Stop. One ticket per agent.

### Blockers and spec issues
- If you can't continue (missing information, a broken dependency, or something the spec doesn't cover), set `status: blocked`, explain why in the progress log, and stop. Don't guess.
- If you had to make a choice the spec doesn't cover, describe it under "Flags for the human" so they can record it as a decision (D-x) in the spec.
- If the spec version changes, the feature session updates the affected tickets and `PLAN.md`.

### Resuming a feature
A new session for a feature that's `In progress` takes it over:
1. Work in the feature's worktree (`git worktree list`, branch `feature/<name>`).
2. Read `PLAN.md` and the tickets. A ticket left `in_progress` was interrupted: read its progress log and the worktree's diff, then continue it, or reset it to `todo` and undo its changes if they're unclear.
3. Continue with Working the tickets.

### Status reference
| Status | Meaning |
|---|---|
| `todo` | Not started; may still be waiting on dependencies |
| `in_progress` | Being worked on, or interrupted (see Resuming a feature) |
| `done` | Acceptance criteria met and tests pass |
| `blocked` | Can't continue; see the progress log |
| `cancelled` | No longer needed |

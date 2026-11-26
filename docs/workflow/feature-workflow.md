# Feature workflow: planning new features in a project without a spec

**Who this is for:** an AI coding agent (for example Claude Code) working inside an existing repo that has no spec. New features are requested one at a time, and each one is planned as a small **feature spec**, then broken into tickets.

**How to start it:** put this file and `agent-workflow.md` in `docs/workflow/`.
- **First time:** say *"Follow feature-workflow.md: do the one-time setup."*
- **For each new feature:** say *"Follow feature-workflow.md: new feature request: <describe the feature>."*

---

## 1. Rules

- **Don't guess.** If a request is unclear, or you'd have to choose behaviour the human didn't describe, ask. Write `[NEEDS INPUT: ...]` for anything still unanswered.
- **Ask focused questions.** Ask at most 5 at a time, numbered. Give suggestions as options for the human to accept or reject: "Would you like ...?"
- **Plan, don't build.** During setup and planning, don't change any code, tests, or config.
- **Stop at every checkpoint** (✋) and wait for approval.
- **Only the human approves.** A feature spec becomes `Approved` (v1.0) only when the human says so.

---

## 2. Folder structure

```
project-root/
├── CLAUDE.md                       # entry point every agent reads first
├── docs/
│   ├── workflow/project-context.md         # what the project is, structure, conventions, commands
│   ├── workflow/feature-workflow.md        # this file
│   └── workflow/agent-workflow.md        # the ticket protocol
├── __features/                     # local: ignored by git, only in the main checkout
│   ├── README.md                   # index of all features and their status
│   ├── F-001-<feature-name>/       # everything for one feature
│   │   ├── spec.md                 # the feature spec
│   │   ├── PLAN.md                 # plan, ticket order, coverage table
│   │   ├── EPIC-01-<step-name>/    # one folder per implementation step
│   │   │   ├── epic.md
│   │   │   ├── T-01-<short-name>.md
│   │   │   └── T-02-<short-name>.md
│   │   └── EPIC-02-<step-name>/
│   │       └── ...
│   └── F-002-<feature-name>/
│       └── ...
└── <existing code, tests, config>
```

One session does one feature: it plans it, then builds it in its own git worktree on branch `feature/<name>`. Its spec, plan and tickets stay in the main checkout's `__features/`, where every session can see them. `CLAUDE.md` (Feature workflow) has the rules that keep sessions apart.

**Naming and numbering:**
- Folder and file names use lowercase-with-hyphens, except the IDs and the files `CLAUDE.md`, `PLAN.md`, and `README.md`.
- **Feature IDs** (F-001) are global and sequential across the whole project. **Epic and ticket IDs** (EPIC-01, T-01) are numbered per feature. No ID is ever reused or renumbered.
- **Requirement, edge case, acceptance criterion and ticket IDs** (R-x, E-x, AC-x, T-x) restart in each feature. Elsewhere, always write them with the feature prefix: `F-002/R-3`, `F-002/T-01`.

If the repo already has a docs folder under another name, ask the human whether to use it, and record the answer in `project-context.md`.

---

## 3. One-time setup

Only do this if `docs/workflow/project-context.md` doesn't exist yet.

1. Survey the repo:
   - README and existing docs
   - folder layout
   - tech stack and dependencies
   - how to install, build, run, test, and lint
   - code style and naming that's actually used
   - branch and commit conventions
   - the recent `git log`
2. Run the tests (read-only) and note what passes and what fails.
3. Draft `docs/workflow/project-context.md` using the template in section 6. Describe only what's actually there. If the code is inconsistent, describe the variations and ask which pattern new work should follow.

✋ **Checkpoint S:** show the human the draft and any questions. Wait for approval.

4. Create:
   - `docs/workflow/project-context.md`
   - `docs/workflow/agent-workflow.md` (a copy, without changes)
   - `__features/README.md`
   - the Feature workflow section in `CLAUDE.md` only if it has none (template in section 8; keep the file's other content). This project's `CLAUDE.md` already has one, tailored to it: leave it as it is.

---

## 4. Per-feature process

### Step 1: Intake
1. Give the feature the next free F-ID and a short name, and create `__features/F-xxx-<name>/spec.md`, and add a row to `__features/README.md` with status `Draft`. Add the row right away, so another session doesn't take the same ID.
2. Restate the request in 2–3 sentences and ask the human to confirm or correct it.
3. Ask the human which size this is:
   - **Full:** several steps, new behaviour, or affects several areas. Use the whole process.
   - **Light:** small and contained (roughly 1–3 tickets). Use the light feature spec (section 7), and do Steps 2–4 in a single checkpoint.

### Step 2: The "what": behaviour and requirements
Ask about whatever's missing:
- the goal and who it's for
- the expected behaviour
- what's in and out of scope
- limits
- what should happen when things go wrong

Then draft these sections of the feature spec:
- Description and Goal
- Requirements
- Scope
- Edge cases
- Acceptance criteria

Use only information the human gave or confirmed. If the human uses vague words ("fast", "simple"), ask for measurable terms.

✋ **Checkpoint A:** show the human the draft and list every `[NEEDS INPUT]` and every interpretation you made.

### Step 3: The "how": impact on the existing code
Investigate the codebase. Don't change it.
- **Affected areas:** which modules, files, data models, APIs, and UI the feature touches
- **Existing behaviour that changes:** anything current users or other code depend on
- **Related tests:** existing tests that cover the affected areas
- **Risks:** regressions, migrations, performance, security
- **Solution overview:** propose an approach that fits the existing architecture and conventions. Where there's a real choice, present options rather than picking one.

✋ **Checkpoint B:** show the human the impact analysis and the proposed solution. Record each choice the human makes as a decision (D-x), and ask for the reason if they didn't give one.

### Step 4: Implementation guide
Propose steps. Each step becomes one epic, and each step should split into roughly 2–8 tickets. Use this format:

- **Step N: [Name]**
  - What to do: concrete actions
  - Where: folders, following `project-context.md`
  - Touches: folders or files this step creates or changes
  - Covers: R-x and E-x IDs
  - Depends on: earlier steps, if any
  - Can run in parallel with: other steps whose Touches don't overlap, or "None"
  - Done when: a checkable result, linked to AC-x IDs

Rules for the steps:
- Together, the steps must cover every MUST requirement.
- The last step always includes **updating `project-context.md`** if the feature changes the structure, conventions, or commands.
- The acceptance criteria always include **"existing tests still pass."**

Before showing the plan, run the review in section 5.

✋ **Checkpoint C:** show the human the steps and the review findings. When the human approves the feature spec, set it to `Approved | v1.0` and update `__features/README.md`.

### Step 5: Planning
Follow the **Planning phase** in `docs/workflow/agent-workflow.md` to write `PLAN.md`, the epics, and the tickets in `__features/F-xxx-<name>/`.
- Each ticket has `feature: F-xxx` in its frontmatter.
- Its `covers` and `acceptance` lists use prefixed IDs (`F-002/R-3`).
- **Check other features:** compare `touches` against the tickets of every other feature in `__features/` that are `todo` or `in_progress`. Those features are built on other branches, so an overlap means a merge conflict later: list it in `PLAN.md` for the human, with the feature and ticket it overlaps.

✋ **Checkpoint D:** show the human `PLAN.md`. Stop. Worker agents start only after the human approves it.

### Step 6: Build and close
1. The feature session works the tickets as `docs/workflow/agent-workflow.md` describes, in the feature's worktree.
2. When all epics are `done`, check every AC in the feature spec, run `bin/check` in the worktree, and set the feature to `Review` in `__features/README.md`. Tell the human which branch and worktree hold it.
3. The human reviews, commits and merges the branch, then sets the feature to `Done`. Its folder in `__features/` stays as a local record until the human removes it.

### Changing a feature after approval
- Never edit an approved feature spec quietly. Raise the version (v1.1, or v2.0 for big changes), set the status back to `Draft`, and add a change log entry.
- Then run Checkpoint C again.
- After that, the feature session updates the affected tickets and `PLAN.md`. Tickets that are no longer needed become `cancelled`.

---

## 5. Review before Checkpoint C

Check the feature spec and report findings in this table. Don't fix anything until the human approves.

| # | Type (Bloat / Inconsistency / Wrong info) | Location | Problem | Suggested fix |
|---|---|---|---|---|

Check for:
- requirements that duplicate each other or contradict the goal or scope
- requirements with no acceptance criteria
- acceptance criteria that point to missing IDs
- edge cases with no defined behaviour
- steps that skip MUST requirements, are in the wrong order, or put files outside the conventions in `project-context.md`
- steps marked as parallel whose Touches overlap
- conflicts with other features that are `Approved` or `In progress`
- claims about the code that you didn't verify
- outdated technical claims

---

## 6. Template for `docs/workflow/project-context.md`

```md
# Project context
Last updated: YYYY-MM-DD

## What this project is
2–4 sentences: what it does and who uses it.

## Tech stack
Languages, frameworks, key libraries (with versions), database, hosting.

## Folder structure
<tree with a comment after each folder>
Where new files go: <one line per file type>

## Conventions
- Naming: ...
- Code style: ...
- Tests: where they live, how they're named
- Branches and commits: ...

## Commands
- Install: `...`
- Run: `...`
- Test: `...`
- Lint: `...`

## Known issues
Failing tests, tech debt, or areas to handle with care.

## Glossary
- **Term**: definition
```

---

## 7. Templates for feature specs

### Full feature spec (`__features/F-xxx-<name>/spec.md`)
```md
# F-xxx: <Feature name>
Status: Draft | Version: v0.1 | Last updated: YYYY-MM-DD
Requested by: <name> | Size: Full

## 1. Description
2–4 sentences: what it is, who it's for, and what problem it solves.

## 2. Goal
The single measurable outcome.

## 3. Requirements
- R-1: The system MUST ...
- R-2: The system SHOULD ...

## 4. Scope
- In scope: ...
- Out of scope: ...

## 5. Impact on existing code
- Affected areas: ...
- Existing behaviour that changes: ...
- Related tests: ...

## 6. Solution overview
The approach, and how it fits the existing architecture.

## 7. Decisions
- **D-1: [Title]** (date)
  - Chosen: ...
  - Alternatives considered: ...
  - Reason: ...
  - Affects: ...

## 8. Edge cases & error handling
- **E-1: [Situation]**
  - Expected behaviour: ...
  - User impact or message: ...
  - Related requirements: R-x

## 9. Implementation guide
<steps in the format from Step 4>

## 10. Acceptance criteria
- AC-1 → R-1: ...
- AC-n: Existing tests still pass

## 11. Risks
- <risk> | Impact: High / Med / Low | Mitigation: ...

## 12. Open questions
Every [NEEDS INPUT] item.

## 13. Change log
- v0.1 (YYYY-MM-DD): created
```

### Light feature spec
```md
# F-xxx: <Feature name>
Status: Draft | Version: v0.1 | Last updated: YYYY-MM-DD
Requested by: <name> | Size: Light

## Goal
...

## Requirements
- R-1: ...

## Impact on existing code
Affected files and modules, and existing behaviour that changes.

## Edge cases
- E-1: <situation>. Expected behaviour: ...

## Implementation guide
One step, in the format from Step 4.

## Acceptance criteria
- AC-1 → R-1: ...
- AC-2: Existing tests still pass

## Open questions

## Change log
- v0.1 (YYYY-MM-DD): created
```

### `__features/README.md`
```md
# Features
| ID | Name | Size | Status | Folder |
|---|---|---|---|---|
| F-001 | Dark mode | Full | In progress | F-001-dark-mode/ |
```
Status values: `Draft` → `Approved` → `In progress` → `Review` → `Done` (or `Cancelled`).

---

## 8. Template for the Feature workflow section of `CLAUDE.md`

```md
## Feature workflow

This project has no overall spec. Each feature is planned as its own feature spec
and built ticket by ticket. One session does one feature.

- To **plan a new feature**, follow `docs/workflow/feature-workflow.md`.
- To **work on tickets**, follow `docs/workflow/agent-workflow.md`.
- Always read `docs/workflow/project-context.md` first. It has the structure, conventions, and commands.

In this project:
- "The spec" means `__features/F-xxx-<name>/spec.md` of the feature the ticket's `feature:` field names.
- "The spec's folder structure" means the Folder structure section of `docs/workflow/project-context.md`.
- "The spec's implementation guide" means section 9 (or the Implementation guide section) of that feature spec.
- `__features/` is ignored by git and lives only in the main checkout. Each feature's folder holds its spec, `PLAN.md` and tickets.
- Each feature is built in its own git worktree on branch `feature/<name>`. A session writes only its own feature's folder and its row in `__features/README.md`.
- Spec IDs are written with the feature prefix: `F-002/R-3`.

Commands:
- Test: `<command>`
- Lint: `<command>`

Never edit an approved feature spec or `project-context.md` unless a ticket tells you to.
Raise anything that needs changing under "Flags for the human" in your ticket.
```

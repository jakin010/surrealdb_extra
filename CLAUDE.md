# surrealdb_extra

A Rust library for SurrealDB, built on `surrealdb-types`: the `Table` trait with
`#[derive(Table)]`, and `#[derive(SurrealValueRepr)]` for fieldless enums
stored as integers. A Cargo workspace (edition 2024) of four crates:

- `surrealdb_extra`: the published crate; features `table` (default) and
  `repr`.
- `surrealdb_extra_derive`: the proc-macro crate behind both derives.
- `surrealdb_extra_tests`: runtime tests against embedded SurrealDB
  (`kv-mem`) and the trybuild UI tests.
- `surrealdb_extra_tests_renamed`, in `surrealdb_extra_tests/renamed/`:
  checks the derives find the crate when it is a renamed dependency. It is
  its own crate because a crate names each dependency once, and the main
  tests crate uses the normal name.

## Where things are

- **What the crate offers:** [README.md](README.md). `crates-io.md` is a copy
  of it for crates.io, and `bin/check` fails while the two differ. Each
  crate's `README.md` and `crates-io.md` are symlinks to these two (crates.io
  shows `<crate>/crates-io.md`; the doctests compile
  `surrealdb_extra/README.md`): edit the root files, never replace a link.
- **Docs:** [docs/README.md](docs/README.md) indexes them, by reader.
- **The check script:** `bin/check` (`bin/check --help`).
- **Planning and building features:** `docs/workflow/`.
- **Lessons from earlier tasks:** `ai/`.

## Working rules

- **Commit when a piece of work is done** and `bin/check` passes: one commit
  per logical change, never on `main` (branch first), and never push or merge
  unless the user asks.
- **Plan first** for anything bigger than a small fix, and let the user approve
  the plan. A small fix is one change in one place with one right answer: a
  typo, a wrong constant, a bug inside one function. A new attribute, a new
  feature flag, a change across files or crates, or anything with a design
  choice needs a plan.
- **Don't touch what you weren't asked to change**, including files with
  unrelated diffs.
- **Tokens are limited.** Before sizing work, look at how much of the usage
  limits is left. Do the work yourself when a few tool calls do it. Use
  agents only for work that needs them, a handful at most, never dozens.
- **No secrets in logs.** A message, struct or record that carries a secret
  or personal data is redacted wherever it can be printed or logged.

## Feature workflow

The project has no overall spec. A new feature is planned as its own
feature spec and built ticket by ticket. One session does one feature, from
planning to its last ticket, and several sessions can work side by side.

- **To plan a feature,** follow
  [docs/workflow/feature-workflow.md](docs/workflow/feature-workflow.md). Read
  [docs/workflow/project-context.md](docs/workflow/project-context.md) first;
  until the one-time setup in that workflow has run, it doesn't exist.
- **To work on tickets,** follow
  [docs/workflow/agent-workflow.md](docs/workflow/agent-workflow.md).
- **Features live in `__features/`,** one folder per feature
  (`__features/F-001-<name>/`) holding its `spec.md`, `PLAN.md` and tickets,
  and an index in `__features/README.md`. Git ignores the folder (`__*`), so
  it exists only in the main checkout, the first entry of
  `git worktree list`. A session in another worktree reads and writes it
  there, by absolute path.

How sessions stay out of each other's way:

- **Code goes in the feature's worktree.** A session that builds a feature
  works in its own git worktree on branch `feature/<name>`: the one it
  started in, or `git worktree add .claude/worktrees/<name> -b feature/<name>`
  in the main checkout, where git ignores it; never in `../`. It never edits
  another worktree. At most one feature is built in the main checkout itself.
- **A session writes only its own feature:** its folder in `__features/`
  and its row in the index. It reads other features' folders only to find
  overlapping work.
- **A new feature takes the next free F-ID** in the index and adds its row
  right away, so two sessions don't take the same ID.
- **Inside a session, subagents may work tickets in parallel,** as
  `docs/workflow/agent-workflow.md` describes. Tickets have no claims: only the
  feature's session works on them.

In the two workflow files:

- "The spec" is `__features/F-xxx-<name>/spec.md` of the feature the
  ticket's `feature:` field names.
- "The spec's folder structure" is the Folder structure section of
  `docs/workflow/project-context.md`.
- "The spec's implementation guide" is the Implementation guide section of
  that feature spec.
- Spec IDs carry the feature prefix: `F-002/R-3`.

This file wins where it and the workflow files disagree:

- **Agents commit.** Where a workflow file says the human commits, the
  feature's session commits each finished ticket on the feature branch; the
  human still reviews and merges the branch.
- **An approved feature spec or `project-context.md` changes only when a
  ticket says so.** Anything else that needs changing goes under "Flags for
  the human" in the ticket.

## Coding style

- **Formatting:** `rustfmt.toml` (edition 2024). Every file is formatted, and
  `bin/check` fails on one that isn't. Format only the files you touched
  (`rustfmt --edition 2024 <file>`); never `cargo fmt` the whole workspace.
- **Comments:** few. Comment only what the code can't say: a non-obvious
  reason, an invariant, a platform gotcha. Self-explanatory functions get no
  `///` doc; there is no `missing_docs` lint. Public items of the published
  crates keep their docs: they are the docs.rs pages.
- **Docs and messages:** plain, short sentences; say what is true, not what
  was changed. Error messages name the thing that's wrong
  (``unknown attribute `nmae`, expected `name` or `crate` ``, not "invalid
  attribute").
- **Lints:** the workspace lints in `Cargo.toml` and `clippy.toml` apply (no
  `unwrap`, `todo!` or `dbg!` in production code; `unreachable_pub`). A
  `#[test]` function may unwrap; a test helper outside one still warns. No
  leftover debug prints or panics on expected failures.
- **Errors:** the derives report every problem as a `syn::Error` with the
  span of the offending tokens, never a panic. At runtime, generated code
  returns the `surrealdb-types` error types.
- **Names:** clear words over abbreviations. Identifiers that derive-generated
  code introduces use a `__` prefix, and generated code names every path in
  full (`::core::result::Result`), so it doesn't clash with the user's items.
- **Rust guidelines:** for what this file doesn't settle (API design,
  conversions, error handling, naming), follow the `rust-skills` skill. This
  file wins where the two disagree.
- **SurrealDB and SurrealQL:** use the `surrealql*`, `surrealdb-vector` and
  `surrealdb-docs` skills instead of memory for syntax, built-in functions
  and current docs.

## Where code goes

All code sits in a logical place: on the type it is about, in a file named
after that type, in a module named after the concept. This holds for the
code you write or change. Existing code that breaks it moves only when the
user asks.

**Functions belong to their type.**

- **A function that works on a type is a method** in an `impl` block of that
  type, never a free function that takes it as an argument:
  `config.message(email)`, not `message(config, email)`.
- **A function that creates a type is a constructor on it,** also when it
  takes only primitives: `new` or `from_x` for several inputs or an input
  whose meaning needs a name, `From` or `TryFrom` for one input that is the
  obvious source, `FromStr` for text a person or a file wrote.
- **A type's `impl` blocks live in the type's file.** Its constructors and
  conversions always do, and so do its trait implementations, for this
  crate's traits too.
- **A large `impl` may be split** into `impl` blocks in sibling files named
  after what each part does (`config/config.rs`, `config/edit.rs`,
  `config/validate.rs`), in the type's module. A small `impl` stays in one
  piece, and a part never sits in another module.
- **A file holds one inherent `impl` block per type.** A second block is only
  for what one block can't hold: other generic bounds or a `#[cfg]`.
- **An `impl` that needs another module's private parts** may sit in that
  module, in a file named after the type, never in a file named after
  something else (`mod.rs`, `db.rs`).
- **Free functions are the exception:** a function that isn't really about
  any type, such as one from primitives to primitives, or a proc-macro entry
  point.
- **Before writing a helper, ask: is this the only place that needs it?**
  Grep for a copy first, and think of the callers that are likely to come.

  | The helper is about | Only this place needs it | Others need it, now or likely soon |
  |---|---|---|
  | a type of this module | private, next to its one caller | on the type, in the type's file |
  | a type of another module or crate | an extension trait in this crate's `ext/`, in a file named after the type | the module or crate that defines the type |
  | a type of an external library (`syn`, `surrealdb-types`) or `std` | on our own type that holds the value, or `ext/` | the same |
  | tests only | the test module | `surrealdb_extra_tests` |

  A helper that moves replaces every copy. A crate re-exports only its own
  items, except the deliberate `surrealdb_extra::types` re-export; no
  `pub use` forwards a moved helper.

**Files and modules follow the types.**

- **Related types form a module:** a folder named after the concept they
  share. They are related when they are used together, change together, or
  one appears in the other's signatures. `utils`, `helpers` and `common`
  name nothing.
- **Inside it, one file per main type,** named after it. Two unrelated types
  never share a file.
- **What belongs to a type stays in its file:** its methods, its conversions,
  and a small type that exists only for it, such as its error enum.
- **`mod.rs` and `lib.rs` declare and re-export,** so a caller's path doesn't
  depend on the layout. They hold no logic, apart from the proc-macro entry
  points, which Rust requires in the derive crate's `lib.rs`.
- **No folder for one file.** A type without relatives is a plain file.
- **Data types live in a `dto/` folder, never a `dto.rs` file,** one file per
  type, re-exported by the folder's `mod.rs`. A DTO carries data; once it
  gains behaviour beyond a conversion or a small accessor it moves to its
  own file.
- **No file outside these patterns without asking.** Before adding a file
  or folder, check that a rule here places it. If none does, ask the user and
  propose a place. An agent that needs such a file stops and reports instead
  of creating it.

**Existing code that predates these rules** (new code follows the rules; this
stays until the user asks to move it):

- `surrealdb_extra_derive/src/common/` holds the crate-path helper both
  derives use, and the attribute helper only the Table derive uses.
- The Table derive's expansion is in `surrealdb_extra_derive/src/lib.rs`
  (`fn table`), not in `src/table/`, which holds only its name helpers.
- Several `mod.rs` files hold logic: `surrealdb_extra/src/{table,repr}/mod.rs`
  and `surrealdb_extra_derive/src/repr/mod.rs`.

**A derive's shape.** Each derive is a feature of both crates, with the same
name (`table`, `repr`):

`repr` has this shape; `table` predates it (see above), and a new derive
follows it:

- `surrealdb_extra/src/<feature>/`: the trait or runtime support and the
  module docs, re-exporting the derive.
- `surrealdb_extra_derive/src/<feature>/`: the expansion, returning
  `syn::Result<TokenStream>`; the `#[proc_macro_derive]` entry point in
  `lib.rs` only parses and calls it.
- Generated code reaches this crate through the crate path the shared
  crate-path helper finds (renamed dependencies, `crate = "..."`), never a
  hard-coded `::surrealdb_extra`.

## Tests

- Unit tests are a module's `tests` submodule. Tests that need the derives
  expanded live in `surrealdb_extra_tests/tests/`: the `repr` tests in
  `repr/`, the older Table tests at the top of `lib.rs` (a new Table test
  goes in a `table/` folder). Renamed-dependency checks are in
  `surrealdb_extra_tests/renamed/`.
- Doctests compile the README examples and the docs on public items; a docs
  change keeps them passing.
- Test names are sentences that say what holds.
- No test needs an external service: database tests run embedded SurrealDB
  (`kv-mem`), each on its own fresh instance.
- Derive error messages are covered by trybuild UI tests in
  `surrealdb_extra_tests/tests/ui/{pass,fail}/`, for both derives, run from
  `tests/repr/ui.rs`. Refresh them with
  `TRYBUILD=overwrite cargo test -p surrealdb_extra_tests` and review every
  `.stderr` diff.

## Checks before you finish

Run what covers your change, and report anything that failed:

```bash
bin/check          # format, lint, tests, per-feature builds, docs, README copy
bin/check --fast   # the same: no check here needs an external service
```

A lint warning fails the check, and no build has a known warning: any
warning is new.

## Cleaning target

After a task that rebuilt a lot, remove the build artifacts that are no
longer used, as [docs/develop/cleaning-target.md](docs/develop/cleaning-target.md)
describes. Never `cargo clean` or empty `target/`.

## Lessons from past work

[`ai/`](ai/README.md) holds what went wrong and right in earlier tasks, and
the tool pitfalls that cost time.

1. **Every task that changes code:** read [`ai/pitfalls.md`](ai/pitfalls.md)
   before running commands. Its first section, "Every task", applies to all
   work.
2. **Every task that needs a plan:** also read the index in
   [`ai/README.md`](ai/README.md), then every lesson whose area or kind of
   work your task shares, not only lessons with the same folder. The plan
   names the pitfalls and lessons that apply to it.

A question or a small fix needs no lessons. After a context reset, read
again what the task needs.

**Write lessons for major tasks and big mistakes.** After a major task (a new
feature, a redesign, work across several crates) or a big mistake (a bug that
reached review, a wrong design, much time lost), add what went wrong and what
went right to `ai/lessons/` (format in [`ai/README.md`](ai/README.md)). Small
fixes and routine changes get none. Move what applies beyond the task to
`ai/pitfalls.md`: tool traps to its tool section, ways of working to
"Every task".

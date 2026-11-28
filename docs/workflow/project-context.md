# Project context
Last updated: 2026-11-27

## What this project is
`surrealdb_extra` is a Rust library of helpers for SurrealDB, published on
crates.io. It gives table structs a `Table` trait (`#[derive(Table)]`) and
stores fieldless enums as integers (`#[derive(SurrealValueRepr)]`). Its
`query` module builds SurrealQL statements as text plus bound variables
(`SELECT`, `CREATE`, `UPDATE`, `DELETE`, `LET`, `IF`, `THROW`, batches and
transactions), and with the `surrealdb` feature runs them on a `Surreal`
client. It builds on
`surrealdb-types` and re-exports it as `surrealdb_extra::types`, so users don't
need the `surrealdb` SDK just for the types. Its users are Rust developers who
talk to SurrealDB.

## Tech stack
- Rust, edition 2024, a Cargo workspace (`resolver = "2"`), version 0.14.0.
- `surrealdb-types` 4.0: the only required runtime dependency of the
  published crate.
- `surrealdb` 4.0: an optional dependency of the published crate, behind its
  `surrealdb` feature, with `default-features = false`; the workspace
  `surrealdb` entry has `default-features = false` too.
- Features of `surrealdb_extra`: `table` (default), `repr`, `query` (no
  dependency; turns on `surrealdb_extra_derive/query` for `raw!`) and
  `surrealdb = ["query", "dep:surrealdb"]` (the `db` methods).
- Derive crate: `syn` 3, `quote`, `proc-macro2`, `proc-macro-crate` (finds a
  renamed dependency).
- Tests: `surrealdb` 4.0 with `kv-mem` (embedded database), `tokio`, `serde`,
  `chrono`, `trybuild`.
- Benchmarks: criterion 0.8, a dependency of `surrealdb_extra_bench` only.
- No database, hosting or service of its own.

## Folder structure
```
.
├── CLAUDE.md                     # entry point and rules for agents
├── README.md, crates-io.md       # user docs; crates-io.md is a copy, kept equal (bin/check);
│                                 # each crate's README.md and crates-io.md link to these
├── bin/check                     # the one check script (format, lint, tests, builds, docs)
├── ai/                           # lessons from earlier tasks, pitfalls.md
├── docs/
│   ├── README.md                 # index of docs, by reader
│   ├── develop/                  # working on the code (cleaning target)
│   └── workflow/                 # this file, feature-workflow.md, agent-workflow.md
├── __features/                   # local only (git ignores __*): feature specs and tickets
├── surrealdb_extra/              # the published crate
│   └── src/
│       ├── lib.rs                # module declarations, types re-export, README doctests
│       ├── table/
│       │   ├── mod.rs            # `table` feature: module docs, re-exports the trait and the derive
│       │   └── table.rs          # the Table trait and its eight query shortcuts (`query` feature)
│       ├── repr/mod.rs           # `repr` feature: runtime support for SurrealValueRepr
│       └── query/                # `query` feature: the query builder
│           ├── mod.rs            # module docs, re-exports, `raw!` re-export
│           ├── query.rs          # Query (SQL text + variables); `db` with the `surrealdb` feature
│           ├── query_error.rs    # QueryError, the build errors
│           ├── sql_writer.rs     # SqlWriter: text, $qb_n numbering, name escaping, bindings
│           ├── statement.rs      # the Statement trait every buildable type implements
│           ├── redacted.rs       # value-free Debug output for bound values
│           ├── expr/             # Expr, Field paths, IntoExpr, operators and precedence, Raw
│           ├── clause/           # clause types: targets, selection, order, group, return, ...
│           ├── data_state/       # data-clause markers of CREATE/UPDATE (NoData, Assign, Unset, ...)
│           ├── select/           # Select and SelectFields
│           ├── create.rs, update.rs, delete.rs, throw.rs
│           ├── let.rs            # module `r#let`: Let
│           ├── if/               # module `r#if`: If, IfCondition, IfElse, Block
│           ├── batch.rs          # Batch
│           └── transaction/      # OpenTransaction and Transaction
├── surrealdb_extra_derive/       # proc-macro crate behind both derives and `raw!`
│   └── src/
│       ├── lib.rs                # proc-macro entry points; also the whole Table expansion
│       ├── common/               # crate-path helper (both derives), attribute helper (Table only)
│       ├── table/                # Table name helpers (name.rs: snake_case default name)
│       ├── repr/mod.rs           # SurrealValueRepr expansion
│       └── query/raw.rs          # the `raw!` expansion
├── surrealdb_extra_bench/        # criterion benches of query build time (publish = false)
│   └── benches/query_builder.rs
└── surrealdb_extra_tests/        # tests that need the derives expanded or a database (autotests = false)
    ├── tests/
    │   ├── lib.rs                # test binary root; the Table tests
    │   ├── embedded_db.rs        # shared embedded-database helper (`run`, `TestResult`)
    │   ├── repr/                 # repr tests: runtime, db, edge cases; ui.rs runs the derive trybuild cases
    │   ├── query/                # query builder tests, one file per area; ui.rs runs the query trybuild cases
    │   └── ui/{pass,fail}/       # trybuild cases and their .stderr; the query ones in query/
    └── renamed/                  # crate surrealdb_extra_tests_renamed: the derives and `raw!` under a
                                  # renamed dependency (with `query`, without `surrealdb`)
```
Where new files go:
- A new feature of the published crate: `surrealdb_extra/src/<feature>/`, behind
  a Cargo feature of the same name; a derive, if any, expands in
  `surrealdb_extra_derive/src/<feature>/` and `lib.rs` only calls it (CLAUDE.md,
  A derive's shape; `repr` follows it, `table` predates it).
- One file per main type, named after it; related types form a folder named
  after the concept; data types in a `dto/` folder (CLAUDE.md, Where code goes).
- Unit tests: the module's `tests` submodule.
- Tests that need derives or a database: `surrealdb_extra_tests/tests/<feature>/`
  (a new Table test goes in `tests/table/`, not `lib.rs`).
- Derive error messages: `surrealdb_extra_tests/tests/ui/{pass,fail}/`.
- A later query statement (`UPSERT`, `RELATE`, `INSERT`, ...):
  `surrealdb_extra/src/query/`, a file named after it, or a folder when it has
  related types; its tests in `surrealdb_extra_tests/tests/query/`; its
  trybuild cases in `surrealdb_extra_tests/tests/ui/{pass,fail}/query/`.
- A new benchmark: `surrealdb_extra_bench/benches/`.
- User docs: the root README.md and crates-io.md (never the per-crate links)
  and the public items' docs.

## Conventions
- Naming: clear words over abbreviations; generated identifiers get a `__`
  prefix and generated code names every path in full.
- Code style: `rustfmt.toml`; workspace lints in `Cargo.toml` and `clippy.toml`
  (no `unwrap`, `todo!`, `dbg!` outside tests, `unreachable_pub`,
  `return_self_not_must_use`, `needless_pass_by_value`, ...). A warning fails
  the check.
- Errors: derives return `syn::Error` with spans, never panic; runtime code
  returns `surrealdb-types` errors.
- Tests: names are sentences that say what holds; database tests run embedded
  `kv-mem`, each on a fresh instance; README examples and public docs are
  doctests.
- Branches and commits: work on a branch, never `main`; merged through GitHub
  pull requests. Agents commit each finished piece of work once `bin/check`
  passes, and never push or merge unless asked (CLAUDE.md). Commit subjects are
  short imperative sentences ("Find renamed surrealdb_extra dependencies in
  the derives"); version bumps are usually commits of their own (`v0.13.0`).
- Before code changes, read `ai/pitfalls.md`; before a plan, `ai/README.md`.

## Commands
- Install: none beyond a Rust toolchain; `cargo build --workspace`.
- Run: a library; nothing to run.
- Test: `cargo test --workspace --all-features`
- Lint: `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- All checks: `bin/check` (`--fast` is the same here). It includes the
  "only query" and "only surrealdb" builds, and compiles the benches without
  running them.
- Benchmarks: `cargo bench -p surrealdb_extra_bench`.
- Refresh trybuild output: `TRYBUILD=overwrite cargo test -p surrealdb_extra_tests`

## Known issues
- No failing checks: `bin/check` passed in full on 2026-11-27.
- These predate the code-placement rules and stay until the user asks to
  move them: `surrealdb_extra_derive/src/common/`; the logic in
  `surrealdb_extra/src/repr/mod.rs` and
  `surrealdb_extra_derive/src/repr/mod.rs`; the Table expansion in
  `surrealdb_extra_derive/src/lib.rs`; the Table tests in
  `surrealdb_extra_tests/tests/lib.rs`.
- The test binary embeds SurrealDB, so it is large and slow to link; the macOS
  linker warns about its unwind table (allowed in `tests/lib.rs`).
- The `Table` trait sits in `surrealdb_extra/src/table/table.rs`;
  `table/mod.rs` holds only the module docs and re-exports.
- An earlier query builder (removed in 47bb90e) was built on SDK statement
  types that are no longer public; the current one (F-001) writes SurrealQL
  text itself.

## Glossary
- **Table**: the trait giving a struct its table name and record-ID helper.
- **Repr enum**: a fieldless enum stored as its integer discriminant through
  `SurrealValueRepr`.
- **Crate path**: the path generated code uses to reach `surrealdb_extra`,
  found through `Cargo.toml` or set with `crate = "..."`.

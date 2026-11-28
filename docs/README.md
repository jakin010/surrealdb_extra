# Docs

Indexed by reader. Using the crate is covered by the [README](../README.md)
and the docs on docs.rs; add a section here per audience as docs appear.

## Working on the code: `develop/`

- [Cleaning target](develop/cleaning-target.md): removing unused build
  artifacts without emptying `target/`.
- The check script: `bin/check --help`.
- The benchmarks: `cargo bench -p surrealdb_extra_bench`; `bin/check` only
  compiles them.
- The query builder (`surrealdb_extra/src/query/`, the `query` and
  `surrealdb` features): the [README](../README.md) and the `query` module
  docs show how to use it; [Project context](workflow/project-context.md)
  gives the layout of the module (every statement in `query/statement/`,
  clauses such as `Returning` and `TableRef` in `query/clause/`,
  `BuildOptions`, `GraphStep`, `TopLevelStatement`), `IntoRecordKey` in
  `table/`, the bench crate `surrealdb_extra_bench/` and the tests in
  `surrealdb_extra_tests/tests/query/`.

## Planning and building features: `workflow/`

- [Project context](workflow/project-context.md): written by the one-time
  setup in the feature workflow.
- [Feature workflow](workflow/feature-workflow.md)
- [Agent workflow](workflow/agent-workflow.md)

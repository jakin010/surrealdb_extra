//! A typed SurrealQL query builder.
//!
//! The builders render SurrealQL text together with the
//! [`Variables`](crate::types::Variables) to bind with it. Building a query
//! needs no SurrealDB SDK: send the text and the variables with any client.
//! With the `surrealdb` feature, every builder and [`Query`] also has a `db`
//! method that gives the SDK query with both set.
//!
//! - Statements: [`Select`], [`Create`], [`Update`], [`Upsert`],
//!   [`Delete`], [`Insert`], [`Relate`], [`Let`], [`If`], [`For`] with
//!   [`Break`] and [`Continue`], [`Return`], [`Throw`] and [`Sleep`].
//! - Live queries: [`Live`] and [`Kill`], which go only at the top level of
//!   a [`Batch`] or a [`Transaction`].
//! - Several statements in one query: [`Batch`], and [`Transaction`] for
//!   `BEGIN` ... `COMMIT` or `CANCEL`.
//! - Expressions: [`Expr`] for fields, values, parameters, functions,
//!   operators and subqueries; [`raw!`] and [`Raw`] for SurrealQL the
//!   builders don't cover, with [`escape_name`] to quote a name in that
//!   text as the builders do.
//!
//! Every builder's `build` returns a [`Query`], or the [`QueryError`] that
//! names the first input that is wrong. The builders are `Clone`, `Send` and
//! `Sync`, and building a clone gives the same query.
//!
//! ```
//! use surrealdb_extra::query::{Create, Expr, Select};
//! use surrealdb_extra::types::RecordId;
//!
//! let query = Select::all()
//!     .from("person")
//!     .condition(Expr::field("age").gte(18))
//!     .build()?;
//! assert_eq!(query.sql(), "SELECT * FROM person WHERE age >= $qb_0");
//!
//! let query = Create::new(RecordId::new("person", "tobie"))
//!     .set("name", "Tobie")
//!     .build()?;
//! assert_eq!(query.sql(), "CREATE $qb_0 SET name = $qb_1");
//! # Ok::<(), surrealdb_extra::query::QueryError>(())
//! ```
//!
//! # Bound and inlined values
//!
//! A value is bound as the next generated variable, `$qb_0`, `$qb_1` and
//! so on, never written into the text, so it can't change the query.
//! [`Expr::inline`] writes a value into the text instead, which suits
//! constants. `NONE` and `NULL` are always written as keywords.
//!
//! `Debug` of a [`Query`], an [`Expr`] or a builder prints each bound value
//! as `<redacted>`, so they can be logged. An inlined value is part of the
//! SQL text and does show: never inline a secret.
//!
//! Every builder, [`Expr`] and [`Raw`] also has `build_with`, which takes
//! [`BuildOptions`]: a prefix for the generated variables, so fragments
//! built on their own don't clash (`$adult_0` in place of `$qb_0`), or
//! [`inline_trusted_values`](BuildOptions::inline_trusted_values), which
//! writes every value into the text. Never use that with user input.
//!
//! # Good to know
//!
//! - **`NONE` and `NULL`:** `NONE` is no value (the field is absent),
//!   `NULL` an explicit empty value. A field set to `NULL` doesn't match
//!   `IS NONE`, and an absent field doesn't match `IS NULL`. `None::<T>`
//!   renders `NONE`.
//! - **`ONLY`:** `ONLY` with several targets, or with a target that gives
//!   several rows, builds; SurrealDB fails at run time.
//! - **Chaining built queries:** every query built on its own numbers its
//!   values from `$qb_0`, so two built queries chained on one SDK call bind
//!   one value over the other. Put the builders in one [`Batch`] instead, or
//!   give each its own [`BuildOptions::prefix`].
//! - **Results:** in a [`Batch`], statement `n` (counting from 0) is result
//!   `n` of the response; in a [`Transaction`], `BEGIN` takes a result, so
//!   it is result `n + 1`. A `LET` takes a result slot like any statement.

#![warn(missing_docs)]

mod build_options;
mod clause;
mod data_state;
mod expr;
mod query;
mod query_error;
mod redacted;
mod sql_writer;
mod statement;

pub use build_options::BuildOptions;
pub use clause::{Group, IntoTargets, Order, Returning, Selection, TableRef, Target};
pub use data_state::{Assign, Content, DataState, Document, NoData, Unset};
pub use expr::{Expr, Field, GraphStep, IntoExpr, Raw};
pub use query::Query;
pub use query_error::QueryError;
pub use sql_writer::escape_name;
pub use statement::{
    Batch, Block, Break, Continue, Create, Delete, Edge, For, If, IfCondition, IfElse, Insert,
    InsertData, InsertFields, InsertInto, InsertRows, InsertValue, Kill, Let, Live, LiveFields,
    OpenTransaction, Relate, Return, Select, SelectFields, Sleep, Statement, Throw,
    TopLevelStatement, Transaction, Update, Upsert,
};

/// Builds a [`Raw`] from a `format!`-like text whose `{name}` placeholders
/// become bound variables, never text, and whose `{name:ident}` placeholders
/// become escaped names.
///
/// Each `{name}` renders as `$name` and binds the local variable `name`, or
/// the named argument `name = value` when one is given. `{{` and `}}` are
/// literal braces. A placeholder used twice binds its value once, and the
/// variables are bound in order of first use. The value is moved into the
/// binding, as with [`Raw::bind`]: write `name = value.clone()` to keep it.
///
/// Each `{name:ident}` splices a table, field or alias name into the text
/// instead of binding it, escaped as [`escape_name`] gives it
/// ([`Raw::append_name`]). It takes the local variable `name` or the named
/// argument `name = value` the same way, any `impl AsRef<str>` (a `&str`, a
/// `String`, a table's `TABLE_NAME`), and only borrows a local variable. A
/// named argument is evaluated once, also when `{name}` and `{name:ident}`
/// both use it. An empty name makes `build` fail with
/// [`QueryError::EmptyName`], clause `raw`.
///
/// ```
/// use surrealdb_extra::query::{Expr, raw};
/// use surrealdb_extra::types::Duration;
///
/// let max_age = Duration::from_secs(60);
/// // Raw::new("time::now() - $max_age").bind("max_age", max_age)
/// let fresh = Expr::field("updated_at").gt(raw!("time::now() - {max_age}"));
///
/// let list = vec![1, 2, 3];
/// // Raw::new("count($items) > $limit").bind("items", list).bind("limit", 10)
/// let long = raw!("count({items}) > {limit}", items = list, limit = 10);
///
/// let name = "Tobie";
/// // Raw::new("{ name: $name, tags: [] }").bind("name", name)
/// let document = raw!("{{ name: {name}, tags: [] }}");
///
/// let table = "person";
/// // Raw::new("INFO FOR TABLE ").append_name(&table)
/// let info = raw!("INFO FOR TABLE {table:ident}");
/// assert_eq!(info.build().unwrap().sql(), "INFO FOR TABLE person");
///
/// // Raw::new("SELECT * FROM ").append_name(&t).append_text(" WHERE name = $name")
/// let archived = raw!("SELECT * FROM {t:ident} WHERE name = {name}", t = "user-archive");
/// assert_eq!(
///     archived.build().unwrap().sql(),
///     "SELECT * FROM `user-archive` WHERE name = $name"
/// );
/// # let _ = (fresh, long, document);
/// ```
///
/// These are compile errors: a positional `{}`, a format spec other than
/// `ident`, such as `{x:?}`, a name that isn't an identifier
/// (`[A-Za-z_][A-Za-z0-9_]*`), the name `_`, which can't be a variable, a
/// bound name starting with the reserved prefix `qb_`, a lone `{` or `}`, a
/// named argument the text doesn't use, and the same argument given twice.
///
/// The expansion names this crate as the calling crate's `Cargo.toml` does,
/// so it works under a renamed dependency.
pub use surrealdb_extra_derive::raw;

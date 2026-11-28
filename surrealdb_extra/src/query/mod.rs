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

mod batch;
mod r#break;
mod build_options;
mod clause;
mod r#continue;
mod create;
mod data_state;
mod delete;
mod expr;
mod r#for;
mod r#if;
mod insert;
mod kill;
mod r#let;
mod live;
mod query;
mod query_error;
mod redacted;
mod relate;
mod r#return;
mod select;
mod sleep;
mod sql_writer;
mod statement;
mod throw;
mod top_level_statement;
mod transaction;
mod update;
mod upsert;

pub use batch::Batch;
pub use r#break::Break;
pub use build_options::BuildOptions;
pub use clause::{Group, IntoTargets, Order, Returning, Selection, TableRef, Target};
pub use r#continue::Continue;
pub use create::Create;
pub use data_state::{Assign, Content, DataState, Document, NoData, Unset};
pub use delete::Delete;
pub use expr::{Expr, Field, GraphStep, IntoExpr, Raw};
pub use r#for::For;
pub use r#if::{Block, If, IfCondition, IfElse};
pub use insert::{Insert, InsertData, InsertFields, InsertInto, InsertRows, InsertValue};
pub use kill::Kill;
pub use r#let::Let;
pub use live::{Live, LiveFields};
pub use query::Query;
pub use query_error::QueryError;
pub use relate::{Edge, Relate};
pub use r#return::Return;
pub use select::{Select, SelectFields};
pub use sleep::Sleep;
pub use sql_writer::escape_name;
pub use statement::Statement;
pub use throw::Throw;
pub use top_level_statement::TopLevelStatement;
pub use transaction::{OpenTransaction, Transaction};
pub use update::Update;
pub use upsert::Upsert;

/// Builds a [`Raw`] from a `format!`-like text whose placeholders become
/// bound variables, never text.
///
/// Each `{name}` renders as `$name` and binds the local variable `name`, or
/// the named argument `name = value` when one is given. `{{` and `}}` are
/// literal braces. A placeholder used twice binds its value once, and the
/// variables are bound in order of first use. The value is moved into the
/// binding, as with [`Raw::bind`]: write `name = value.clone()` to keep it.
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
/// # let _ = (fresh, long, document);
/// ```
///
/// These are compile errors: a positional `{}`, a format spec such as
/// `{x:?}`, a name that isn't an identifier (`[A-Za-z_][A-Za-z0-9_]*`), the
/// name `_`, which can't be a variable, a name starting with the reserved
/// prefix `qb_`, a lone `{` or `}`, a named
/// argument the text doesn't use, and the same argument given twice.
///
/// The expansion names this crate as the calling crate's `Cargo.toml` does,
/// so it works under a renamed dependency.
pub use surrealdb_extra_derive::raw;

//! A typed SurrealQL query builder.
//!
//! The builders render SurrealQL text together with the
//! [`Variables`](crate::types::Variables) to bind with it. Building a query
//! needs no SurrealDB SDK: send the text and the variables with any client.

#![warn(missing_docs)]

mod batch;
mod clause;
mod create;
mod data_state;
mod delete;
mod expr;
mod r#if;
mod r#let;
mod query;
mod query_error;
mod redacted;
mod select;
mod sql_writer;
mod statement;
mod throw;
mod transaction;
mod update;

pub use batch::Batch;
pub use clause::{Assignment, Group, IntoTargets, Order, Return, Selection, Target};
pub use create::Create;
pub use data_state::{Assign, Content, DataState, Document, NoData, Unset};
pub use delete::Delete;
pub use expr::{Expr, Field, IntoExpr, Raw};
pub use r#if::{Block, If, IfCondition, IfElse};
pub use r#let::Let;
pub use query::Query;
pub use query_error::QueryError;
pub use select::{Select, SelectFields};
pub use statement::Statement;
pub use throw::Throw;
pub use transaction::{OpenTransaction, Transaction};
pub use update::Update;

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
/// `{x:?}`, a name that isn't an identifier (`[A-Za-z_][A-Za-z0-9_]*`), a
/// name starting with the reserved prefix `qb_`, a lone `{` or `}`, a named
/// argument the text doesn't use, and the same argument given twice.
///
/// The expansion names this crate as the calling crate's `Cargo.toml` does,
/// so it works under a renamed dependency.
pub use surrealdb_extra_derive::raw;

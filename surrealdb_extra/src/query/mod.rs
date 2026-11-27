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

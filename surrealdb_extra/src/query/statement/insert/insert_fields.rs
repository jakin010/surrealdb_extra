use std::fmt;

use super::{Insert, InsertInto, InsertRows};
use crate::query::{Field, IntoExpr, TableRef};

/// An `INSERT` that has its field list but no `VALUES` row yet.
///
/// [`InsertInto::fields`] returns it. Its only method is
/// [`values`](Self::values), so an `INSERT` with fields and no row doesn't
/// compile.
///
/// `Debug` prints each bound value as `<redacted>`.
#[derive(Clone)]
pub struct InsertFields {
    pub(super) relation: bool,
    pub(super) table: Option<TableRef>,
    pub(super) fields: Vec<Field>,
}

impl InsertFields {
    pub(super) fn new(into: InsertInto, fields: Vec<Field>) -> Self {
        Self {
            relation: into.relation,
            table: into.table,
            fields,
        }
    }

    /// Adds the first row to `VALUES`: one value for each field, in the
    /// field list's order. More rows follow with
    /// [`Insert::values`](super::Insert::values). A row of another length
    /// makes `build` fail with
    /// [`QueryError::RowLength`](crate::query::QueryError::RowLength), an
    /// empty one with
    /// [`QueryError::EmptyList`](crate::query::QueryError::EmptyList)
    /// naming `values`.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, Insert};
    ///
    /// let query = Insert::into("person")
    ///     .fields(["id", "name"])
    ///     .values([Expr::value(1), Expr::value("Tobie")])
    ///     .build()?;
    /// assert_eq!(query.sql(), "INSERT INTO person (id, name) VALUES ($qb_0, $qb_1)");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn values<I>(self, row: I) -> Insert<InsertRows>
    where
        I: IntoIterator,
        I::Item: IntoExpr,
    {
        Insert::from_fields(self, row.into_iter().map(IntoExpr::into_expr).collect())
    }
}

impl fmt::Debug for InsertFields {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InsertFields")
            .field("relation", &self.relation)
            .field("table", &self.table)
            .field("fields", &self.fields)
            .finish()
    }
}

use std::fmt;

use super::{Insert, InsertFields, InsertValue};
use crate::query::{Field, IntoExpr, TableRef};

/// An `INSERT` that has its table but no data yet.
///
/// [`Insert::into`](super::Insert::into) and the other `Insert`
/// constructors return it. It offers only the data methods and no `build`,
/// so an `INSERT` without data doesn't compile.
#[derive(Clone)]
pub struct InsertInto {
    pub(super) relation: bool,
    pub(super) table: Option<TableRef>,
}

impl InsertInto {
    /// Inserts one value after the table: an object, an array of objects,
    /// a parameter or a nested statement. A value is bound as one variable
    /// (`INSERT INTO person $qb_0`).
    ///
    /// An empty array builds and inserts nothing; `NONE` builds and fails
    /// at run time.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, Insert};
    /// use surrealdb_extra::types::object;
    ///
    /// let query = Insert::into("person").value(object! { name: "Tobie" }).build()?;
    /// assert_eq!(query.sql(), "INSERT INTO person $qb_0");
    ///
    /// let query = Insert::into("person").value(Expr::param("people")).build()?;
    /// assert_eq!(query.sql(), "INSERT INTO person $people");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn value(self, data: impl IntoExpr) -> Insert<InsertValue> {
        Insert::from_value(self, data.into_expr())
    }

    /// Names the fields of the `VALUES` rows: `(a, b)`. The rows follow
    /// with [`InsertFields::values`]. An empty list makes `build` fail with
    /// [`QueryError::EmptyList`](crate::query::QueryError::EmptyList)
    /// naming `fields`.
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
    pub fn fields<I>(self, fields: I) -> InsertFields
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        InsertFields::new(self, fields.into_iter().map(Into::into).collect())
    }
}

impl fmt::Debug for InsertInto {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InsertInto")
            .field("relation", &self.relation)
            .field("table", &self.table)
            .finish()
    }
}

use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Expr, Field, IntoExpr, Query, QueryError, Statement};

/// A `RETURN` statement: renders `RETURN value`, with an optional
/// `FETCH a, b`.
///
/// A `Return` is a [`Statement`], not an expression: a [`Block`], an
/// [`If`] branch, a [`For`] body, a [`Batch`] and a [`Transaction`] take it,
/// but it can't stand where a value is needed.
///
/// What it does depends on where it stands:
///
/// - At the top level of a batch it is one more result; it doesn't stop the
///   batch, and later statements still run.
/// - In an `IF` block it ends the block, and the block's value is its value.
/// - In a `FOR` body it stops the loop and becomes the `FOR`'s result.
/// - In a block nested inside a top-level statement it ends that whole
///   statement.
///
/// The last point has a trap: in `LET $v = IF true { RETURN 1 }`, the
/// `RETURN` ends the `LET` itself. The `LET`'s result is `1`, but `$v` stays
/// unset (`NONE`), and the statements after it still run. To give a
/// variable the value of an `IF`, end the branch with the value instead of
/// a `RETURN`.
///
/// ```
/// use surrealdb_extra::query::{Expr, Return};
/// use surrealdb_extra::types::RecordId;
///
/// let query = Return::new(Expr::param("total")).build()?;
/// assert_eq!(query.sql(), "RETURN $total");
///
/// let query = Return::new(RecordId::new("person", 1)).fetch(["friend"]).build()?;
/// assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend");
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// [`Block`]: crate::query::Block
/// [`If`]: crate::query::If
/// [`For`]: crate::query::For
/// [`Batch`]: crate::query::Batch
/// [`Transaction`]: crate::query::Transaction
#[derive(Clone)]
pub struct Return {
    value: Expr,
    fetch: Option<Vec<Field>>,
}

impl Return {
    /// A `RETURN` of a value, a parameter or any expression.
    #[must_use]
    pub fn new(value: impl IntoExpr) -> Self {
        Self {
            value: value.into_expr(),
            fetch: None,
        }
    }

    /// Replaces the record IDs in the fields with the records they point
    /// to: `FETCH a, b`. Adds to earlier calls.
    ///
    /// A record ID as the value is read from its table, which must exist.
    /// An empty list fails `build` with [`QueryError::EmptyList`], and an
    /// empty field path with [`QueryError::EmptyName`], both naming
    /// `fetch`.
    #[must_use]
    pub fn fetch<I>(mut self, fields: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        self.fetch
            .get_or_insert_with(Vec::new)
            .extend(fields.into_iter().map(Into::into));
        self
    }

    /// The SurrealQL text and its variables, or the first input that is
    /// wrong.
    ///
    /// # Errors
    ///
    /// Fails with the [`QueryError`] of the first input that is wrong.
    pub fn build(self) -> Result<Query, QueryError> {
        self.build_with(BuildOptions::new())
    }

    /// [`build`](Self::build) with [`BuildOptions`]: a prefix for the
    /// generated variables, or values written into the text.
    ///
    /// # Errors
    ///
    /// Fails as [`build`](Self::build) does, and with
    /// [`QueryError::InvalidPrefix`] for an invalid prefix.
    pub fn build_with(self, options: BuildOptions) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::from_options(options)?;
        Sealed::render(&self, &mut writer)?;
        Ok(writer.finish())
    }

    /// Builds, then gives the SDK query for `db` with the SQL set and the
    /// variables bound (see [`Query::db`]).
    ///
    /// # Errors
    ///
    /// Fails with the [`QueryError`] that [`build`](Self::build) returns.
    #[cfg(feature = "surrealdb")]
    pub fn db<C: surrealdb::Connection>(
        self, db: &surrealdb::Surreal<C>,
    ) -> Result<surrealdb::method::Query<'_, C>, QueryError> {
        Ok(self.build()?.db(db))
    }

    /// Builds, then gives the SDK query for the SDK transaction `transaction`
    /// with the SQL set and the variables bound (see
    /// [`Query::db_transaction`]).
    ///
    /// # Errors
    ///
    /// Fails with the [`QueryError`] that [`build`](Self::build) returns.
    #[cfg(feature = "surrealdb")]
    pub fn db_transaction<C: surrealdb::Connection>(
        self, transaction: &surrealdb::method::Transaction<C>,
    ) -> Result<surrealdb::method::Query<'_, C>, QueryError> {
        Ok(self.build()?.db_transaction(transaction))
    }
}

impl Sealed for Return {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("RETURN ");
        self.value.render(writer, "return")?;
        if let Some(fetch) = &self.fetch {
            writer.push_str(" FETCH ");
            Field::render_all(fetch, writer, "fetch")?;
        }
        Ok(())
    }
}

impl Statement for Return {}

impl fmt::Debug for Return {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Return")
            .field("value", &self.value)
            .field("fetch", &self.fetch)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Batch, Block, TopLevelStatement};

    #[test]
    fn a_return_renders_its_value() {
        let query = Return::new(Expr::param("total")).build().unwrap();
        assert_eq!(query.sql(), "RETURN $total");
        let query = Return::new(1).build().unwrap();
        assert_eq!(query.sql(), "RETURN $qb_0");
    }

    #[test]
    fn fetch_renders_after_the_value_and_appends_on_repeated_calls() {
        let query = Return::new(Expr::param("p"))
            .fetch(["friend"])
            .build()
            .unwrap();
        assert_eq!(query.sql(), "RETURN $p FETCH friend");
        let query = Return::new(Expr::param("p"))
            .fetch(["a", "b.c"])
            .fetch(["d"])
            .build()
            .unwrap();
        assert_eq!(query.sql(), "RETURN $p FETCH a, b.c, d");
    }

    #[test]
    fn an_empty_fetch_list_fails_naming_fetch() {
        let error = Return::new(1).fetch(Vec::<Field>::new()).build();
        assert_eq!(error, Err(QueryError::EmptyList { clause: "fetch" }));
        let query = Return::new(1)
            .fetch(["a"])
            .fetch(Vec::<Field>::new())
            .build()
            .unwrap();
        assert_eq!(query.sql(), "RETURN $qb_0 FETCH a");
    }

    #[test]
    fn an_empty_fetch_field_fails_naming_fetch() {
        for input in ["", "a..b"] {
            let error = Return::new(1).fetch(["ok", input]).build();
            assert_eq!(
                error,
                Err(QueryError::EmptyName {
                    kind: "field path",
                    input: input.to_string(),
                    clause: "fetch",
                }),
                "{input}"
            );
        }
    }

    #[test]
    fn debug_redacts_the_bound_value() {
        let debug = format!("{:?}", Return::new("hunter2"));
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
    }

    #[test]
    fn a_return_is_a_statement() {
        fn assert_statement<T: Statement + TopLevelStatement>() {}
        assert_statement::<Return>();
        let _ = Block::from(Return::new(1));
        let batch = Batch::new().statement(Return::new(1)).build().unwrap();
        assert!(batch.sql().starts_with("RETURN"), "{}", batch.sql());
    }

    #[test]
    fn a_return_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + std::fmt::Debug>() {}
        assert_send_sync::<Return>();
    }
}

use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::sealed::Sealed;
use crate::query::{BuildOptions, Expr, IntoExpr, Query, QueryError, Statement};

/// A `RETURN` statement: renders `RETURN value`.
///
/// A `Return` is a [`Statement`], not an expression. `Debug` prints each
/// bound value as `<redacted>`.
#[derive(Clone)]
pub struct Return {
    value: Expr,
}

impl Return {
    /// A `RETURN` of a value, a parameter or any expression.
    #[must_use]
    pub fn new(value: impl IntoExpr) -> Self {
        Self {
            value: value.into_expr(),
        }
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
        self.value.render(writer, "return")
    }
}

impl Statement for Return {}

impl fmt::Debug for Return {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Return")
            .field("value", &self.value)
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

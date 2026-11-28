use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Query, QueryError, Statement};

/// A `CONTINUE` statement.
///
/// It skips to the next element of the innermost `FOR` loop. SurrealDB
/// fails at run time with "break or continue statement found outside of
/// loop" when it runs outside a loop; the type doesn't restrict where it
/// goes.
#[derive(Clone, Copy, Default)]
pub struct Continue;

impl Continue {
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

impl Sealed for Continue {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("CONTINUE");
        Ok(())
    }
}

impl Statement for Continue {}

impl fmt::Debug for Continue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Continue")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Batch, Block, TopLevelStatement};

    #[test]
    fn continue_renders_its_keyword() {
        assert_eq!(Continue.build().unwrap().sql(), "CONTINUE");
    }

    #[test]
    fn continue_is_a_statement() {
        fn assert_statement<T: Statement + TopLevelStatement>() {}
        assert_statement::<Continue>();
        let _ = Block::from(Continue);
        let batch = Batch::new().statement(Continue).build().unwrap();
        assert!(batch.sql().starts_with("CONTINUE"), "{}", batch.sql());
    }

    #[test]
    fn continue_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + std::fmt::Debug>() {}
        assert_send_sync::<Continue>();
    }
}

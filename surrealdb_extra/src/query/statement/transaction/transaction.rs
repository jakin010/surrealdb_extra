use std::fmt;
use std::sync::Arc;

use super::OpenTransaction;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::BatchStatement;
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Query, QueryError};

/// A transaction ended by `COMMIT` or `CANCEL`: renders
/// `BEGIN TRANSACTION; a; b; COMMIT TRANSACTION;`.
///
/// [`Transaction::begin`] starts an [`OpenTransaction`], which takes the
/// statements; its `commit` or `cancel` gives the `Transaction`, and only
/// that builds. Each statement is followed by `;`, and one space separates
/// them. The statements share one variable numbering, and an empty
/// transaction renders `BEGIN TRANSACTION; COMMIT TRANSACTION;`.
///
/// A `Transaction` is not a
/// [`TopLevelStatement`](crate::query::TopLevelStatement) or a
/// [`Statement`](crate::query::Statement): it can't sit inside another
/// transaction, a batch or a block.
///
/// # Results
///
/// `BEGIN` and `COMMIT` or `CANCEL` are results too, so statement `n`
/// (from 0) is result `n + 1`. A `LET` takes a result like any statement,
/// and a [`Statements`](crate::query::Statements) one for each statement it
/// holds.
///
/// - A committed transaction keeps its changes.
/// - A cancelled transaction discards them, and each statement's result is
///   the error "not executed due to a cancelled transaction".
/// - A statement that fails, or a `THROW`, fails the whole transaction and
///   discards its changes: the thrown statement's result is the error
///   "An error occurred: " followed by the value, and the other statements'
///   results are errors saying they were not executed.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Create, Transaction, Update};
/// use surrealdb_extra::types::RecordId;
///
/// let query = Transaction::begin()
///     .statement(Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"))
///     .statement(Update::new(RecordId::new("account", "tobie")).set_subtract("balance", 100))
///     .commit()
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "BEGIN TRANSACTION; CREATE $qb_0 SET name = $qb_1; \
///      UPDATE $qb_2 SET balance -= $qb_3; COMMIT TRANSACTION;"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct Transaction {
    statements: Vec<Arc<dyn BatchStatement>>,
    end: TransactionEnd,
}

/// How a transaction ends.
#[derive(Clone, Copy, Debug)]
pub(super) enum TransactionEnd {
    Commit,
    Cancel,
}

impl TransactionEnd {
    fn keyword(self) -> &'static str {
        match self {
            Self::Commit => "COMMIT TRANSACTION;",
            Self::Cancel => "CANCEL TRANSACTION;",
        }
    }
}

impl Transaction {
    /// Starts a transaction with no statements.
    #[must_use]
    pub fn begin() -> OpenTransaction {
        OpenTransaction::new()
    }

    pub(super) fn new(statements: Vec<Arc<dyn BatchStatement>>, end: TransactionEnd) -> Self {
        Self { statements, end }
    }

    /// The SurrealQL text and its variables, or the first input that is
    /// wrong.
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
        writer.push_str("BEGIN TRANSACTION; ");
        for statement in &self.statements {
            Sealed::render(&**statement, &mut writer)?;
            writer.push_str("; ");
        }
        writer.push_str(self.end.keyword());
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
    /// SurrealDB doesn't nest transactions: inside the SDK transaction,
    /// `BEGIN` fails with "Cannot BEGIN a transaction within a transaction"
    /// and `COMMIT` with "Cannot COMMIT without starting a transaction". The
    /// statements between them still run in the SDK transaction, which alone
    /// decides whether their changes are kept.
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

impl fmt::Debug for Transaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Transaction")
            .field("statements", &self.statements)
            .field("end", &self.end)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Create, Expr, Let, Raw, Select, Throw, Update};
    use crate::types::{RecordId, SurrealValue, object};

    #[test]
    fn an_empty_committed_transaction_renders_begin_and_commit() {
        let query = Transaction::begin().commit().build().unwrap();
        assert_eq!(query.sql(), "BEGIN TRANSACTION; COMMIT TRANSACTION;");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn an_empty_cancelled_transaction_renders_begin_and_cancel() {
        let query = Transaction::begin().cancel().build().unwrap();
        assert_eq!(query.sql(), "BEGIN TRANSACTION; CANCEL TRANSACTION;");
    }

    #[test]
    fn statements_share_one_variable_numbering() {
        let query = Transaction::begin()
            .statement(Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"))
            .statement(Update::new(RecordId::new("account", "tobie")).set_subtract("balance", 100))
            .commit()
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; CREATE $qb_0 SET name = $qb_1; \
             UPDATE $qb_2 SET balance -= $qb_3; COMMIT TRANSACTION;"
        );
        let variables = query.variables();
        assert_eq!(variables.len(), 4);
        assert_eq!(
            variables.get("qb_0"),
            Some(&RecordId::new("person", "tobie").into_value())
        );
        assert_eq!(variables.get("qb_1"), Some(&"Tobie".into_value()));
        assert_eq!(
            variables.get("qb_2"),
            Some(&RecordId::new("account", "tobie").into_value())
        );
        assert_eq!(variables.get("qb_3"), Some(&100_i64.into_value()));
    }

    #[test]
    fn every_statement_kind_renders_as_a_statement() {
        let query = Transaction::begin()
            .statement(Let::new("limit", 5))
            .statement(Select::all().from("person"))
            .statement(Raw::new("RETURN $limit"))
            .statement(Throw::new("boom"))
            .cancel()
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; LET $limit = $qb_0; SELECT * FROM person; \
             RETURN $limit; THROW $qb_1; CANCEL TRANSACTION;"
        );
    }

    #[test]
    fn an_error_in_a_statement_is_the_transaction_error() {
        let error = Transaction::begin()
            .statement(Expr::value(1_i64))
            .statement(Expr::param(""))
            .commit()
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyName {
                kind: "parameter name",
                input: String::new(),
                clause: "statement",
            }
        );
    }

    #[test]
    fn a_let_in_one_statement_clashes_with_a_raw_binding_in_another() {
        let error = Transaction::begin()
            .statement(Let::new("limit", 5))
            .statement(Raw::new("RETURN $limit").bind("limit", 6))
            .commit()
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::LetShadowsBinding {
                name: "limit".to_string()
            }
        );
    }

    #[test]
    fn a_cloned_transaction_builds_the_same_query_twice() {
        let transaction = Transaction::begin()
            .statement(Expr::value("hunter2"))
            .commit();
        assert_eq!(
            transaction.clone().build().unwrap(),
            transaction.build().unwrap()
        );
    }

    #[test]
    fn debug_redacts_bound_values_and_shows_the_end() {
        let transaction = Transaction::begin()
            .statement(Expr::value(object! { secret: "hunter2" }))
            .statement(Throw::new("hunter3"))
            .cancel();
        let debug = format!("{transaction:?}");
        assert!(debug.starts_with("Transaction { statements: ["), "{debug}");
        assert!(debug.ends_with("end: Cancel }"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter"), "{debug}");
        assert!(!format!("{transaction:#?}").contains("hunter"));
    }

    #[test]
    fn transaction_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Transaction>();
    }
}

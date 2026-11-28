use std::fmt;
use std::sync::Arc;

use super::Transaction;
use super::transaction::TransactionEnd;
use crate::query::TopLevelStatement;
use crate::query::top_level_statement::BatchStatement;

/// A transaction that is not ended yet, from
/// [`Transaction::begin`](Transaction::begin).
///
/// It has no `build`: [`commit`](OpenTransaction::commit) or
/// [`cancel`](OpenTransaction::cancel) ends it and gives a [`Transaction`],
/// which builds.
///
/// `Debug` prints each bound value as `<redacted>`.
#[derive(Clone)]
pub struct OpenTransaction {
    statements: Vec<Arc<dyn BatchStatement>>,
}

impl OpenTransaction {
    pub(super) fn new() -> Self {
        Self {
            statements: Vec::new(),
        }
    }

    /// Adds a statement after the ones already in the transaction.
    #[must_use]
    pub fn statement(
        mut self, statement: impl TopLevelStatement + fmt::Debug + Send + Sync + 'static,
    ) -> Self {
        self.statements.push(Arc::new(statement));
        self
    }

    /// Ends the transaction with `COMMIT TRANSACTION`, which keeps its
    /// changes.
    #[must_use]
    pub fn commit(self) -> Transaction {
        Transaction::new(self.statements, TransactionEnd::Commit)
    }

    /// Ends the transaction with `CANCEL TRANSACTION`, which discards its
    /// changes.
    #[must_use]
    pub fn cancel(self) -> Transaction {
        Transaction::new(self.statements, TransactionEnd::Cancel)
    }
}

impl fmt::Debug for OpenTransaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpenTransaction")
            .field("statements", &self.statements)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Expr, Throw};
    use crate::types::object;

    #[test]
    fn statements_render_in_the_order_they_were_added() {
        let query = Transaction::begin()
            .statement(Expr::param("a"))
            .statement(Expr::param("b"))
            .commit()
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; $a; $b; COMMIT TRANSACTION;"
        );
    }

    #[test]
    fn a_cloned_open_transaction_ends_the_same() {
        let open = Transaction::begin().statement(Expr::value("hunter2"));
        assert_eq!(
            open.clone().cancel().build().unwrap(),
            open.cancel().build().unwrap()
        );
    }

    #[test]
    fn debug_redacts_bound_values() {
        let open = Transaction::begin()
            .statement(Expr::value(object! { secret: "hunter2" }))
            .statement(Throw::new("hunter3"));
        let debug = format!("{open:?}");
        assert!(
            debug.starts_with("OpenTransaction { statements: ["),
            "{debug}"
        );
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter"), "{debug}");
        assert!(!format!("{open:#?}").contains("hunter"));
    }

    #[test]
    fn open_transaction_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<OpenTransaction>();
    }
}

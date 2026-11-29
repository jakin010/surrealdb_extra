use std::fmt;
use std::sync::Arc;

use crate::query::expr::NestedStatement;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{QueryError, Statement};

/// Several statements kept together as one piece, to reuse in more than one
/// query: they render flat, `a; b`, in the container that takes them.
///
/// A `Statements` is a [`Statement`], so a [`Batch`], a [`Transaction`], a
/// [`Block`] (an `IF` branch or a `FOR` body) and another `Statements` take
/// it. It is not an expression and doesn't build on its own: send it
/// through a [`Batch`] or a [`Transaction`]. Its statements render through
/// the container's writer, so the whole query has one `$qb_n` numbering, and
/// a `LET` in the piece is checked against the raw bindings of the whole
/// query.
///
/// | Container | SurrealQL |
/// |---|---|
/// | [`Batch`] | `a; b; c;` |
/// | [`Transaction`] | `BEGIN TRANSACTION; a; b; COMMIT TRANSACTION;` |
/// | [`Block`] | `{ a; b }` |
///
/// Each statement it holds is one result of the response, so in a batch
/// "statement `n` is result `n`" counts the statements inside the piece.
/// An empty `Statements`, alone or nested, makes `build` fail with
/// [`QueryError::EmptyStatements`].
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Batch, Expr, Let, Select, Statements, Update};
///
/// let touch = Statements::new()
///     .statement(Let::new("now", Expr::call("time::now")))
///     .statement(Update::new("device").set("seen", Expr::param("now")));
/// let query = Batch::new()
///     .statement(touch)
///     .statement(Select::all().from("device"))
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "LET $now = time::now(); UPDATE device SET seen = $now; SELECT * FROM device;"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
///
/// [`Batch`]: crate::query::Batch
/// [`Transaction`]: crate::query::Transaction
/// [`Block`]: crate::query::Block
#[derive(Clone, Default)]
pub struct Statements {
    statements: Vec<Arc<dyn NestedStatement>>,
}

impl Statements {
    /// An empty `Statements`; add at least one statement before building.
    ///
    /// ```
    /// use surrealdb_extra::query::{Batch, Statements, Throw};
    ///
    /// let query = Batch::new().statement(Statements::new().statement(Throw::new("x"))).build()?;
    /// assert_eq!(query.sql(), "THROW $qb_0;");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a statement after the ones added before. Another `Statements`
    /// renders flat in its place.
    ///
    /// ```
    /// use surrealdb_extra::query::{Batch, Expr, Let, Statements};
    ///
    /// let inner = Statements::new().statement(Let::new("a", 1));
    /// let outer = Statements::new().statement(inner).statement(Expr::param("a"));
    /// let query = Batch::new().statement(outer).build()?;
    /// assert_eq!(query.sql(), "LET $a = $qb_0; $a;");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn statement(
        mut self, statement: impl Statement + fmt::Debug + Send + Sync + 'static,
    ) -> Self {
        self.statements.push(Arc::new(statement));
        self
    }
}

impl Sealed for Statements {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        if self.statements.is_empty() {
            return Err(QueryError::EmptyStatements);
        }
        for (position, statement) in self.statements.iter().enumerate() {
            if position > 0 {
                writer.push_str("; ");
            }
            Sealed::render(&**statement, writer)?;
        }
        Ok(())
    }
}

impl Statement for Statements {}

impl fmt::Debug for Statements {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Statements")
            .field("statements", &self.statements)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Batch, Block, Expr, If, Let, Raw, Throw, Transaction};
    use crate::types::SurrealValue;

    fn piece() -> Statements {
        Statements::new()
            .statement(Let::new("x", 1_i64))
            .statement(Throw::new("boom"))
    }

    #[test]
    fn in_a_batch_the_statements_render_flat_with_the_batch_separators() {
        let query = Batch::new()
            .statement(Expr::value(0_i64))
            .statement(piece())
            .statement(Expr::value(2_i64))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "$qb_0; LET $x = $qb_1; THROW $qb_2; $qb_3;");
        assert_eq!(query.variables().get("qb_3"), Some(&2_i64.into_value()));
    }

    #[test]
    fn in_a_transaction_and_a_block_the_statements_render_flat() {
        let query = Transaction::begin()
            .statement(piece())
            .commit()
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; LET $x = $qb_0; THROW $qb_1; COMMIT TRANSACTION;"
        );
        let query = If::when(Expr::param("c"))
            .then(Block::from(piece()))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "IF $c { LET $x = $qb_0; THROW $qb_1 }");
        let query = If::when(Expr::param("c")).then(piece()).build().unwrap();
        assert_eq!(query.sql(), "IF $c { LET $x = $qb_0; THROW $qb_1 }");
    }

    #[test]
    fn nested_statements_render_flat() {
        let nested = Statements::new()
            .statement(piece())
            .statement(Statements::new().statement(Expr::param("x")));
        let query = Batch::new().statement(nested).build().unwrap();
        assert_eq!(query.sql(), "LET $x = $qb_0; THROW $qb_1; $x;");
    }

    #[test]
    fn an_empty_statements_fails_alone_and_nested() {
        assert_eq!(
            Batch::new()
                .statement(Statements::new())
                .build()
                .unwrap_err(),
            QueryError::EmptyStatements
        );
        let nested = Statements::new()
            .statement(Expr::value(1_i64))
            .statement(Statements::default());
        assert_eq!(
            Batch::new().statement(nested).build().unwrap_err(),
            QueryError::EmptyStatements
        );
        assert_eq!(
            Block::from(Statements::new())
                .render(&mut SqlWriter::new())
                .unwrap_err(),
            QueryError::EmptyStatements
        );
    }

    #[test]
    fn a_let_in_the_piece_that_a_raw_fragment_binds_fails() {
        let batch = Batch::new()
            .statement(Raw::new("$x").bind("x", 1_i64))
            .statement(piece());
        assert_eq!(
            batch.build().unwrap_err(),
            QueryError::LetShadowsBinding {
                name: "x".to_string()
            }
        );
    }

    #[test]
    fn debug_hides_bound_values() {
        let printed = format!("{:?}", Statements::new().statement(Throw::new("secret")));
        assert!(!printed.contains("secret"), "{printed}");
        assert!(printed.starts_with("Statements"), "{printed}");
    }
}

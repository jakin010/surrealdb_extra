use std::fmt;
use std::sync::Arc;

use crate::query::expr::NestedStatement;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{IntoExpr, QueryError, Statement};

/// The statements of one `IF` branch: renders `{ a; b }`, or `{}` when
/// empty.
///
/// The statements render in the order they were added, separated by `; `,
/// as statements: a `Select` in a block has no parentheses. The last
/// statement is the block's value.
///
/// A single [`Statement`] turns into a block of one, so a branch takes
/// either. A [`Return`](crate::query::Return) in the block of an `IF` used
/// as a value follows the rule [`If`](crate::query::If) describes, also
/// inside a nested block or `FOR` body.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Block, Expr, If};
///
/// let query = If::when(Expr::param("ready"))
///     .then(
///         Block::new()
///             .statement(Expr::param("a"))
///             .statement(Expr::param("b")),
///     )
///     .build()?;
/// assert_eq!(query.sql(), "IF $ready { $a; $b }");
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone, Default)]
pub struct Block {
    statements: Vec<Arc<dyn NestedStatement>>,
}

impl Block {
    /// A block with no statements, which renders `{}`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a statement after the ones already in the block.
    #[must_use]
    pub fn statement(
        mut self, statement: impl Statement + fmt::Debug + Send + Sync + 'static,
    ) -> Self {
        self.statements.push(Arc::new(statement));
        self
    }

    /// Adds a value after the statements already in the block, so a branch
    /// can end in a plain Rust value. A Rust value is bound as `$qb_n`, as
    /// everywhere an expression is taken.
    ///
    /// ```
    /// use surrealdb_extra::query::{Block, Delete, Expr, If};
    ///
    /// let query = If::when(Expr::param("found").is_none())
    ///     .then(Expr::inline("gone"))
    ///     .otherwise(
    ///         Block::new()
    ///             .statement(Delete::new(Expr::param("record")))
    ///             .value("done"),
    ///     )
    ///     .build()?;
    /// assert_eq!(
    ///     query.sql(),
    ///     "IF $found IS NONE { 'gone' } ELSE { DELETE $record; $qb_0 }"
    /// );
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn value(self, value: impl IntoExpr) -> Self {
        self.statement(value.into_expr())
    }

    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        if self.statements.is_empty() {
            writer.push_str("{}");
            return Ok(());
        }
        writer.push_str("{ ");
        for (position, statement) in self.statements.iter().enumerate() {
            if position > 0 {
                writer.push_str("; ");
            }
            Sealed::render(&**statement, writer)?;
        }
        writer.push_str(" }");
        Ok(())
    }
}

impl<S: Statement + fmt::Debug + Send + Sync + 'static> From<S> for Block {
    fn from(statement: S) -> Self {
        Self::new().statement(statement)
    }
}

impl fmt::Debug for Block {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Block")
            .field("statements", &self.statements)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Expr, Query, Raw, Select, Throw};
    use crate::types::{SurrealValue, object};

    fn built(block: &Block) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        block.render(&mut writer)?;
        Ok(writer.finish())
    }

    #[test]
    fn an_empty_block_renders_braces_with_nothing_inside() {
        assert_eq!(built(&Block::new()).unwrap().sql(), "{}");
        assert_eq!(built(&Block::default()).unwrap().sql(), "{}");
    }

    #[test]
    fn one_statement_renders_inside_spaced_braces() {
        let query = built(&Block::from(Throw::new("boom"))).unwrap();
        assert_eq!(query.sql(), "{ THROW $qb_0 }");
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&"boom".to_string().into_value())
        );
    }

    #[test]
    fn statements_render_in_order_separated_by_semicolons_without_a_trailing_one() {
        let block = Block::new()
            .statement(Expr::value(1_i64))
            .statement(Raw::new("$x"))
            .statement(Expr::value(2_i64));
        let query = built(&block).unwrap();
        assert_eq!(query.sql(), "{ $qb_0; $x; $qb_1 }");
        assert_eq!(query.variables().get("qb_1"), Some(&2_i64.into_value()));
    }

    #[test]
    fn a_value_binds_like_a_value_expression() {
        let query = built(&Block::new().value(1_i64)).unwrap();
        assert_eq!(
            query,
            built(&Block::new().statement(Expr::value(1_i64))).unwrap()
        );
        assert_eq!(query.sql(), "{ $qb_0 }");
        assert_eq!(query.variables().get("qb_0"), Some(&1_i64.into_value()));
    }

    #[test]
    fn values_and_statements_keep_their_call_order() {
        let block = Block::new()
            .value("first")
            .statement(Raw::new("$x"))
            .value(Expr::inline(2_i64))
            .statement(Throw::new("last"));
        let query = built(&block).unwrap();
        assert_eq!(query.sql(), "{ $qb_0; $x; 2; THROW $qb_1 }");
        assert_eq!(
            query.variables().get("qb_1"),
            Some(&"last".to_string().into_value())
        );
    }

    #[test]
    fn a_builder_as_a_value_renders_in_parentheses() {
        let block = Block::new().value(Select::all().from("person"));
        assert_eq!(built(&block).unwrap().sql(), "{ (SELECT * FROM person) }");
    }

    #[test]
    fn a_builder_in_a_block_renders_as_a_statement_without_parentheses() {
        let block = Block::from(Select::all().from("person"));
        assert_eq!(built(&block).unwrap().sql(), "{ SELECT * FROM person }");
    }

    #[test]
    fn an_error_in_a_statement_is_the_block_error() {
        let block = Block::new()
            .statement(Expr::value(1_i64))
            .statement(Expr::param(""));
        assert_eq!(
            built(&block).unwrap_err(),
            QueryError::EmptyName {
                kind: "parameter name",
                input: String::new(),
                clause: "statement",
            }
        );
    }

    #[test]
    fn a_cloned_block_renders_the_same() {
        let block = Block::new().statement(Expr::value("hunter2"));
        assert_eq!(built(&block.clone()).unwrap(), built(&block).unwrap());
    }

    #[test]
    fn debug_redacts_bound_values() {
        let block = Block::new()
            .statement(Expr::value(object! { secret: "hunter2" }))
            .statement(Throw::new("hunter3"));
        let debug = format!("{block:?}");
        assert!(debug.starts_with("Block { statements: ["), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter"), "{debug}");
        assert!(!format!("{block:#?}").contains("hunter"));
    }

    #[test]
    fn block_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Block>();
    }
}

use std::fmt;

use crate::query::clause::Target;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{Block, BuildOptions, Expr, If, IntoExpr, Query, QueryError, Statement};

/// An `IF` with its final `ELSE`: [`If::otherwise`] returns it, and it takes
/// no more branches.
///
/// Used as an expression or a target, it renders in parentheses, and its
/// values number on from the outer query's. A `RETURN` in a branch follows
/// the rule [`If`](crate::query::If) describes.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Expr, If};
///
/// let query = If::when(Expr::param("vip"))
///     .then(Expr::param("discount"))
///     .otherwise(Expr::inline(0))
///     .build()?;
/// assert_eq!(query.sql(), "IF $vip { $discount } ELSE { 0 }");
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
///
/// No branch follows the `ELSE`:
///
/// ```compile_fail
/// use surrealdb_extra::query::{Expr, If};
///
/// let query = If::when(Expr::param("a"))
///     .then(Expr::param("b"))
///     .otherwise(Expr::param("c"))
///     .else_if(Expr::param("d"), Expr::param("e"));
/// ```
#[derive(Clone)]
pub struct IfElse {
    branches: If,
    otherwise: Block,
}

impl IfElse {
    pub(super) fn new(branches: If, otherwise: Block) -> Self {
        Self {
            branches,
            otherwise,
        }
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

impl Sealed for IfElse {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        Sealed::render(&self.branches, writer)?;
        writer.push_str(" ELSE ");
        self.otherwise.render(writer)
    }
}

impl Statement for IfElse {}

impl IntoExpr for IfElse {
    fn into_expr(self) -> Expr {
        Expr::from_conditional_statement(self)
    }
}

impl From<IfElse> for Target {
    fn from(statement: IfElse) -> Self {
        Self::from(Expr::from_conditional_statement(statement))
    }
}

impl fmt::Debug for IfElse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IfElse")
            .field("branches", &self.branches)
            .field("otherwise", &self.otherwise)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Select, Throw};
    use crate::types::SurrealValue;

    #[test]
    fn the_else_branch_renders_last() {
        let query = If::when(Expr::param("a"))
            .then(Expr::value(1_i64))
            .else_if(Expr::param("b"), Expr::value(2_i64))
            .otherwise(Expr::value(3_i64))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "IF $a { $qb_0 } ELSE IF $b { $qb_1 } ELSE { $qb_2 }"
        );
        assert_eq!(query.variables().get("qb_2"), Some(&3_i64.into_value()));
    }

    #[test]
    fn an_empty_else_block_renders_braces() {
        let query = If::when(Expr::param("a"))
            .then(Block::new())
            .otherwise(Block::new())
            .build()
            .unwrap();
        assert_eq!(query.sql(), "IF $a {} ELSE {}");
    }

    #[test]
    fn several_statements_in_the_else_branch_render_in_one_block_separated_by_semicolons() {
        let query = If::when(Expr::param("a"))
            .then(Expr::param("b"))
            .otherwise(
                Block::new()
                    .statement(Select::all().from("person"))
                    .statement(Expr::param("c")),
            )
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "IF $a { $b } ELSE { SELECT * FROM person; $c }"
        );
    }

    #[test]
    fn as_an_expression_it_renders_in_parentheses_and_numbers_on() {
        let statement = If::when(Expr::field("vip"))
            .then(Expr::value(5_i64))
            .otherwise(Expr::value(0_i64));
        let query = Select::value(Expr::value(10_i64) + statement)
            .from("person")
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "SELECT VALUE $qb_0 + (IF vip { $qb_1 } ELSE { $qb_2 }) FROM person"
        );
    }

    #[test]
    fn as_a_target_it_renders_in_parentheses() {
        let statement = If::when(Expr::param("a"))
            .then(Expr::param("b"))
            .otherwise(Expr::param("c"));
        let query = Select::all().from(statement).build().unwrap();
        assert_eq!(query.sql(), "SELECT * FROM (IF $a { $b } ELSE { $c })");
    }

    #[test]
    fn an_error_in_the_else_branch_is_the_build_error() {
        let error = If::when(Expr::param("a"))
            .then(Block::new())
            .otherwise(Throw::new(Expr::param("")))
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyName {
                kind: "parameter name",
                input: String::new(),
                clause: "throw",
            }
        );
    }

    #[test]
    fn a_cloned_if_else_builds_the_same_query_twice() {
        let statement = If::when(Expr::param("a"))
            .then(Block::new())
            .otherwise(Expr::value("hunter2"));
        assert_eq!(
            statement.clone().build().unwrap(),
            statement.build().unwrap()
        );
    }

    #[test]
    fn debug_redacts_bound_values() {
        let statement = If::when(Expr::field("password").eq("hunter2"))
            .then(Block::new())
            .otherwise(Throw::new("hunter3"));
        let debug = format!("{statement:?}");
        assert!(debug.starts_with("IfElse { branches: If { "), "{debug}");
        assert!(debug.contains("otherwise: Block { "), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter"), "{debug}");
        assert!(!format!("{statement:#?}").contains("hunter"));
    }

    #[test]
    fn if_else_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<IfElse>();
    }
}

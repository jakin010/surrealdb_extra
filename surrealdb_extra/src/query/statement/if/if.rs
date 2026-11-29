use std::fmt;

use crate::query::clause::Target;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    Block, BuildOptions, Expr, IfCondition, IfElse, IntoExpr, Query, QueryError, Statement,
};

/// An `IF` statement in the block form, with its branches in the order the
/// types allow: `IF c { .. } ELSE IF c { .. } .. ELSE { .. }`.
///
/// [`If::when`] takes the condition and returns an [`IfCondition`], whose
/// [`then`](IfCondition::then) gives the first branch and returns an `If`.
/// [`else_if`](Self::else_if) adds more branches, in call order, and
/// [`otherwise`](Self::otherwise) adds the final `ELSE` and returns an
/// [`IfElse`], which takes no more branches. A branch takes a single
/// [`Statement`] or a [`Block`]; the value of the branch taken is its last
/// statement's.
///
/// The old `IF .. THEN .. ELSE .. END` form is never written.
///
/// Used as an expression or a target, it renders in parentheses, and its
/// values number on from the outer query's.
///
/// A [`Return`](crate::query::Return) in one of its branches, used as a
/// value, ends more than the `IF`: SurrealDB ends the enclosing top-level
/// statement, function body or per-row clause value. Building fails with
/// [`QueryError::ReturnInValue`](crate::query::QueryError::ReturnInValue) where that gives a wrong value (under an
/// operator, as an argument, in an array or object, as a `LET` value, an
/// `IF` condition, a `FOR` range or a `THROW` value). It builds where the
/// `IF` is the whole value of a per-row clause (a `SET` value, `WHERE`, a
/// `SELECT` field or `VALUE`, a `RETURN` clause, a whole `CONTENT`,
/// `MERGE`, `PATCH` or `REPLACE` document) or of a `RETURN` statement, and
/// where it stands as a statement.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Block, Expr, If, Throw, Update};
/// use surrealdb_extra::types::RecordId;
///
/// let account = RecordId::new("account", "one");
/// let query = If::when(Expr::param("balance").lt(0))
///     .then(Throw::new("insufficient funds"))
///     .else_if(
///         Expr::param("balance").eq(0),
///         Block::new()
///             .statement(Update::new(account).set("empty", true))
///             .statement(Expr::value("empty")),
///     )
///     .otherwise(Expr::value("ok"))
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "IF $balance < $qb_0 { THROW $qb_1 } ELSE IF $balance = $qb_2 \
///      { UPDATE $qb_3 SET empty = $qb_4; $qb_5 } ELSE { $qb_6 }"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct If {
    // The first branch is the `IF`, the others are `ELSE IF`s.
    branches: Vec<(Expr, Block)>,
}

impl If {
    /// The condition of a new `IF`. Give its branch with
    /// [`then`](IfCondition::then).
    #[must_use]
    pub fn when(condition: impl IntoExpr) -> IfCondition {
        IfCondition::new(condition.into_expr())
    }

    pub(super) fn new(condition: Expr, block: Block) -> Self {
        Self {
            branches: vec![(condition, block)],
        }
    }

    /// Adds an `ELSE IF condition { block }` after the branches already
    /// given.
    #[must_use]
    pub fn else_if(mut self, condition: impl IntoExpr, block: impl Into<Block>) -> Self {
        self.branches.push((condition.into_expr(), block.into()));
        self
    }

    /// Adds the final `ELSE { block }`. No branch can follow it.
    #[must_use]
    pub fn otherwise(self, block: impl Into<Block>) -> IfElse {
        IfElse::new(self, block.into())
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

impl Sealed for If {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        for (position, (condition, block)) in self.branches.iter().enumerate() {
            writer.push_str(if position == 0 { "IF " } else { " ELSE IF " });
            condition.render(writer, "if")?;
            writer.push_str(" ");
            block.render(writer)?;
        }
        Ok(())
    }
}

impl Statement for If {}

impl IntoExpr for If {
    fn into_expr(self) -> Expr {
        Expr::from_conditional_statement(self)
    }
}

impl From<If> for Target {
    fn from(statement: If) -> Self {
        Self::from(Expr::from_conditional_statement(statement))
    }
}

impl fmt::Debug for If {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("If")
            .field("branches", &self.branches)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Raw, Select, Throw, Update};
    use crate::types::{RecordId, SurrealValue, Value};

    fn variable(query: &Query, name: &str) -> Value {
        query.variables().get(name).unwrap().clone()
    }

    #[test]
    fn throw_else_if_block_and_else_render_in_order_with_their_values_numbered_in_order() {
        let account = RecordId::new("account", "one");
        let query = If::when(Expr::param("balance").lt(0))
            .then(Throw::new("insufficient funds"))
            .else_if(
                Expr::param("balance").eq(0),
                Block::new()
                    .statement(Update::new(account.clone()).set("empty", true))
                    .statement(Expr::value("empty")),
            )
            .otherwise(Expr::value("ok"))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "IF $balance < $qb_0 { THROW $qb_1 } ELSE IF $balance = $qb_2 \
             { UPDATE $qb_3 SET empty = $qb_4; $qb_5 } ELSE { $qb_6 }"
        );
        assert_eq!(query.variables().len(), 7);
        assert_eq!(variable(&query, "qb_0"), 0_i64.into_value());
        assert_eq!(variable(&query, "qb_1"), "insufficient funds".into_value());
        assert_eq!(variable(&query, "qb_2"), 0_i64.into_value());
        assert_eq!(variable(&query, "qb_3"), account.into_value());
        assert_eq!(variable(&query, "qb_4"), true.into_value());
        assert_eq!(variable(&query, "qb_5"), "empty".into_value());
        assert_eq!(variable(&query, "qb_6"), "ok".into_value());
    }

    #[test]
    fn an_empty_block_renders_braces() {
        let query = If::when(Expr::param("c"))
            .then(Block::new())
            .build()
            .unwrap();
        assert_eq!(query.sql(), "IF $c {}");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn else_if_branches_render_in_call_order() {
        let query = If::when(Expr::param("a"))
            .then(Expr::value(1_i64))
            .else_if(Expr::param("b"), Expr::value(2_i64))
            .else_if(Expr::param("c"), Block::new())
            .else_if(Expr::param("d"), Expr::value(4_i64))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "IF $a { $qb_0 } ELSE IF $b { $qb_1 } ELSE IF $c {} ELSE IF $d { $qb_2 }"
        );
        assert_eq!(variable(&query, "qb_2"), 4_i64.into_value());
    }

    #[test]
    fn a_single_statement_builds_without_a_trailing_semicolon() {
        let query = If::when(true).then(Expr::value(1_i64)).build().unwrap();
        assert_eq!(query.sql(), "IF $qb_0 { $qb_1 }");
    }

    #[test]
    fn a_builder_condition_renders_in_parentheses() {
        let query = If::when(Select::value(Expr::field("active")).from_only(Expr::param("user")))
            .then(Raw::new("1"))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "IF (SELECT VALUE active FROM ONLY $user) { 1 }"
        );
    }

    #[test]
    fn a_nested_if_in_a_block_renders_as_a_statement() {
        let inner = If::when(Expr::param("b"))
            .then(Expr::value(1_i64))
            .otherwise(Expr::value(2_i64));
        let query = If::when(Expr::param("a"))
            .then(inner)
            .else_if(Expr::param("c"), Expr::value(3_i64))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "IF $a { IF $b { $qb_0 } ELSE { $qb_1 } } ELSE IF $c { $qb_2 }"
        );
    }

    #[test]
    fn as_an_expression_it_renders_in_parentheses_and_numbers_on() {
        let query = Select::value(
            Expr::value(10_i64) + If::when(Expr::field("vip")).then(Expr::value(5_i64)),
        )
        .from("person")
        .build()
        .unwrap();
        assert_eq!(
            query.sql(),
            "SELECT VALUE $qb_0 + (IF vip { $qb_1 }) FROM person"
        );
        assert_eq!(variable(&query, "qb_1"), 5_i64.into_value());
    }

    #[test]
    fn as_a_target_it_renders_in_parentheses_and_numbers_on() {
        let query = Select::all()
            .from(If::when(Expr::param("archived")).then(Expr::value(1_i64)))
            .condition(Expr::field("x").eq(2_i64))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "SELECT * FROM (IF $archived { $qb_0 }) WHERE x = $qb_1"
        );
    }

    #[test]
    fn an_error_in_a_condition_names_if() {
        let error = If::when(Expr::param(""))
            .then(Block::new())
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyName {
                kind: "parameter name",
                input: String::new(),
                clause: "if",
            }
        );
    }

    #[test]
    fn an_error_in_a_later_condition_is_the_build_error() {
        let error = If::when(Expr::param("a"))
            .then(Block::new())
            .else_if(Expr::field("a..b"), Block::new())
            .build()
            .unwrap_err();
        assert!(matches!(error, QueryError::EmptyName { clause: "if", .. }));
    }

    #[test]
    fn an_error_in_a_branch_is_the_build_error() {
        let error = If::when(Expr::param("a"))
            .then(Block::new())
            .else_if(Expr::param("b"), Throw::new(Expr::param("qb_9")))
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::ReservedPrefix {
                name: "qb_9".to_string(),
                prefix: "qb_".to_string(),
            }
        );
    }

    #[test]
    fn a_cloned_if_builds_the_same_query_twice() {
        let statement = If::when(Expr::param("a")).then(Expr::value("hunter2"));
        assert_eq!(
            statement.clone().build().unwrap(),
            statement.build().unwrap()
        );
    }

    #[test]
    fn debug_redacts_bound_values() {
        let statement = If::when(Expr::field("password").eq("hunter2"))
            .then(Throw::new("hunter3"))
            .else_if(Expr::param("b"), Expr::value("hunter4"));
        let debug = format!("{statement:?}");
        assert!(debug.starts_with("If { branches: ["), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter"), "{debug}");
        assert!(!format!("{statement:#?}").contains("hunter"));
    }

    #[test]
    fn if_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<If>();
    }
}

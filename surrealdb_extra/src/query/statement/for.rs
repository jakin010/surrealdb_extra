use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{Block, BuildOptions, Expr, IntoExpr, Query, QueryError, Statement};

/// A `FOR` statement: renders `FOR $name IN iterable { .. }`.
///
/// The body runs once for each element of the iterable, an array, a range
/// or a subquery, with `$name` set to that element. [`Break`](crate::query::Break)
/// stops the loop and [`Continue`](crate::query::Continue) skips to the next
/// element. The statement gives `NONE`, or the value of a
/// [`Return`](crate::query::Return) in its body, which also stops the loop.
/// `$name` is set only inside the body:
/// after the loop, an outer variable of the same name holds its old value
/// again.
///
/// The name follows [`Let`](crate::query::Let)'s rules: it renders bare when
/// it matches `[A-Za-z_][A-Za-z0-9_]*` and in backticks otherwise
/// (`` $`odd name` ``).
///
/// A `For` is a [`Statement`], not an expression: it can't be a value
/// inside another statement. `Debug` prints each bound value as
/// `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Block, Break, Continue, Create, Expr, For, If};
///
/// let query = For::new("n", vec![1, 2, 3, 4], Block::new()
///     .statement(If::when(Expr::param("n").eq(2)).then(Continue))
///     .statement(If::when(Expr::param("n").eq(4)).then(Break))
///     .statement(Create::new("counter").set("amount", Expr::param("n"))))
/// .build()?;
/// assert_eq!(
///     query.sql(),
///     "FOR $n IN $qb_0 { IF $n = $qb_1 { CONTINUE }; IF $n = $qb_2 { BREAK }; \
///      CREATE counter SET amount = $n }"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct For {
    name: String,
    iterable: Expr,
    body: Block,
}

impl For {
    /// A loop over `iterable` that runs `body` with `$name` set to each
    /// element.
    ///
    /// `build` fails with [`QueryError::EmptyName`] for an empty name, with
    /// [`QueryError::ReservedPrefix`] for a name starting with `qb_` or the
    /// [`BuildOptions::prefix`] of the build, with
    /// [`QueryError::ProtectedVariable`] for `access`, `auth`, `token` or
    /// `session`, and with [`QueryError::LetShadowsBinding`] when a raw
    /// fragment of the same query binds the name.
    #[must_use]
    pub fn new(name: impl Into<String>, iterable: impl IntoExpr, body: impl Into<Block>) -> Self {
        Self {
            name: name.into(),
            iterable: iterable.into_expr(),
            body: body.into(),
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

impl Sealed for For {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("FOR ");
        writer.push_variable_name(&self.name, "for")?;
        writer.push_str(" IN ");
        self.iterable.render(writer, "for")?;
        writer.push_str(" ");
        self.body.render(writer)
    }
}

impl Statement for For {}

impl fmt::Debug for For {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("For")
            .field("name", &self.name)
            .field("iterable", &self.iterable)
            .field("body", &self.body)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::sql_writer::PROTECTED_NAMES;
    use crate::query::{Batch, Break, Continue, Create, If, Raw, TopLevelStatement};
    use crate::types::SurrealValue;

    fn sql(statement: For) -> String {
        statement.build().unwrap().sql().to_string()
    }

    fn loop_named(name: &str) -> For {
        For::new(name, Expr::param("list"), Block::new())
    }

    #[test]
    fn a_for_renders_its_name_iterable_and_body() {
        let query = For::new("n", vec![1, 2], Break).build().unwrap();
        assert_eq!(query.sql(), "FOR $n IN $qb_0 { BREAK }");
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&vec![1_i64, 2].into_value())
        );
    }

    #[test]
    fn the_section_6_example_renders_and_binds_in_order() {
        let query = For::new(
            "n",
            vec![1, 2, 3, 4],
            Block::new()
                .statement(If::when(Expr::param("n").eq(2)).then(Continue))
                .statement(If::when(Expr::param("n").eq(4)).then(Break))
                .statement(Create::new("counter").set("amount", Expr::param("n"))),
        )
        .build()
        .unwrap();
        assert_eq!(
            query.sql(),
            "FOR $n IN $qb_0 { IF $n = $qb_1 { CONTINUE }; IF $n = $qb_2 { BREAK }; \
             CREATE counter SET amount = $n }"
        );
        assert_eq!(query.variables().len(), 3);
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&vec![1_i64, 2, 3, 4].into_value())
        );
        assert_eq!(query.variables().get("qb_1"), Some(&2_i64.into_value()));
        assert_eq!(query.variables().get("qb_2"), Some(&4_i64.into_value()));
    }

    #[test]
    fn an_empty_body_renders_empty_braces() {
        assert_eq!(sql(loop_named("n")), "FOR $n IN $list {}");
    }

    #[test]
    fn a_subquery_iterable_renders_in_parentheses() {
        let iterable = crate::query::Select::value(Expr::field("v")).from("p");
        assert_eq!(
            sql(For::new("n", iterable, Continue)),
            "FOR $n IN (SELECT VALUE v FROM p) { CONTINUE }"
        );
    }

    #[test]
    fn a_nested_for_numbers_its_values_on() {
        let inner = For::new("m", vec![3], Break);
        let query = For::new("n", vec![1], inner).build().unwrap();
        assert_eq!(query.sql(), "FOR $n IN $qb_0 { FOR $m IN $qb_1 { BREAK } }");
    }

    #[test]
    fn identifier_names_stay_bare_even_as_keywords() {
        for name in ["n", "value", "SELECT", "_x1", "QB_x", "Auth"] {
            assert_eq!(
                sql(loop_named(name)),
                format!("FOR ${name} IN $list {{}}"),
                "{name}"
            );
        }
    }

    #[test]
    fn other_names_render_in_backticks_with_escapes() {
        for (name, expected) in [
            ("odd name", "FOR $`odd name` IN $list {}"),
            ("1a", "FOR $`1a` IN $list {}"),
            ("a`b", "FOR $`a\\`b` IN $list {}"),
        ] {
            assert_eq!(sql(loop_named(name)), expected, "{name}");
        }
    }

    #[test]
    fn an_empty_name_fails_naming_for() {
        let error = loop_named("").build().unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyName {
                kind: "variable name",
                input: String::new(),
                clause: "for",
            }
        );
        assert_eq!(error.to_string(), "empty variable name in `for`");
    }

    #[test]
    fn a_name_with_the_generated_prefix_is_reserved() {
        for name in ["qb_", "qb_x", "qb_0"] {
            assert_eq!(
                loop_named(name).build().unwrap_err(),
                QueryError::ReservedPrefix {
                    name: name.to_string(),
                    prefix: "qb_".to_string(),
                }
            );
        }
    }

    #[test]
    fn a_name_with_the_build_prefix_is_reserved() {
        let error = loop_named("adult_x")
            .build_with(BuildOptions::new().prefix("adult"))
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::ReservedPrefix {
                name: "adult_x".to_string(),
                prefix: "adult_".to_string(),
            }
        );
        assert!(error.to_string().contains("adult_"), "{error}");
        assert!(loop_named("adult_x").build().is_ok());
    }

    #[test]
    fn each_protected_name_fails_naming_the_variable() {
        for name in PROTECTED_NAMES {
            assert_eq!(
                loop_named(name).build().unwrap_err(),
                QueryError::ProtectedVariable {
                    name: name.to_string()
                }
            );
        }
    }

    #[test]
    fn a_raw_fragment_binding_the_loop_name_is_a_let_shadows_binding() {
        let shadowed = |statement: For| {
            matches!(
                statement.build(),
                Err(QueryError::LetShadowsBinding { name }) if name == "n"
            )
        };
        assert!(shadowed(For::new(
            "n",
            Raw::new("$n").bind("n", vec![1]),
            Block::new()
        )));
        assert!(shadowed(For::new(
            "n",
            Expr::param("list"),
            Raw::new("RETURN $n").bind("n", 1)
        )));
    }

    #[test]
    fn a_raw_fragment_binding_another_name_builds() {
        let query = For::new("n", Raw::new("$list").bind("list", vec![1]), Block::new())
            .build()
            .unwrap();
        assert_eq!(query.sql(), "FOR $n IN $list {}");
    }

    #[test]
    fn a_for_is_a_statement() {
        fn assert_statement<T: Statement + TopLevelStatement>() {}
        assert_statement::<For>();
        let _ = Block::from(For::new("n", Expr::param("list"), Block::new()));
        let batch = Batch::new()
            .statement(For::new("n", Expr::param("list"), Block::new()))
            .build()
            .unwrap();
        assert!(batch.sql().starts_with("FOR"), "{}", batch.sql());
    }

    #[test]
    fn a_cloned_for_builds_the_same_query_twice() {
        let statement = For::new("n", vec!["secret"], Break);
        assert_eq!(
            statement.clone().build().unwrap(),
            statement.build().unwrap()
        );
    }

    #[test]
    fn debug_shows_the_name_and_redacts_bound_values() {
        let statement = For::new(
            "n",
            vec!["hunter2"],
            Create::new("log").set("note", "hunter3"),
        );
        let debug = format!("{statement:?}");
        assert!(debug.starts_with("For { name: \"n\""), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(!debug.contains("hunter3"), "{debug}");
        assert!(!format!("{statement:#?}").contains("hunter"));
    }

    #[test]
    fn a_for_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + std::fmt::Debug>() {}
        assert_send_sync::<For>();
    }
}

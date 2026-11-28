use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Expr, IntoExpr, Query, QueryError, Statement};
use crate::types::{Kind, ToSql};

/// A `LET` statement: renders `LET $name = value`, or
/// `LET $name: kind = value` with a kind.
///
/// A top-level `LET` sets the variable until the end of the query, so later
/// statements of a batch or a transaction can read it with
/// [`Expr::param`]. A `LET` inside a [`Block`](crate::query::Block) sets it
/// only until the end of that block: after the `IF`, the variable is `NONE`.
/// With a kind, SurrealDB checks the value against it and
/// fails with "couldn't coerce value" when it doesn't fit.
///
/// The name renders bare when it matches `[A-Za-z_][A-Za-z0-9_]*`, keyword
/// or not (`$value`), and in backticks otherwise (`` $`odd name` ``). A
/// builder such as a `Create` as the value renders in parentheses, and its
/// values number on from the outer query's.
///
/// A `Let` is a [`Statement`], not an expression: it can't be a value
/// inside another statement.
///
/// An [`If`](crate::query::If) as the value can't end a branch with a
/// [`Return`](crate::query::Return): SurrealDB would end the `LET` itself
/// and leave the variable `NONE`, so building fails with
/// [`QueryError::ReturnInValue`](crate::query::QueryError::ReturnInValue).
/// End the branch with the value instead.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Create, Let};
/// use surrealdb_extra::types::{Kind, RecordId};
///
/// let query = Let::new("limit", 5).kind(Kind::Int).build()?;
/// assert_eq!(query.sql(), "LET $limit: int = $qb_0");
///
/// let query = Let::new("user", Create::new(RecordId::new("person", "tobie"))).build()?;
/// assert_eq!(query.sql(), "LET $user = (CREATE $qb_0)");
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct Let {
    name: String,
    kind: Option<Kind>,
    value: Expr,
}

impl Let {
    /// A `LET` that sets the variable `name` to a value, a parameter, any
    /// expression or a builder.
    ///
    /// `build` fails with [`QueryError::EmptyName`] for an empty name, with
    /// [`QueryError::ReservedPrefix`] for a name starting with `qb_` or the
    /// [`BuildOptions::prefix`] of the build, with
    /// [`QueryError::ProtectedVariable`] for `access`, `auth`, `token` or
    /// `session`, and with [`QueryError::LetShadowsBinding`] when a raw
    /// fragment of the same query binds the name, anywhere in the query,
    /// also when the `LET` sits in a block that the fragment is outside.
    #[must_use]
    pub fn new(name: impl Into<String>, value: impl IntoExpr) -> Self {
        Self {
            name: name.into(),
            kind: None,
            value: value.into_expr(),
        }
    }

    /// `: kind`, the type SurrealDB checks the value against, such as
    /// `Kind::Int` for `int`. Replaces an earlier kind.
    #[must_use]
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = Some(kind);
        self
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

impl Sealed for Let {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("LET ");
        writer.push_variable_name(&self.name, "let")?;
        if let Some(kind) = &self.kind {
            writer.push_str(": ");
            writer.push_str(&kind.to_sql());
        }
        writer.push_str(" = ");
        self.value.render(writer, "let")
    }
}

impl Statement for Let {}

impl fmt::Debug for Let {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Let")
            .field("name", &self.name)
            .field("kind", &self.kind.as_ref().map(ToSql::to_sql))
            .field("value", &self.value)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::sql_writer::PROTECTED_NAMES;
    use crate::query::{Create, Raw, Select};
    use crate::types::{RecordId, SurrealValue, Value};

    fn sql(statement: Let) -> String {
        statement.build().unwrap().sql().to_string()
    }

    fn variable(query: &Query, name: &str) -> Value {
        query.variables().get(name).unwrap().clone()
    }

    #[test]
    fn a_value_is_bound_and_a_single_let_has_no_trailing_semicolon() {
        let query = Let::new("limit", 5).build().unwrap();
        assert_eq!(query.sql(), "LET $limit = $qb_0");
        assert_eq!(query.variables().len(), 1);
        assert_eq!(variable(&query, "qb_0"), 5_i64.into_value());
    }

    #[test]
    fn a_kind_renders_between_the_name_and_the_value() {
        assert_eq!(
            sql(Let::new("limit", 5).kind(Kind::Int)),
            "LET $limit: int = $qb_0"
        );
        assert_eq!(
            sql(Let::new("ids", vec![1_i64]).kind(Kind::Array(Box::new(Kind::Int), None))),
            "LET $ids: array<int> = $qb_0"
        );
        assert_eq!(
            sql(Let::new("v", 1).kind(Kind::Either(vec![Kind::Int, Kind::String]))),
            "LET $v: int | string = $qb_0"
        );
    }

    #[test]
    fn a_later_kind_replaces_an_earlier_one() {
        assert_eq!(
            sql(Let::new("v", 1).kind(Kind::String).kind(Kind::Int)),
            "LET $v: int = $qb_0"
        );
    }

    #[test]
    fn none_and_null_render_as_keywords() {
        assert_eq!(
            sql(Let::new("x", Expr::none()).kind(Kind::None)),
            "LET $x: none = NONE"
        );
        assert_eq!(
            sql(Let::new("y", Expr::null()).kind(Kind::Null)),
            "LET $y: null = NULL"
        );
        let query = Let::new("z", None::<i64>).build().unwrap();
        assert_eq!(query.sql(), "LET $z = NONE");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn a_builder_value_renders_in_parentheses_numbering_on() {
        let query = Let::new(
            "user",
            Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"),
        )
        .build()
        .unwrap();
        assert_eq!(query.sql(), "LET $user = (CREATE $qb_0 SET name = $qb_1)");
        assert_eq!(
            variable(&query, "qb_0"),
            RecordId::new("person", "tobie").into_value()
        );
        assert_eq!(variable(&query, "qb_1"), "Tobie".to_string().into_value());
    }

    #[test]
    fn an_expression_value_renders_as_it_does_anywhere() {
        let query = Let::new("n", Expr::param("a") + 1).build().unwrap();
        assert_eq!(query.sql(), "LET $n = $a + $qb_0");
        assert_eq!(
            sql(Let::new(
                "names",
                Select::value(Expr::field("name")).from("person")
            )),
            "LET $names = (SELECT VALUE name FROM person)"
        );
    }

    #[test]
    fn identifier_names_stay_bare_even_as_keywords() {
        for name in ["value", "SELECT", "limit", "_x1", "QB_x", "Auth", "tokens"] {
            assert_eq!(
                sql(Let::new(name, 1)),
                format!("LET ${name} = $qb_0"),
                "{name}"
            );
        }
    }

    #[test]
    fn other_names_render_in_backticks_with_escapes() {
        for (name, expected) in [
            ("odd name", "LET $`odd name` = $qb_0"),
            ("a-b", "LET $`a-b` = $qb_0"),
            ("1a", "LET $`1a` = $qb_0"),
            ("a`b", "LET $`a\\`b` = $qb_0"),
            ("a\\b", "LET $`a\\\\b` = $qb_0"),
        ] {
            assert_eq!(sql(Let::new(name, 1)), expected, "{name}");
        }
    }

    #[test]
    fn an_empty_name_fails_naming_let() {
        let error = Let::new("", 1).build().unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyName {
                kind: "variable name",
                input: String::new(),
                clause: "let",
            }
        );
        assert_eq!(error.to_string(), "empty variable name in `let`");
    }

    #[test]
    fn a_name_with_the_generated_prefix_is_reserved() {
        for name in ["qb_", "qb_x", "qb_0", "qb_odd name"] {
            let error = Let::new(name, 1).build().unwrap_err();
            assert_eq!(
                error,
                QueryError::ReservedPrefix {
                    name: name.to_string(),
                    prefix: "qb_".to_string(),
                }
            );
            assert!(error.to_string().contains(&format!("`{name}`")));
        }
    }

    #[test]
    fn each_protected_name_fails_naming_the_variable() {
        for name in PROTECTED_NAMES {
            let error = Let::new(name, 1).build().unwrap_err();
            assert_eq!(
                error,
                QueryError::ProtectedVariable {
                    name: name.to_string()
                }
            );
            assert_eq!(
                error.to_string(),
                format!("variable `{name}` is protected and can't be set with `LET`")
            );
        }
    }

    #[test]
    fn a_protected_name_may_still_be_read_in_the_value() {
        assert_eq!(sql(Let::new("me", Expr::param("auth"))), "LET $me = $auth");
    }

    #[test]
    fn a_raw_value_binding_the_let_name_is_a_let_shadows_binding() {
        let error = Let::new("x", Raw::new("$x + 1").bind("x", 1))
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::LetShadowsBinding {
                name: "x".to_string()
            }
        );
        assert_eq!(
            error.to_string(),
            "variable `x` is set by `LET` and also bound by a raw fragment"
        );
    }

    #[test]
    fn a_raw_value_binding_another_name_builds() {
        let query = Let::new("x", Raw::new("$y + 1").bind("y", 1))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "LET $x = $y + 1");
        assert_eq!(variable(&query, "y"), 1_i64.into_value());
    }

    #[test]
    fn a_raw_value_binding_the_let_name_deep_inside_is_a_let_shadows_binding() {
        let value = Expr::value(1) + Raw::new("$x").bind("x", 2);
        assert!(matches!(
            Let::new("x", value).build(),
            Err(QueryError::LetShadowsBinding { name }) if name == "x"
        ));
    }

    #[test]
    fn a_cloned_let_builds_the_same_query_twice() {
        let statement = Let::new("secret", "hunter2").kind(Kind::String);
        assert_eq!(
            statement.clone().build().unwrap(),
            statement.build().unwrap()
        );
    }

    #[test]
    fn debug_shows_the_name_and_kind_and_redacts_bound_values() {
        let statement = Let::new("password", "hunter2").kind(Kind::String);
        let debug = format!("{statement:?}");
        assert!(
            debug.starts_with("Let { name: \"password\", kind: Some(\"string\"), value: "),
            "{debug}"
        );
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(!format!("{statement:#?}").contains("hunter2"));

        let inlined = format!("{:?}", Let::new("x", Expr::inline(42)));
        assert!(inlined.contains("42"), "{inlined}");
    }

    #[test]
    fn let_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Let>();
    }
}

use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Expr, IntoExpr, Query, QueryError, Statement};

/// A `THROW` statement: renders `THROW value` and fails with an error.
///
/// SurrealDB accepts any value, objects included, and returns the error
/// "An error occurred: " followed by the value. Inside a transaction it
/// fails the transaction. In a query without a transaction it fails only its
/// own result: the later statements still run and keep their changes. A
/// builder such as a `Select` as the value renders in parentheses.
///
/// A `Throw` is a [`Statement`], not an expression: it can't be a value
/// inside another statement.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Expr, Throw};
///
/// let query = Throw::new("insufficient funds").build()?;
/// assert_eq!(query.sql(), "THROW $qb_0");
///
/// let query = Throw::new(Expr::param("error")).build()?;
/// assert_eq!(query.sql(), "THROW $error");
/// assert!(query.variables().is_empty());
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct Throw {
    value: Expr,
}

impl Throw {
    /// A `THROW` of a value, a parameter or any expression.
    #[must_use]
    pub fn new(value: impl IntoExpr) -> Self {
        Self {
            value: value.into_expr(),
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

impl Sealed for Throw {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("THROW ");
        self.value.render(writer, "throw")
    }
}

impl Statement for Throw {}

impl fmt::Debug for Throw {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Throw")
            .field("value", &self.value)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Raw, Select};
    use crate::types::{SurrealValue, Value, object};

    fn variable(query: &Query, name: &str) -> Value {
        query.variables().get(name).unwrap().clone()
    }

    #[test]
    fn a_string_is_bound_as_the_first_variable() {
        let query = Throw::new("insufficient funds").build().unwrap();
        assert_eq!(query.sql(), "THROW $qb_0");
        assert_eq!(query.variables().len(), 1);
        assert_eq!(variable(&query, "qb_0"), "insufficient funds".into_value());
    }

    #[test]
    fn a_parameter_renders_by_name_with_no_variables() {
        let query = Throw::new(Expr::param("error")).build().unwrap();
        assert_eq!(query.sql(), "THROW $error");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn an_object_is_bound_as_one_variable() {
        let query = Throw::new(object! { code: 42_i64 }).build().unwrap();
        assert_eq!(query.sql(), "THROW $qb_0");
        assert_eq!(
            variable(&query, "qb_0"),
            object! { code: 42_i64 }.into_value()
        );
    }

    #[test]
    fn an_expression_renders_without_parentheses() {
        let query = Throw::new(Expr::value("code ") + Expr::param("code"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "THROW $qb_0 + $code");
    }

    #[test]
    fn a_builder_value_renders_in_parentheses() {
        let query = Throw::new(
            Select::value(Expr::field("name"))
                .from("person")
                .condition(Expr::field("age").lt(18)),
        )
        .build()
        .unwrap();
        assert_eq!(
            query.sql(),
            "THROW (SELECT VALUE name FROM person WHERE age < $qb_0)"
        );
    }

    #[test]
    fn a_raw_value_renders_as_written() {
        let query = Throw::new(Raw::new("'boom'")).build().unwrap();
        assert_eq!(query.sql(), "THROW 'boom'");
    }

    #[test]
    fn an_empty_parameter_name_fails_naming_throw() {
        let error = Throw::new(Expr::param("")).build().unwrap_err();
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
    fn an_empty_field_name_fails_naming_throw() {
        let error = Throw::new(Expr::field("a..b")).build().unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyName {
                clause: "throw",
                ..
            }
        ));
    }

    #[test]
    fn a_reserved_parameter_name_fails() {
        let error = Throw::new(Expr::param("qb_0")).build().unwrap_err();
        assert_eq!(
            error,
            QueryError::ReservedPrefix {
                name: "qb_0".to_string(),
                prefix: "qb_".to_string(),
            }
        );
    }

    #[test]
    fn a_cloned_throw_builds_the_same_query_twice() {
        let throw = Throw::new("hunter2");
        let first = throw.clone().build().unwrap();
        let second = throw.build().unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn debug_redacts_the_bound_value() {
        let throw = Throw::new(object! { secret: "hunter2" });
        let debug = format!("{throw:?}");
        assert!(debug.starts_with("Throw { value: "), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(!format!("{throw:#?}").contains("hunter2"));
    }

    #[test]
    fn debug_shows_a_parameter_name() {
        let debug = format!("{:?}", Throw::new(Expr::param("error")));
        assert!(debug.contains("error"), "{debug}");
    }

    #[test]
    fn throw_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Throw>();
    }
}

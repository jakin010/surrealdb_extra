use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::sealed::Sealed;
use crate::query::{Block, BuildOptions, Expr, IntoExpr, Query, QueryError, Statement};

/// A `FOR` statement: renders `FOR $name IN iterable { .. }`.
///
/// A `For` is a [`Statement`], not an expression. `Debug` prints each
/// bound value as `<redacted>`.
#[derive(Clone)]
pub struct For {
    name: String,
    iterable: Expr,
    body: Block,
}

impl For {
    /// A loop over `iterable` that runs `body` with `$name` set to each
    /// element.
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
    use crate::query::{Batch, Break, TopLevelStatement};

    #[test]
    fn a_for_renders_its_name_iterable_and_body() {
        let query = For::new("n", vec![1, 2], Break).build().unwrap();
        assert_eq!(query.sql(), "FOR $n IN $qb_0 { BREAK }");
    }

    #[test]
    fn an_empty_name_fails_naming_for() {
        let error = For::new("", Expr::param("list"), Block::new())
            .build()
            .unwrap_err();
        assert!(matches!(error, QueryError::EmptyName { clause: "for", .. }));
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
    fn a_for_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + std::fmt::Debug>() {}
        assert_send_sync::<For>();
    }
}

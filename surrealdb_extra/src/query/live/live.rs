use std::fmt;

use super::LiveFields;
use super::live_fields::LiveProjection;
use crate::query::sql_writer::SqlWriter;
use crate::query::top_level_statement::sealed::Sealed;
use crate::query::{
    BuildOptions, IntoExpr, Query, QueryError, Selection, TableRef, TopLevelStatement,
};

/// A `LIVE SELECT` statement: watches a table and sends a notification for
/// each change.
///
/// A `Live` is a [`TopLevelStatement`], not a
/// [`Statement`](crate::query::Statement): a batch or a transaction takes
/// it, a block or a subquery doesn't. `Debug` prints each bound value as
/// `<redacted>`.
#[derive(Clone)]
pub struct Live {
    projection: LiveProjection,
    table: TableRef,
}

impl Live {
    /// Sends every field: `LIVE SELECT *`.
    #[must_use]
    pub fn all() -> LiveFields {
        LiveFields::new(LiveProjection::Fields(vec![Selection::all()]))
    }

    /// Sends the listed fields: `LIVE SELECT a, b`. An empty list makes
    /// `build` fail with [`QueryError::EmptyList`].
    #[must_use]
    pub fn fields<I>(selections: I) -> LiveFields
    where
        I: IntoIterator,
        I::Item: Into<Selection>,
    {
        LiveFields::new(LiveProjection::Fields(
            selections.into_iter().map(Into::into).collect(),
        ))
    }

    /// Sends one expression's value: `LIVE SELECT VALUE e`.
    #[must_use]
    pub fn value(expr: impl IntoExpr) -> LiveFields {
        LiveFields::new(LiveProjection::Value(expr.into_expr()))
    }

    /// Sends each change as a JSON Patch: `LIVE SELECT DIFF`.
    #[must_use]
    pub fn diff() -> LiveFields {
        LiveFields::new(LiveProjection::Diff)
    }

    pub(super) fn new(projection: LiveProjection, table: TableRef) -> Self {
        Self { projection, table }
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

impl Sealed for Live {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("LIVE SELECT ");
        self.projection.render(writer)?;
        writer.push_str(" FROM ");
        self.table.render(writer, "live")
    }
}

impl TopLevelStatement for Live {}

impl fmt::Debug for Live {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Live")
            .field("projection", &self.projection)
            .field("table", &self.table)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Batch, Expr, Transaction};

    #[test]
    fn each_projection_renders() {
        let cases = [
            (Live::all(), "LIVE SELECT * FROM person"),
            (
                Live::fields([Selection::field("name")]),
                "LIVE SELECT name FROM person",
            ),
            (
                Live::value(Expr::field("name")),
                "LIVE SELECT VALUE name FROM person",
            ),
            (Live::diff(), "LIVE SELECT DIFF FROM person"),
        ];
        for (fields, expected) in cases {
            assert_eq!(fields.from("person").build().unwrap().sql(), expected);
        }
    }

    #[test]
    fn a_param_table_renders_as_a_parameter() {
        let query = Live::all().from(TableRef::param("t")).build().unwrap();
        assert_eq!(query.sql(), "LIVE SELECT * FROM $t");
    }

    #[test]
    fn an_empty_table_name_fails_naming_live() {
        let error = Live::all().from("").build().unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyName { clause: "live", .. }
        ));
    }

    #[test]
    fn a_live_is_a_top_level_statement() {
        fn assert_top_level<T: TopLevelStatement>() {}
        assert_top_level::<Live>();
        let batch = Batch::new()
            .statement(Live::all().from("person"))
            .build()
            .unwrap();
        assert!(
            batch.sql().starts_with("LIVE SELECT * FROM person"),
            "{}",
            batch.sql()
        );
        let _ = Transaction::begin()
            .statement(Live::all().from("person"))
            .commit();
    }

    #[test]
    fn debug_redacts_bound_values() {
        let live = Live::value(Expr::value("hunter2")).from("person");
        let debug = format!("{live:?}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(!format!("{:?}", Live::value("hunter2")).contains("hunter2"));
    }

    #[test]
    fn live_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + fmt::Debug>() {}
        assert_send_sync::<Live>();
        assert_send_sync::<LiveFields>();
    }
}

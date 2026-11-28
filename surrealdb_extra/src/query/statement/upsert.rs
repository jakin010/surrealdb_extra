use std::fmt;
use std::marker::PhantomData;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    BuildOptions, DataState, Expr, IntoExpr, IntoTargets, NoData, Query, QueryError, Statement,
    Target,
};

/// An `UPSERT` statement: updates the records that match, or creates one
/// when none does.
///
/// A builder nests in an expression or as a target, in parentheses, its
/// values numbered on from the outer query's. `Debug` prints each bound
/// value as `<redacted>`.
pub struct Upsert<D: DataState = NoData> {
    targets: Vec<Target>,
    state: PhantomData<fn() -> D>,
}

impl Upsert<NoData> {
    /// Upserts one target or a list of them. An empty list makes `build`
    /// fail with [`QueryError::EmptyList`].
    #[must_use]
    pub fn new(targets: impl IntoTargets) -> Self {
        Self {
            targets: targets.into_targets(),
            state: PhantomData,
        }
    }
}

impl<D: DataState> Upsert<D> {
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

impl<D: DataState> Clone for Upsert<D> {
    fn clone(&self) -> Self {
        Self {
            targets: self.targets.clone(),
            state: PhantomData,
        }
    }
}

impl<D: DataState> fmt::Debug for Upsert<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Upsert")
            .field("targets", &self.targets)
            .finish()
    }
}

impl<D: DataState> Sealed for Upsert<D> {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("UPSERT ");
        Target::render_all(&self.targets, writer, "upsert")
    }
}

impl<D: DataState> Statement for Upsert<D> {}

impl<D: DataState + 'static> IntoExpr for Upsert<D> {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl<D: DataState + 'static> From<Upsert<D>> for Target {
    fn from(upsert: Upsert<D>) -> Self {
        Self::from(Expr::from_statement(upsert))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Batch, Block, Select, TopLevelStatement};
    use crate::types::RecordId;

    #[test]
    fn an_upsert_builds_with_its_keyword() {
        let query = Upsert::new(RecordId::new("person", "tobie"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "UPSERT $qb_0");
    }

    #[test]
    fn an_upsert_is_a_statement_an_expression_and_a_target() {
        fn assert_statement<T: Statement + TopLevelStatement + IntoExpr + Into<Target>>() {}
        assert_statement::<Upsert>();
        let nested = Select::all()
            .from(Upsert::new("person"))
            .condition(Expr::field("a").eq(Upsert::new("person")))
            .build()
            .unwrap();
        assert_eq!(
            nested.sql(),
            "SELECT * FROM (UPSERT person) WHERE a = (UPSERT person)"
        );
        let block = Block::from(Upsert::new("person"));
        let batch = Batch::new()
            .statement(Upsert::new("person"))
            .build()
            .unwrap();
        assert_eq!(batch.sql(), "UPSERT person;");
        let _ = block;
    }

    #[test]
    fn upsert_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + fmt::Debug>() {}
        assert_send_sync::<Upsert>();
    }
}

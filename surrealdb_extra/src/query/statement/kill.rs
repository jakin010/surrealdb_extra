use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Expr, Query, QueryError, TopLevelStatement};
use crate::types::Uuid;

/// A `KILL` statement: stops a live query by its id.
///
/// A `Kill` is a [`TopLevelStatement`], not a
/// [`Statement`](crate::query::Statement): a batch or a transaction takes
/// it, a block, an `IF` branch or a subquery doesn't. `Debug` prints a
/// bound id as `<redacted>`.
///
/// SurrealDB checks the id when the query runs: an id that names no live
/// query fails with "Cannot execute KILL statement using id".
///
/// ```
/// use surrealdb_extra::query::Kill;
/// use surrealdb_extra::types::Uuid;
///
/// let query = Kill::new(Uuid::new_v4()).build()?;
/// assert_eq!(query.sql(), "KILL $qb_0");
/// assert_eq!(Kill::param("id").build()?.sql(), "KILL $id");
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct Kill {
    id: Expr,
}

impl Kill {
    /// Stops the live query with this id: `KILL $qb_0`, the id bound.
    #[must_use]
    pub fn new(id: impl Into<Uuid>) -> Self {
        Self {
            id: Expr::value(id.into()),
        }
    }

    /// Stops the live query whose id the parameter holds: `KILL $name`.
    ///
    /// An empty name makes `build` fail with [`QueryError::EmptyName`], and
    /// a name with the generated variables' prefix with
    /// [`QueryError::ReservedPrefix`].
    #[must_use]
    pub fn param(name: impl Into<String>) -> Self {
        Self {
            id: Expr::param(name),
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

impl Sealed for Kill {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("KILL ");
        self.id.render(writer, "kill")
    }
}

impl TopLevelStatement for Kill {}

impl fmt::Debug for Kill {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Kill")
            .field("id", &self.id)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Batch, Transaction};

    #[test]
    fn a_kill_renders_its_id() {
        let query = Kill::new(Uuid::new_v4()).build().unwrap();
        assert_eq!(query.sql(), "KILL $qb_0");
        let query = Kill::param("id").build().unwrap();
        assert_eq!(query.sql(), "KILL $id");
    }

    #[test]
    fn a_kill_is_a_top_level_statement() {
        fn assert_top_level<T: TopLevelStatement>() {}
        assert_top_level::<Kill>();
        let batch = Batch::new().statement(Kill::param("id")).build().unwrap();
        assert!(batch.sql().starts_with("KILL $id"), "{}", batch.sql());
        let _ = Transaction::begin().statement(Kill::param("id")).commit();
    }

    #[test]
    fn debug_redacts_the_bound_id() {
        let id = Uuid::new_v4();
        let debug = format!("{:?}", Kill::new(id));
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains(&id.to_string()), "{debug}");
    }

    #[test]
    fn an_empty_param_name_fails_naming_kill() {
        let error = Kill::param("").build().unwrap_err();
        assert!(
            matches!(error, QueryError::EmptyName { clause: "kill", .. }),
            "{error:?}"
        );
    }

    #[test]
    fn a_param_name_with_the_reserved_prefix_fails() {
        let error = Kill::param("qb_x").build().unwrap_err();
        assert!(
            matches!(&error, QueryError::ReservedPrefix { name, prefix } if name == "qb_x" && prefix == "qb_"),
            "{error:?}"
        );
        let error = Kill::param("app_x")
            .build_with(BuildOptions::new().prefix("app"))
            .unwrap_err();
        assert!(
            matches!(&error, QueryError::ReservedPrefix { name, .. } if name == "app_x"),
            "{error:?}"
        );
    }

    #[test]
    fn a_kill_binds_its_id() {
        let id = Uuid::new_v4();
        let query = Kill::new(id).build().unwrap();
        assert_eq!(query.variables().len(), 1);
    }

    #[test]
    fn kill_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + fmt::Debug>() {}
        assert_send_sync::<Kill>();
    }
}

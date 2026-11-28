use std::fmt;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Query, QueryError, Statement};
use crate::types::{Duration, ToSql};

/// A `SLEEP` statement: renders `SLEEP 500ms`, the duration written as
/// text.
///
/// SurrealDB takes only a duration literal here, not a parameter, so the
/// duration is part of the text and the query has no variables. A zero
/// duration renders `SLEEP 0ns`.
///
/// A `Sleep` is a [`Statement`], not an expression: it can't be a value
/// inside another statement.
///
/// ```
/// use std::time::Duration;
///
/// use surrealdb_extra::query::Sleep;
///
/// let query = Sleep::new(Duration::from_millis(500)).build()?;
/// assert_eq!(query.sql(), "SLEEP 500ms");
/// assert!(query.variables().is_empty());
///
/// let query = Sleep::new(Duration::from_millis(1500)).build()?;
/// assert_eq!(query.sql(), "SLEEP 1s500ms");
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct Sleep {
    duration: Duration,
}

impl Sleep {
    /// A pause of `duration`: a [`std::time::Duration`] or a SurrealDB
    /// [`Duration`].
    #[must_use]
    pub fn new(duration: impl Into<Duration>) -> Self {
        Self {
            duration: duration.into(),
        }
    }

    /// The SurrealQL text, with no variables.
    ///
    /// # Errors
    ///
    /// A `Sleep` has no input that can be wrong, so this succeeds; it returns
    /// a `Result` like every other builder.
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

impl Sealed for Sleep {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("SLEEP ");
        writer.push_str(&self.duration.to_sql());
        Ok(())
    }
}

impl Statement for Sleep {}

impl fmt::Debug for Sleep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Sleep")
            .field("duration", &self.duration)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Batch, Block, Expr, If, TopLevelStatement};

    #[test]
    fn a_sleep_renders_its_duration_as_text() {
        let query = Sleep::new(std::time::Duration::from_millis(500))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "SLEEP 500ms");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn a_duration_with_several_units_renders_each_unit() {
        let query = Sleep::new(std::time::Duration::from_millis(1500))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "SLEEP 1s500ms");
    }

    #[test]
    fn a_zero_duration_renders_zero_nanoseconds() {
        let query = Sleep::new(std::time::Duration::ZERO).build().unwrap();
        assert_eq!(query.sql(), "SLEEP 0ns");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn a_surrealdb_duration_renders_like_a_std_duration() {
        let query = Sleep::new(Duration::from(std::time::Duration::from_secs(90)))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "SLEEP 1m30s");
    }

    #[test]
    fn a_prefix_or_inlined_values_change_nothing() {
        let query = Sleep::new(std::time::Duration::from_millis(10))
            .build_with(BuildOptions::new().prefix("p_"))
            .unwrap();
        assert_eq!(query.sql(), "SLEEP 10ms");
        assert!(query.variables().is_empty());
        let query = Sleep::new(std::time::Duration::from_millis(10))
            .build_with(BuildOptions::new().inline_trusted_values())
            .unwrap();
        assert_eq!(query.sql(), "SLEEP 10ms");
    }

    #[test]
    fn a_cloned_sleep_builds_the_same_query() {
        let sleep = Sleep::new(std::time::Duration::from_secs(2));
        assert_eq!(sleep.clone().build().unwrap(), sleep.build().unwrap());
    }

    #[test]
    fn debug_shows_the_duration() {
        let debug = format!("{:?}", Sleep::new(std::time::Duration::from_secs(1)));
        assert!(debug.starts_with("Sleep { duration: "), "{debug}");
    }

    #[test]
    fn a_sleep_inside_an_if_renders_in_its_block() {
        let query = If::when(Expr::param("go"))
            .then(Sleep::new(std::time::Duration::from_millis(10)))
            .build()
            .unwrap();
        assert!(query.sql().contains("SLEEP 10ms"), "{}", query.sql());
    }

    #[test]
    fn a_sleep_is_a_statement() {
        fn assert_statement<T: Statement + TopLevelStatement>() {}
        assert_statement::<Sleep>();
        let _ = Block::from(Sleep::new(std::time::Duration::from_secs(1)));
        let batch = Batch::new()
            .statement(Sleep::new(std::time::Duration::from_secs(1)))
            .build()
            .unwrap();
        assert!(batch.sql().starts_with("SLEEP"), "{}", batch.sql());
    }

    #[test]
    fn a_sleep_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + std::fmt::Debug>() {}
        assert_send_sync::<Sleep>();
    }
}

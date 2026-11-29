use std::fmt;
use std::sync::Arc;

use crate::query::sql_writer::SqlWriter;
use crate::query::statement::BatchStatement;
use crate::query::statement::Sealed;
use crate::query::{BuildOptions, Query, QueryError, TopLevelStatement};

/// Several statements sent as one query, without a transaction: renders
/// each statement followed by `;`, joined by one space.
///
/// The statements share one variable numbering, so their bound values never
/// clash, and a variable that a top-level [`Let`](crate::query::Let) sets is
/// readable by the statements after it. A `Let` inside a block sets it only
/// until the end of that block.
///
/// Statement `n`, counting from 0, gives result `n` of the response. A
/// `LET` takes a slot too: its result is `NONE`. A
/// [`Statements`](crate::query::Statements) gives one result for each
/// statement it holds, and the count goes through them.
///
/// Every query built on its own numbers its values from `$qb_0`, so two
/// queries chained on one SDK call bind one value over the other. A batch is
/// the safe way to send several builders in one query.
///
/// A `Batch` is not a [`TopLevelStatement`] or a
/// [`Statement`](crate::query::Statement): it can't sit inside another batch,
/// a transaction or a block.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Batch, Create, Expr, Let, Update};
/// use surrealdb_extra::types::RecordId;
///
/// let query = Batch::new()
///     .statement(Let::new(
///         "user",
///         Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"),
///     ))
///     .statement(
///         Update::new(RecordId::new("account", "tobie"))
///             .set("owner", Expr::param("user").part("id")),
///     )
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "LET $user = (CREATE $qb_0 SET name = $qb_1); UPDATE $qb_2 SET owner = $user.id;"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone, Default)]
pub struct Batch {
    statements: Vec<Arc<dyn BatchStatement>>,
}

impl Batch {
    /// A batch with no statements yet. `build` fails until one is added.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a statement after the ones already in the batch.
    #[must_use]
    pub fn statement(
        mut self, statement: impl TopLevelStatement + fmt::Debug + Send + Sync + 'static,
    ) -> Self {
        self.statements.push(Arc::new(statement));
        self
    }

    /// The SurrealQL text and its variables, or the first input that is
    /// wrong.
    ///
    /// Fails with the first [`QueryError`]: [`QueryError::EmptyBatch`] for a
    /// batch with no statements, the error a statement's own `build` gives,
    /// or [`QueryError::LetShadowsBinding`] when a `LET` sets a name that a
    /// raw fragment of any statement binds.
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
        if self.statements.is_empty() {
            return Err(QueryError::EmptyBatch);
        }
        let mut writer = SqlWriter::from_options(options)?;
        for (position, statement) in self.statements.iter().enumerate() {
            if position > 0 {
                writer.push_str(" ");
            }
            Sealed::render(&**statement, &mut writer)?;
            writer.push_str(";");
        }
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

impl fmt::Debug for Batch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Batch")
            .field("statements", &self.statements)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::{Expr, Let, Raw, Select, Throw};
    use crate::types::SurrealValue;

    #[test]
    fn an_empty_batch_fails_to_build() {
        assert_eq!(Batch::new().build().unwrap_err(), QueryError::EmptyBatch);
        assert_eq!(
            Batch::default().build().unwrap_err(),
            QueryError::EmptyBatch
        );
    }

    #[test]
    fn one_statement_ends_with_a_semicolon() {
        let query = Batch::new()
            .statement(Select::all().from("person"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "SELECT * FROM person;");
    }

    #[test]
    fn statements_render_in_order_joined_by_one_space_with_one_numbering() {
        let query = Batch::new()
            .statement(Expr::value(1_i64))
            .statement(Raw::new("$x").bind("x", 5_i64))
            .statement(Throw::new("boom"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "$qb_0; $x; THROW $qb_1;");
        assert_eq!(query.variables().len(), 3);
        assert_eq!(query.variables().get("qb_0"), Some(&1_i64.into_value()));
        assert_eq!(query.variables().get("x"), Some(&5_i64.into_value()));
        assert_eq!(
            query.variables().get("qb_1"),
            Some(&"boom".to_string().into_value())
        );
    }

    #[test]
    fn a_let_and_a_raw_binding_of_one_name_fail_in_either_order() {
        let let_first = Batch::new()
            .statement(Let::new("x", 1_i64))
            .statement(Raw::new("$x").bind("x", 1_i64));
        let raw_first = Batch::new()
            .statement(Raw::new("$x").bind("x", 1_i64))
            .statement(Let::new("x", 1_i64));
        for batch in [let_first, raw_first] {
            assert_eq!(
                batch.build().unwrap_err(),
                QueryError::LetShadowsBinding {
                    name: "x".to_string()
                }
            );
        }
    }

    #[test]
    fn an_error_in_a_later_statement_is_the_build_error() {
        let batch = Batch::new()
            .statement(Expr::value(1_i64))
            .statement(Expr::param(""));
        assert_eq!(
            batch.build().unwrap_err(),
            QueryError::EmptyName {
                kind: "parameter name",
                input: String::new(),
                clause: "statement",
            }
        );
    }

    #[test]
    fn a_clone_builds_the_same_query() {
        let batch = Batch::new()
            .statement(Let::new("v", 1_i64))
            .statement(Expr::param("v"));
        assert_eq!(batch.clone().build().unwrap(), batch.build().unwrap());
    }
}

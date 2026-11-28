use std::fmt;

use crate::query::clause::{Explain, IndexHint, Target};
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    BuildOptions, Expr, IntoExpr, IntoTargets, Query, QueryError, Returning, Statement,
};
use crate::types::{Duration, ToSql};

/// A `DELETE` statement.
///
/// Renders `DELETE [ONLY] targets [WITH NOINDEX | WITH INDEX ..] [WHERE ..]
/// [RETURN ..] [TIMEOUT ..] [EXPLAIN [FULL]]`, with the clauses in that
/// order whatever order the methods are called in. It writes `DELETE`, never
/// the optional `DELETE FROM`. A `DELETE` has no data clause.
///
/// By default SurrealDB returns nothing for a `DELETE`. `RETURN BEFORE`
/// returns the deleted records; `RETURN AFTER` gives `NONE` for each deleted
/// record, since the records are gone. `RETURN VALUE ..` and `RETURN` with
/// fields also read the gone record, so each value or field is `NONE`.
///
/// Used as an expression or a target, it renders in parentheses, and its
/// values number on from the outer query's.
///
/// `Debug` prints each bound value as `<redacted>`.
///
/// ```
/// use std::time::Duration;
///
/// use surrealdb_extra::query::{Delete, Expr, Returning};
///
/// let query = Delete::new("person")
///     .with_noindex()
///     .condition(Expr::field("age").lt(18))
///     .returning(Returning::Before)
///     .timeout(Duration::from_secs(5))
///     .explain()
///     .build()?;
///
/// assert_eq!(
///     query.sql(),
///     "DELETE person WITH NOINDEX WHERE age < $qb_0 RETURN BEFORE TIMEOUT 5s EXPLAIN"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct Delete {
    only: bool,
    targets: Vec<Target>,
    index: Option<IndexHint>,
    condition: Option<Expr>,
    returning: Option<Returning>,
    timeout: Option<Duration>,
    explain: Option<Explain>,
}

impl Delete {
    /// A `DELETE` of one target or a list of them: a table name, a record,
    /// a field path or parameter, or an expression such as an edge
    /// (`Expr::value(record).outgoing("likes")`).
    ///
    /// An empty list makes `build` fail with [`QueryError::EmptyList`].
    #[must_use]
    pub fn new(targets: impl IntoTargets) -> Self {
        Self {
            only: false,
            targets: targets.into_targets(),
            index: None,
            condition: None,
            returning: None,
            timeout: None,
            explain: None,
        }
    }

    /// `DELETE ONLY`: one record back instead of an array. SurrealDB fails
    /// at run time when the statement gives more than one row.
    #[must_use]
    pub fn only(mut self) -> Self {
        self.only = true;
        self
    }

    /// `WITH INDEX a, b`: the indexes the query planner may use. Replaces an
    /// earlier `with_index` or `with_noindex`.
    ///
    /// An empty list or an empty name makes `build` fail, naming
    /// `with index`.
    #[must_use]
    pub fn with_index<I>(mut self, names: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        self.index = Some(IndexHint::names(names));
        self
    }

    /// `WITH NOINDEX`: a table scan, using no index. Replaces an earlier
    /// `with_index`.
    #[must_use]
    pub fn with_noindex(mut self) -> Self {
        self.index = Some(IndexHint::NoIndex);
        self
    }

    /// `WHERE expr`: deletes only the records it holds for. Replaces an
    /// earlier condition.
    #[must_use]
    pub fn condition(mut self, condition: impl IntoExpr) -> Self {
        self.condition = Some(condition.into_expr());
        self
    }

    /// `RETURN ..`: what the statement gives back. Replaces an earlier one.
    #[must_use]
    pub fn returning(mut self, returning: Returning) -> Self {
        self.returning = Some(returning);
        self
    }

    /// `TIMEOUT 5s`, written into the text. Replaces an earlier one.
    #[must_use]
    pub fn timeout(mut self, timeout: impl Into<Duration>) -> Self {
        self.timeout = Some(timeout.into());
        self
    }

    /// `EXPLAIN`: the query plan instead of the result. Replaces an earlier
    /// `explain_full`.
    #[must_use]
    pub fn explain(mut self) -> Self {
        self.explain = Some(Explain::Plain);
        self
    }

    /// `EXPLAIN FULL`: the query plan and the number of rows it fetched.
    /// Replaces an earlier `explain`.
    #[must_use]
    pub fn explain_full(mut self) -> Self {
        self.explain = Some(Explain::Full);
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

impl Sealed for Delete {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("DELETE ");
        if self.only {
            writer.push_str("ONLY ");
        }
        Target::render_all(&self.targets, writer, "delete")?;
        if let Some(index) = &self.index {
            writer.push_str(" ");
            index.render(writer)?;
        }
        if let Some(condition) = &self.condition {
            writer.push_str(" WHERE ");
            condition.render_whole_value(writer, "where")?;
        }
        if let Some(returning) = &self.returning {
            writer.push_str(" ");
            returning.render(writer)?;
        }
        if let Some(timeout) = &self.timeout {
            writer.push_str(" TIMEOUT ");
            writer.push_str(&timeout.to_sql());
        }
        if let Some(explain) = self.explain {
            writer.push_str(" ");
            explain.render(writer);
        }
        Ok(())
    }
}

impl Statement for Delete {}

impl IntoExpr for Delete {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl From<Delete> for Target {
    fn from(delete: Delete) -> Self {
        Self::from(Expr::from_statement(delete))
    }
}

impl fmt::Debug for Delete {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Delete")
            .field("only", &self.only)
            .field("targets", &self.targets)
            .field("index", &self.index)
            .field("condition", &self.condition)
            .field("returning", &self.returning)
            .field("timeout", &self.timeout.as_ref().map(ToSql::to_sql))
            .field("explain", &self.explain)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration as StdDuration;

    use super::*;
    use crate::query::Selection;
    use crate::types::{RecordId, SurrealValue, Value};

    fn sql(delete: Delete) -> String {
        delete.build().unwrap().sql().to_string()
    }

    fn variable(query: &Query, name: &str) -> Value {
        query.variables().get(name).unwrap().clone()
    }

    #[test]
    fn the_section_six_example_renders_exactly_with_one_variable() {
        let query = Delete::new("person")
            .with_noindex()
            .condition(Expr::field("age").lt(18))
            .returning(Returning::Before)
            .timeout(StdDuration::from_secs(5))
            .explain()
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "DELETE person WITH NOINDEX WHERE age < $qb_0 RETURN BEFORE TIMEOUT 5s EXPLAIN"
        );
        assert_eq!(query.variables().len(), 1);
        assert_eq!(variable(&query, "qb_0"), 18_i64.into_value());
    }

    #[test]
    fn a_table_alone_renders_delete_and_the_table() {
        assert_eq!(sql(Delete::new("person")), "DELETE person");
    }

    #[test]
    fn a_table_name_is_escaped() {
        assert_eq!(sql(Delete::new("user-archive")), "DELETE `user-archive`");
    }

    #[test]
    fn a_record_target_is_bound() {
        let query = Delete::new(RecordId::new("person", "tobie"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "DELETE $qb_0");
        assert_eq!(
            variable(&query, "qb_0"),
            RecordId::new("person", "tobie").into_value()
        );
    }

    #[test]
    fn only_comes_before_the_targets() {
        assert_eq!(
            sql(Delete::new(RecordId::new("person", "tobie")).only()),
            "DELETE ONLY $qb_0"
        );
    }

    #[test]
    fn several_targets_join_with_commas_and_number_in_order() {
        let query = Delete::new([
            Target::from("person"),
            Target::from(RecordId::new("user", 1)),
            Target::from(RecordId::new("user", 2)),
        ])
        .explain_full()
        .build()
        .unwrap();
        assert_eq!(query.sql(), "DELETE person, $qb_0, $qb_1 EXPLAIN FULL");
        assert_eq!(
            variable(&query, "qb_1"),
            RecordId::new("user", 2).into_value()
        );
    }

    #[test]
    fn an_edge_can_be_a_target() {
        let query = Delete::new(Expr::value(RecordId::new("person", "tobie")).outgoing("likes"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "DELETE $qb_0->likes");
    }

    #[test]
    fn with_index_names_join_with_commas_and_are_escaped() {
        assert_eq!(
            sql(Delete::new("person").with_index(["idx_age", "idx-name"])),
            "DELETE person WITH INDEX idx_age, `idx-name`"
        );
    }

    #[test]
    fn with_index_and_with_noindex_share_one_slot() {
        assert_eq!(
            sql(Delete::new("person").with_index(["idx_age"]).with_noindex()),
            "DELETE person WITH NOINDEX"
        );
        assert_eq!(
            sql(Delete::new("person").with_noindex().with_index(["idx_age"])),
            "DELETE person WITH INDEX idx_age"
        );
        assert_eq!(
            sql(Delete::new("person").with_index(["a"]).with_index(["b"])),
            "DELETE person WITH INDEX b"
        );
    }

    #[test]
    fn explain_and_explain_full_share_one_slot() {
        assert_eq!(
            sql(Delete::new("person").explain_full().explain()),
            "DELETE person EXPLAIN"
        );
        assert_eq!(
            sql(Delete::new("person").explain().explain_full()),
            "DELETE person EXPLAIN FULL"
        );
    }

    #[test]
    fn single_value_clauses_replace_earlier_calls() {
        let query = Delete::new("person")
            .condition(Expr::field("a").eq(1))
            .condition(Expr::field("b").eq(2))
            .returning(Returning::After)
            .returning(Returning::Diff)
            .timeout(StdDuration::from_secs(1))
            .timeout(StdDuration::from_millis(500))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "DELETE person WHERE b = $qb_0 RETURN DIFF TIMEOUT 500ms"
        );
        assert_eq!(variable(&query, "qb_0"), 2_i64.into_value());
    }

    #[test]
    fn clauses_render_in_grammar_order_whatever_the_call_order() {
        let query = Delete::new("person")
            .explain()
            .timeout(StdDuration::from_secs(5))
            .returning(Returning::Before)
            .condition(Expr::field("age").lt(18))
            .with_noindex()
            .only()
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "DELETE ONLY person WITH NOINDEX WHERE age < $qb_0 RETURN BEFORE TIMEOUT 5s EXPLAIN"
        );
    }

    #[test]
    fn each_return_form_renders() {
        let cases = [
            (Returning::None, "DELETE person RETURN NONE"),
            (Returning::Null, "DELETE person RETURN NULL"),
            (Returning::Diff, "DELETE person RETURN DIFF"),
            (Returning::After, "DELETE person RETURN AFTER"),
            (Returning::Before, "DELETE person RETURN BEFORE"),
            (
                Returning::value(Expr::field("id")),
                "DELETE person RETURN VALUE id",
            ),
            (
                Returning::fields([Selection::field("name"), Selection::field("age").alias("a")]),
                "DELETE person RETURN name, age AS a",
            ),
        ];
        for (returning, expected) in cases {
            assert_eq!(sql(Delete::new("person").returning(returning)), expected);
        }
    }

    #[test]
    fn no_rendered_delete_starts_with_delete_from() {
        let queries = [
            Delete::new("person"),
            Delete::new("person").only(),
            Delete::new(Target::from(Expr::param("from"))),
            Delete::new(["from", "person"]),
        ];
        for delete in queries {
            let sql = sql(delete);
            assert!(sql.starts_with("DELETE "), "{sql}");
            assert!(!sql.starts_with("DELETE FROM"), "{sql}");
        }
    }

    #[test]
    fn a_table_named_from_is_escaped_so_it_is_not_the_from_keyword() {
        assert_eq!(sql(Delete::new("from")), "DELETE `from`");
    }

    #[test]
    fn values_in_return_number_after_the_condition() {
        let query = Delete::new(RecordId::new("person", 1))
            .condition(Expr::field("age").gt(1))
            .returning(Returning::value(Expr::field("age") + 2))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "DELETE $qb_0 WHERE age > $qb_1 RETURN VALUE age + $qb_2"
        );
    }

    #[test]
    fn an_empty_target_list_fails_naming_delete() {
        let error = Delete::new(Vec::<Target>::new()).build().unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "delete" });
    }

    #[test]
    fn an_empty_table_name_fails_naming_delete() {
        let error = Delete::new("").build().unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyName {
                kind: "table name",
                input: String::new(),
                clause: "delete",
            }
        );
    }

    #[test]
    fn an_empty_with_index_list_fails_naming_with_index() {
        let error = Delete::new("person")
            .with_index(Vec::<String>::new())
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyList {
                clause: "with index"
            }
        );
        assert_eq!(
            error.to_string(),
            "empty list in `with index`, which needs at least one item"
        );
    }

    #[test]
    fn an_empty_index_name_fails_naming_with_index() {
        let error = Delete::new("person")
            .with_index(["idx_age", ""])
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyName {
                kind: "index name",
                input: String::new(),
                clause: "with index",
            }
        );
    }

    #[test]
    fn an_empty_field_in_the_condition_fails_naming_where() {
        let error = Delete::new("person")
            .condition(Expr::field("a..b").eq(1))
            .build()
            .unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyName {
                clause: "where",
                ..
            }
        ));
    }

    #[test]
    fn an_empty_return_list_fails_naming_return() {
        let error = Delete::new("person")
            .returning(Returning::fields(Vec::<Selection>::new()))
            .build()
            .unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "return" });
    }

    #[test]
    fn a_cloned_delete_builds_the_same_query_twice() {
        let delete = Delete::new(RecordId::new("person", "tobie"))
            .condition(Expr::field("secret").eq("hunter2"))
            .returning(Returning::Before);
        let first = delete.clone().build().unwrap();
        let second = delete.build().unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn debug_shows_the_clauses_and_redacts_bound_values() {
        let delete = Delete::new(RecordId::new("person", "tobie"))
            .only()
            .with_index(["idx_age"])
            .condition(Expr::field("secret").eq("hunter2"))
            .returning(Returning::value(Expr::value("hidden-value")))
            .timeout(StdDuration::from_secs(5))
            .explain_full();
        let debug = format!("{delete:?}");
        assert!(
            debug.starts_with("Delete { only: true, targets: ["),
            "{debug}"
        );
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(debug.contains("idx_age"), "{debug}");
        assert!(debug.contains("secret"), "{debug}");
        assert!(debug.contains("\"5s\""), "{debug}");
        assert!(debug.contains("Full"), "{debug}");
        assert!(!debug.contains("tobie"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(!debug.contains("hidden-value"), "{debug}");
        assert!(!format!("{delete:#?}").contains("hunter2"));
    }

    #[test]
    fn a_delete_as_an_expression_renders_in_parentheses_numbering_on() {
        let outer = Expr::value(1)
            + Delete::new(RecordId::new("person", 1))
                .returning(Returning::value(Expr::field("age")));
        let mut writer = SqlWriter::new();
        outer.render(&mut writer, "where").unwrap();
        let query = writer.finish();
        assert_eq!(query.sql(), "$qb_0 + (DELETE $qb_1 RETURN VALUE age)");
        assert_eq!(
            variable(&query, "qb_1"),
            RecordId::new("person", 1).into_value()
        );
    }

    #[test]
    fn a_delete_as_a_target_renders_in_parentheses_numbering_on() {
        let inner = Delete::new("person")
            .condition(Expr::field("age").lt(18))
            .returning(Returning::Before);
        let query = Delete::new([
            Target::from(RecordId::new("person", 1)),
            Target::from(inner),
        ])
        .build()
        .unwrap();
        assert_eq!(
            query.sql(),
            "DELETE $qb_0, (DELETE person WHERE age < $qb_1 RETURN BEFORE)"
        );
    }

    #[test]
    fn delete_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Delete>();
    }
}

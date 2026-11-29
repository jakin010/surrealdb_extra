use std::fmt;
use std::marker::PhantomData;

use crate::query::clause::{Assignment, Data, Explain, IndexHint};
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    Assign, BuildOptions, DataState, Document, Expr, Field, IntoExpr, IntoTargets, NoData, Query,
    QueryError, Returning, Statement, Target, Unset,
};
use crate::types::{Duration, ToSql};

/// An `UPSERT` statement: updates the records that match, or creates one
/// when none does.
///
/// ```text
/// UPSERT [ONLY] targets [WITH NOINDEX | WITH INDEX ..] [data] [WHERE ..]
///     [RETURN ..] [TIMEOUT ..] [EXPLAIN [FULL]]
/// ```
///
/// Clauses can be called in any order and render in this order. Repeated
/// `set*` or `unset` calls add to their clause; every other clause
/// replaces an earlier call.
///
/// A `WHERE` that matches no record doesn't stop the statement: on a table
/// target, `UPSERT person SET a = 1 WHERE a = 5` creates a record with
/// `a = 1` when no record has `a = 5`. On a record id target the record is
/// created when it doesn't exist.
///
/// The data clause is part of the type, `D`:
///
/// - `Upsert<NoData>` offers every data clause: `set`, `set_add`,
///   `set_subtract`, `set_add_unique`, `unset`, `content`, `merge`, `patch`
///   and `replace`. An `UPSERT` without data builds too.
/// - The `set*` methods give `Upsert<Assign>`, which offers only more
///   `set*` calls, adding to the same `SET`.
/// - `unset` gives `Upsert<Unset>`, which offers only more `unset` calls,
///   adding to the same `UNSET`.
/// - `content`, `merge`, `patch` and `replace` give `Upsert<Document>`,
///   which offers no data clause.
///
/// So a second data clause, or `SET` together with `UNSET`, doesn't
/// compile:
///
/// ```compile_fail
/// use surrealdb_extra::query::Upsert;
///
/// let query = Upsert::new("person").set("name", "Tobie").unset(["age"]);
/// ```
///
/// `ONLY` takes any target and the builder doesn't check it: SurrealDB
/// fails at run time when an `ONLY` statement gives more than one row.
///
/// A builder nests in an expression or as a target, in parentheses, its
/// values numbered on from the outer query's. `Debug` prints each bound
/// value as `<redacted>`.
///
/// ```
/// use std::time::Duration;
///
/// use surrealdb_extra::query::{Returning, Upsert};
/// use surrealdb_extra::types::RecordId;
///
/// let query = Upsert::new(RecordId::new("person", "tobie"))
///     .set("name", "Tobie")
///     .set_add("visits", 1)
///     .returning(Returning::After)
///     .timeout(Duration::from_secs(2))
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "UPSERT $qb_0 SET name = $qb_1, visits += $qb_2 RETURN AFTER TIMEOUT 2s"
/// );
/// assert_eq!(query.variables().len(), 3);
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
pub struct Upsert<D: DataState = NoData> {
    only: bool,
    targets: Vec<Target>,
    index: Option<IndexHint>,
    data: Data,
    condition: Option<Expr>,
    returning: Option<Returning>,
    timeout: Option<Duration>,
    explain: Option<Explain>,
    state: PhantomData<fn() -> D>,
}

impl Upsert<NoData> {
    /// Upserts one target or a list of them: tables, records, paths,
    /// parameters, raw fragments or nested statements. An empty list makes
    /// `build` fail with [`QueryError::EmptyList`].
    #[must_use]
    pub fn new(targets: impl IntoTargets) -> Self {
        Self {
            only: false,
            targets: targets.into_targets(),
            index: None,
            data: Data::None,
            condition: None,
            returning: None,
            timeout: None,
            explain: None,
            state: PhantomData,
        }
    }

    /// Sets the field to the value: `SET field = value`. A value that turns
    /// into `NONE` removes the field.
    #[must_use]
    pub fn set(self, field: impl Into<Field>, value: impl IntoExpr) -> Upsert<Assign> {
        self.assign(Assignment::set(field, value))
    }

    /// Adds the value to the field, a number or an array:
    /// `SET field += value`. On a new record the field starts empty.
    #[must_use]
    pub fn set_add(self, field: impl Into<Field>, value: impl IntoExpr) -> Upsert<Assign> {
        self.assign(Assignment::set_add(field, value))
    }

    /// Subtracts the value from the field, a number or an array:
    /// `SET field -= value`.
    #[must_use]
    pub fn set_subtract(self, field: impl Into<Field>, value: impl IntoExpr) -> Upsert<Assign> {
        self.assign(Assignment::set_subtract(field, value))
    }

    /// Adds the value to the array field unless it holds it already:
    /// `SET field +?= value`.
    #[must_use]
    pub fn set_add_unique(self, field: impl Into<Field>, value: impl IntoExpr) -> Upsert<Assign> {
        self.assign(Assignment::set_add_unique(field, value))
    }

    /// Removes the fields: `UNSET a, b`. An empty list makes `build` fail
    /// with [`QueryError::EmptyList`].
    #[must_use]
    pub fn unset<I>(self, fields: I) -> Upsert<Unset>
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        self.unset_fields(fields)
    }

    /// Replaces each record with the document, keeping its id:
    /// `CONTENT document`. A value binds as one variable, and a value that turns into
    /// `NONE` or `NULL` is written as the keyword. An expression renders in
    /// place: [`Expr::object`], [`Expr::param`], a [`Field`], a subquery.
    /// SurrealDB checks the document when the query runs; it must be an object.
    /// A [`Raw`](crate::query::Raw) document holds one expression, no
    /// further clauses.
    ///
    /// With a field, `content(Field::new("sub"))`, each record is replaced
    /// with its own `sub` object.
    #[must_use]
    pub fn content(self, document: impl IntoExpr) -> Upsert<Document> {
        self.document(Data::content(document))
    }

    /// Merges the document into each record: `MERGE document`.
    /// A value binds as one variable, and a value that turns into
    /// `NONE` or `NULL` is written as the keyword. An expression renders in
    /// place: [`Expr::object`], [`Expr::param`], a [`Field`], a subquery.
    /// SurrealDB checks the document when the query runs; it must be an object.
    /// A [`Raw`](crate::query::Raw) document holds one expression, no
    /// further clauses.
    #[must_use]
    pub fn merge(self, document: impl IntoExpr) -> Upsert<Document> {
        self.document(Data::merge(document))
    }

    /// Changes each record with JSON Patch operations, an array of objects
    /// such as `{ op: "replace", path: "/name", value: "Tobie" }`:
    /// `PATCH operations`. A value binds as one variable, and a value that turns into
    /// `NONE` or `NULL` is written as the keyword. An expression renders in
    /// place: [`Expr::object`], [`Expr::param`], a [`Field`], a subquery.
    /// SurrealDB checks the document when the query runs; it must be an array of operations.
    /// A [`Raw`](crate::query::Raw) document holds one expression, no
    /// further clauses.
    #[must_use]
    pub fn patch(self, operations: impl IntoExpr) -> Upsert<Document> {
        self.document(Data::patch(operations))
    }

    /// Replaces each record with the document, keeping its id:
    /// `REPLACE document`. A value binds as one variable, and a value that turns into
    /// `NONE` or `NULL` is written as the keyword. An expression renders in
    /// place: [`Expr::object`], [`Expr::param`], a [`Field`], a subquery.
    /// SurrealDB checks the document when the query runs; it must be an object.
    /// A [`Raw`](crate::query::Raw) document holds one expression, no
    /// further clauses.
    #[must_use]
    pub fn replace(self, document: impl IntoExpr) -> Upsert<Document> {
        self.document(Data::replace(document))
    }

    fn document(mut self, data: Data) -> Upsert<Document> {
        self.data = data;
        self.into_state()
    }
}

impl Upsert<Assign> {
    /// Adds `field = value` to the `SET` clause.
    #[must_use]
    pub fn set(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.assign(Assignment::set(field, value))
    }

    /// Adds `field += value` to the `SET` clause.
    #[must_use]
    pub fn set_add(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.assign(Assignment::set_add(field, value))
    }

    /// Adds `field -= value` to the `SET` clause.
    #[must_use]
    pub fn set_subtract(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.assign(Assignment::set_subtract(field, value))
    }

    /// Adds `field +?= value` to the `SET` clause.
    #[must_use]
    pub fn set_add_unique(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.assign(Assignment::set_add_unique(field, value))
    }
}

impl Upsert<Unset> {
    /// Adds the fields to the `UNSET` clause.
    #[must_use]
    pub fn unset<I>(self, fields: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        self.unset_fields(fields)
    }
}

impl<D: DataState> Upsert<D> {
    /// Fails, or returns the one record, instead of an array: `UPSERT ONLY`.
    #[must_use]
    pub fn only(mut self) -> Self {
        self.only = true;
        self
    }

    /// Uses these indexes: `WITH INDEX a, b`. Replaces an earlier
    /// `with_index` or `with_noindex`. An empty list makes `build` fail
    /// with [`QueryError::EmptyList`].
    #[must_use]
    pub fn with_index<I>(mut self, names: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        self.index = Some(IndexHint::names(names));
        self
    }

    /// Uses no index: `WITH NOINDEX`. Replaces an earlier `with_index`.
    #[must_use]
    pub fn with_noindex(mut self) -> Self {
        self.index = Some(IndexHint::NoIndex);
        self
    }

    /// Updates only the records that match: `WHERE condition`. When none
    /// matches, a table target still gets one new record. Replaces an
    /// earlier condition; combine conditions with [`Expr::and`].
    #[must_use]
    pub fn condition(mut self, condition: impl IntoExpr) -> Self {
        self.condition = Some(condition.into_expr());
        self
    }

    /// What the statement gives back: `RETURN ..`. Replaces an earlier
    /// call.
    #[must_use]
    pub fn returning(mut self, returning: Returning) -> Self {
        self.returning = Some(returning);
        self
    }

    /// Stops the statement after this long: `TIMEOUT 2s`, written into
    /// the text. Replaces an earlier call.
    #[must_use]
    pub fn timeout(mut self, timeout: impl Into<Duration>) -> Self {
        self.timeout = Some(timeout.into());
        self
    }

    /// Returns the query plan instead of running the statement: `EXPLAIN`.
    /// Replaces an earlier `explain_full`.
    #[must_use]
    pub fn explain(mut self) -> Self {
        self.explain = Some(Explain::Plain);
        self
    }

    /// Returns the query plan with the rows it would touch: `EXPLAIN FULL`.
    /// Replaces an earlier `explain`.
    #[must_use]
    pub fn explain_full(mut self) -> Self {
        self.explain = Some(Explain::Full);
        self
    }

    /// Renders the SurrealQL text, without a trailing `;`, and the
    /// variables.
    ///
    /// # Errors
    ///
    /// Fails with a [`QueryError`] naming the clause on an empty list
    /// (targets, `with_index`, `unset`, `RETURN` fields), an empty name or
    /// field path, an empty alias, an invalid function name, or a binding
    /// that clashes.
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
        self.render(&mut writer)?;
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

    fn assign(mut self, assignment: Assignment) -> Upsert<Assign> {
        self.data.assign(assignment);
        self.into_state()
    }

    fn unset_fields<I>(mut self, fields: I) -> Upsert<Unset>
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        self.data.unset(fields);
        self.into_state()
    }

    fn into_state<E: DataState>(self) -> Upsert<E> {
        Upsert {
            only: self.only,
            targets: self.targets,
            index: self.index,
            data: self.data,
            condition: self.condition,
            returning: self.returning,
            timeout: self.timeout,
            explain: self.explain,
            state: PhantomData,
        }
    }
}

impl<D: DataState> Clone for Upsert<D> {
    fn clone(&self) -> Self {
        Self {
            only: self.only,
            targets: self.targets.clone(),
            index: self.index.clone(),
            data: self.data.clone(),
            condition: self.condition.clone(),
            returning: self.returning.clone(),
            timeout: self.timeout,
            explain: self.explain,
            state: PhantomData,
        }
    }
}

impl<D: DataState> fmt::Debug for Upsert<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Every bound value sits in an `Expr`, whose `Debug` prints it as
        // `<redacted>`.
        formatter
            .debug_struct("Upsert")
            .field("only", &self.only)
            .field("targets", &self.targets)
            .field("index", &self.index)
            .field("data", &self.data)
            .field("condition", &self.condition)
            .field("returning", &self.returning)
            .field("timeout", &self.timeout)
            .field("explain", &self.explain)
            .finish()
    }
}

impl<D: DataState> Sealed for Upsert<D> {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str(if self.only { "UPSERT ONLY " } else { "UPSERT " });
        Target::render_all(&self.targets, writer, "upsert")?;
        if let Some(index) = &self.index {
            writer.push_str(" ");
            index.render(writer)?;
        }
        self.data.render(writer)?;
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
    use std::time::Duration as StdDuration;

    use super::*;
    use crate::query::{Batch, Block, Select, Selection, TopLevelStatement};
    use crate::types::{RecordId, Value, object};

    fn sql<D: DataState>(upsert: Upsert<D>) -> String {
        upsert.build().unwrap().sql().to_string()
    }

    #[test]
    fn an_upsert_without_data_builds_with_its_keyword() {
        let query = Upsert::new(RecordId::new("person", "tobie"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "UPSERT $qb_0");
    }

    #[test]
    fn clauses_render_in_grammar_order_whatever_the_call_order() {
        let query = Upsert::new("person")
            .explain_full()
            .timeout(StdDuration::from_secs(1))
            .returning(Returning::After)
            .condition(Expr::field("age").gt(1_i64))
            .with_index(["idx_age"])
            .only()
            .set("name", "Tobie");
        assert_eq!(
            sql(query),
            "UPSERT ONLY person WITH INDEX idx_age SET name = $qb_0 \
             WHERE age > $qb_1 RETURN AFTER TIMEOUT 1s EXPLAIN FULL"
        );
    }

    #[test]
    fn set_with_all_four_operators_adds_to_one_set_clause() {
        assert_eq!(
            sql(Upsert::new("p")
                .set("a", 1_i64)
                .set_add("b", 2_i64)
                .set_subtract("c", 3_i64)
                .set_add_unique("d", 4_i64)),
            "UPSERT p SET a = $qb_0, b += $qb_1, c -= $qb_2, d +?= $qb_3"
        );
        assert_eq!(
            sql(Upsert::new("p").set_add("a", 1_i64)),
            "UPSERT p SET a += $qb_0"
        );
        assert_eq!(
            sql(Upsert::new("p").set_subtract("a", 1_i64)),
            "UPSERT p SET a -= $qb_0"
        );
        assert_eq!(
            sql(Upsert::new("p").set_add_unique("a", 1_i64)),
            "UPSERT p SET a +?= $qb_0"
        );
    }

    #[test]
    fn unset_over_two_calls_adds_to_one_unset_clause() {
        assert_eq!(
            sql(Upsert::new("p").unset(["a"]).unset(["b", "value"])),
            "UPSERT p UNSET a, b, `value`"
        );
    }

    #[test]
    fn each_document_clause_renders_its_keyword() {
        let document = object! { name: "Tobie" };
        assert_eq!(
            sql(Upsert::new("p").content(document.clone())),
            "UPSERT p CONTENT $qb_0"
        );
        assert_eq!(
            sql(Upsert::new("p").merge(document.clone())),
            "UPSERT p MERGE $qb_0"
        );
        assert_eq!(
            sql(Upsert::new("p").patch(document.clone())),
            "UPSERT p PATCH $qb_0"
        );
        assert_eq!(
            sql(Upsert::new("p").replace(document)),
            "UPSERT p REPLACE $qb_0"
        );
        assert_eq!(
            sql(Upsert::new("p").merge(Value::None)),
            "UPSERT p MERGE NONE"
        );
    }

    #[test]
    fn single_value_clauses_replace_on_a_repeated_call() {
        let query = Upsert::new("p")
            .returning(Returning::Before)
            .returning(Returning::After)
            .timeout(StdDuration::from_secs(5))
            .timeout(StdDuration::from_millis(1500))
            .condition(Expr::field("a"))
            .condition(Expr::field("b"));
        assert_eq!(sql(query), "UPSERT p WHERE b RETURN AFTER TIMEOUT 1s500ms");
        assert_eq!(
            sql(Upsert::new("p").with_index(["i"]).with_noindex()),
            "UPSERT p WITH NOINDEX"
        );
        assert_eq!(
            sql(Upsert::new("p").with_noindex().with_index(["i"])),
            "UPSERT p WITH INDEX i"
        );
        assert_eq!(
            sql(Upsert::new("p").explain().explain_full()),
            "UPSERT p EXPLAIN FULL"
        );
        assert_eq!(
            sql(Upsert::new("p").explain_full().explain()),
            "UPSERT p EXPLAIN"
        );
    }

    #[test]
    fn empty_lists_fail_naming_their_clause() {
        let error = Upsert::new(Vec::<&str>::new()).build().unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "upsert" });
        let error = Upsert::new("p")
            .with_index(Vec::<String>::new())
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyList {
                clause: "with index"
            }
        );
        let error = Upsert::new("p")
            .unset(Vec::<&str>::new())
            .build()
            .unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "unset" });
        let error = Upsert::new("p")
            .returning(Returning::fields(Vec::<Selection>::new()))
            .build()
            .unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "return" });
    }

    #[test]
    fn errors_in_other_clauses_name_their_clause() {
        let error = Upsert::new("").build().unwrap_err();
        assert_eq!(error.to_string(), "empty table name in `upsert`");
        let error = Upsert::new("p").set("", 1_i64).build().unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `set`");
        let error = Upsert::new("p")
            .condition(Expr::field(""))
            .build()
            .unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `where`");
        let error = Upsert::new("p").with_index([""]).build().unwrap_err();
        assert_eq!(error.to_string(), "empty index name in `with index`");
    }

    #[test]
    fn an_upsert_is_a_statement_an_expression_and_a_target() {
        fn assert_statement<T: Statement + TopLevelStatement + IntoExpr + Into<Target>>() {}
        assert_statement::<Upsert>();
        assert_statement::<Upsert<Assign>>();
        assert_statement::<Upsert<Unset>>();
        assert_statement::<Upsert<Document>>();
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
            .statement(Upsert::new("person").set("a", 1_i64))
            .build()
            .unwrap();
        assert_eq!(batch.sql(), "UPSERT person SET a = $qb_0;");
        let _ = block;
    }

    #[test]
    fn building_a_clone_twice_gives_equal_output() {
        let upsert = Upsert::new(RecordId::new("person", 1))
            .set("name", "Tobie")
            .condition(Expr::field("age").gt(18_i64))
            .returning(Returning::After);
        assert_eq!(
            upsert.clone().build().unwrap(),
            upsert.clone().build().unwrap()
        );
        assert_eq!(upsert.clone().build().unwrap(), upsert.build().unwrap());
    }

    #[test]
    fn debug_hides_bound_values() {
        let upsert = Upsert::new(RecordId::new("person", "secret_id"))
            .set("password", "secret_password")
            .condition(Expr::field("token").eq("secret_token"));
        let printed = format!("{upsert:?}");
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
        assert!(printed.contains("password"), "{printed}");
        let printed = format!("{:?}", Upsert::new("p").merge(object! { key: "secret" }));
        assert!(!printed.contains("secret"), "{printed}");
        let printed = format!("{:?}", Upsert::new("p").unset(["visible"]));
        assert!(printed.contains("visible"), "{printed}");
    }

    #[test]
    fn upsert_is_send_and_sync_in_each_data_state() {
        fn assert_send_sync<T: Send + Sync + Clone + fmt::Debug>() {}
        assert_send_sync::<Upsert<NoData>>();
        assert_send_sync::<Upsert<Assign>>();
        assert_send_sync::<Upsert<Unset>>();
        assert_send_sync::<Upsert<Document>>();
    }
}

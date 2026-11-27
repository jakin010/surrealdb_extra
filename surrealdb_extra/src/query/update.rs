use std::fmt;
use std::marker::PhantomData;

use super::sql_writer::SqlWriter;
use super::statement::sealed::Sealed;
use super::{
    Assign, Assignment, DataState, Document, Expr, Field, IntoExpr, IntoTargets, NoData, Query,
    QueryError, Return, Statement, Target, Unset,
};
use crate::types::{Duration, SurrealValue, ToSql};

/// An `UPDATE` statement.
///
/// ```text
/// UPDATE [ONLY] targets [WITH NOINDEX | WITH INDEX ..] [data] [WHERE ..]
///     [RETURN ..] [TIMEOUT ..] [EXPLAIN [FULL]]
/// ```
///
/// Clauses can be called in any order and render in this order. Repeated
/// `set*` or `unset` calls add to their clause; every other clause
/// replaces an earlier call.
///
/// The data clause is part of the type, `D`:
///
/// - `Update<NoData>` offers every data clause: `set`, `set_add`,
///   `set_subtract`, `set_add_unique`, `unset`, `content`, `merge`, `patch`
///   and `replace`. An `UPDATE` without data builds too.
/// - The `set*` methods give `Update<Assign>`, which offers only more
///   `set*` calls, adding to the same `SET`.
/// - `unset` gives `Update<Unset>`, which offers only more `unset` calls,
///   adding to the same `UNSET`.
/// - `content`, `merge`, `patch` and `replace` give `Update<Document>`,
///   which offers no data clause.
///
/// So a second data clause, or `SET` together with `UNSET`, doesn't
/// compile:
///
/// ```compile_fail
/// use surrealdb_extra::query::Update;
///
/// let query = Update::new("person").set("name", "Tobie").unset(["age"]);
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
/// use surrealdb_extra::query::{Expr, Return, Update};
/// use surrealdb_extra::types::{RecordId, RecordIdKeyRange, object};
///
/// let query = Update::new(RecordId::new("person", RecordIdKeyRange::from(1..50)))
///     .with_noindex()
///     .merge(object! { settings: object! { theme: "dark" } })
///     .condition(Expr::field("settings.theme").is_none())
///     .returning(Return::Diff)
///     .timeout(Duration::from_secs(10))
///     .explain()
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "UPDATE $qb_0 WITH NOINDEX MERGE $qb_1 WHERE settings.theme IS NONE \
///      RETURN DIFF TIMEOUT 10s EXPLAIN"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
pub struct Update<D> {
    only: bool,
    targets: Vec<Target>,
    index: Option<Index>,
    data: Data,
    condition: Option<Expr>,
    returning: Option<Return>,
    timeout: Option<Duration>,
    explain: Option<Explain>,
    state: PhantomData<fn() -> D>,
}

#[derive(Clone, Debug)]
enum Index {
    Names(Vec<String>),
    None,
}

#[derive(Clone, Debug)]
enum Data {
    None,
    Set(Vec<Assignment>),
    Unset(Vec<Field>),
    Document { kind: DocumentKind, value: Expr },
}

#[derive(Clone, Copy, Debug)]
enum DocumentKind {
    Content,
    Merge,
    Patch,
    Replace,
}

#[derive(Clone, Copy, Debug)]
enum Explain {
    Plain,
    Full,
}

impl Update<NoData> {
    /// Updates one target or a list of them: tables, records (a record
    /// range too), paths, parameters, raw fragments or nested statements.
    /// An empty list makes `build` fail with [`QueryError::EmptyList`].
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
    pub fn set(self, field: impl Into<Field>, value: impl IntoExpr) -> Update<Assign> {
        self.assign(Assignment::set(field, value))
    }

    /// Adds the value to the field, a number or an array:
    /// `SET field += value`.
    pub fn set_add(self, field: impl Into<Field>, value: impl IntoExpr) -> Update<Assign> {
        self.assign(Assignment::set_add(field, value))
    }

    /// Subtracts the value from the field, a number or an array:
    /// `SET field -= value`.
    pub fn set_subtract(self, field: impl Into<Field>, value: impl IntoExpr) -> Update<Assign> {
        self.assign(Assignment::set_subtract(field, value))
    }

    /// Adds the value to the array field unless it holds it already:
    /// `SET field +?= value`.
    pub fn set_add_unique(self, field: impl Into<Field>, value: impl IntoExpr) -> Update<Assign> {
        self.assign(Assignment::set_add_unique(field, value))
    }

    /// Removes the fields: `UNSET a, b`. An empty list makes `build` fail
    /// with [`QueryError::EmptyList`].
    pub fn unset<I>(self, fields: I) -> Update<Unset>
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        self.unset_fields(fields)
    }

    /// Replaces each record with the document, keeping its id:
    /// `CONTENT $qb_1`, the document bound as one variable.
    pub fn content(self, document: impl SurrealValue) -> Update<Document> {
        self.document(DocumentKind::Content, document)
    }

    /// Merges the document into each record: `MERGE $qb_1`, the document
    /// bound as one variable.
    pub fn merge(self, document: impl SurrealValue) -> Update<Document> {
        self.document(DocumentKind::Merge, document)
    }

    /// Changes each record with JSON Patch operations, an array of objects
    /// such as `{ op: "replace", path: "/name", value: "Tobie" }`:
    /// `PATCH $qb_1`, the array bound as one variable.
    pub fn patch(self, operations: impl SurrealValue) -> Update<Document> {
        self.document(DocumentKind::Patch, operations)
    }

    /// Replaces each record with the document, keeping its id:
    /// `REPLACE $qb_1`, the document bound as one variable.
    pub fn replace(self, document: impl SurrealValue) -> Update<Document> {
        self.document(DocumentKind::Replace, document)
    }

    fn document(self, kind: DocumentKind, value: impl SurrealValue) -> Update<Document> {
        self.into_state(Data::Document {
            kind,
            value: Expr::value(value),
        })
    }
}

impl Update<Assign> {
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

impl Update<Unset> {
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

impl<D: DataState> Update<D> {
    /// Fails, or returns the one record, instead of an array: `UPDATE ONLY`.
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
        self.index = Some(Index::Names(names.into_iter().map(Into::into).collect()));
        self
    }

    /// Uses no index: `WITH NOINDEX`. Replaces an earlier `with_index`.
    #[must_use]
    pub fn with_noindex(mut self) -> Self {
        self.index = Some(Index::None);
        self
    }

    /// Updates only the records that match: `WHERE condition`. Replaces an
    /// earlier condition; combine conditions with [`Expr::and`].
    #[must_use]
    pub fn condition(mut self, condition: impl IntoExpr) -> Self {
        self.condition = Some(condition.into_expr());
        self
    }

    /// What the statement gives back: `RETURN ..`. Replaces an earlier
    /// call.
    #[must_use]
    pub fn returning(mut self, returning: Return) -> Self {
        self.returning = Some(returning);
        self
    }

    /// Stops the statement after this long: `TIMEOUT 10s`, written into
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
        let mut writer = SqlWriter::new();
        self.render(&mut writer)?;
        Ok(writer.finish())
    }

    fn assign(mut self, assignment: Assignment) -> Update<Assign> {
        let assignments = match std::mem::replace(&mut self.data, Data::None) {
            Data::Set(mut assignments) => {
                assignments.push(assignment);
                assignments
            }
            _ => vec![assignment],
        };
        self.into_state(Data::Set(assignments))
    }

    fn unset_fields<I>(mut self, fields: I) -> Update<Unset>
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        let mut unset = match std::mem::replace(&mut self.data, Data::None) {
            Data::Unset(unset) => unset,
            _ => Vec::new(),
        };
        unset.extend(fields.into_iter().map(Into::into));
        self.into_state(Data::Unset(unset))
    }

    fn into_state<E>(self, data: Data) -> Update<E> {
        Update {
            only: self.only,
            targets: self.targets,
            index: self.index,
            data,
            condition: self.condition,
            returning: self.returning,
            timeout: self.timeout,
            explain: self.explain,
            state: PhantomData,
        }
    }

    fn render_index(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        const CLAUSE: &str = "with_index";
        match &self.index {
            None => {}
            Some(Index::None) => writer.push_str(" WITH NOINDEX"),
            Some(Index::Names(names)) => {
                if names.is_empty() {
                    return Err(QueryError::EmptyList { clause: CLAUSE });
                }
                writer.push_str(" WITH INDEX ");
                for (position, name) in names.iter().enumerate() {
                    if name.is_empty() {
                        return Err(QueryError::EmptyName {
                            kind: "index name",
                            input: String::new(),
                            clause: CLAUSE,
                        });
                    }
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    writer.push_name(name);
                }
            }
        }
        Ok(())
    }

    fn render_data(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        match &self.data {
            Data::None => {}
            Data::Set(assignments) => {
                writer.push_str(" SET ");
                for (position, assignment) in assignments.iter().enumerate() {
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    assignment.render(writer)?;
                }
            }
            Data::Unset(fields) => {
                const CLAUSE: &str = "unset";
                if fields.is_empty() {
                    return Err(QueryError::EmptyList { clause: CLAUSE });
                }
                writer.push_str(" UNSET ");
                for (position, field) in fields.iter().enumerate() {
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    field.render(writer, CLAUSE)?;
                }
            }
            Data::Document { kind, value } => {
                let (keyword, clause) = match kind {
                    DocumentKind::Content => (" CONTENT ", "content"),
                    DocumentKind::Merge => (" MERGE ", "merge"),
                    DocumentKind::Patch => (" PATCH ", "patch"),
                    DocumentKind::Replace => (" REPLACE ", "replace"),
                };
                writer.push_str(keyword);
                value.render(writer, clause)?;
            }
        }
        Ok(())
    }
}

impl<D> Clone for Update<D> {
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

impl<D> fmt::Debug for Update<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Every bound value sits in an `Expr`, whose `Debug` prints it as
        // `<redacted>`.
        formatter
            .debug_struct("Update")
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

impl<D: DataState> Sealed for Update<D> {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str(if self.only { "UPDATE ONLY " } else { "UPDATE " });
        Target::render_all(&self.targets, writer, "update")?;
        self.render_index(writer)?;
        self.render_data(writer)?;
        if let Some(condition) = &self.condition {
            writer.push_str(" WHERE ");
            condition.render(writer, "where")?;
        }
        if let Some(returning) = &self.returning {
            writer.push_str(" ");
            returning.render(writer)?;
        }
        if let Some(timeout) = &self.timeout {
            writer.push_str(" TIMEOUT ");
            writer.push_str(&timeout.to_sql());
        }
        match self.explain {
            None => {}
            Some(Explain::Plain) => writer.push_str(" EXPLAIN"),
            Some(Explain::Full) => writer.push_str(" EXPLAIN FULL"),
        }
        Ok(())
    }
}

impl<D: DataState> Statement for Update<D> {}

impl<D: DataState + 'static> IntoExpr for Update<D> {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl<D: DataState + 'static> From<Update<D>> for Target {
    fn from(update: Update<D>) -> Self {
        Self::from(Expr::from_statement(update))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration as StdDuration;

    use super::*;
    use crate::query::{Raw, Selection};
    use crate::types::{Array, RecordId, RecordIdKeyRange, Value, Variables, object};

    fn sql<D: DataState>(update: Update<D>) -> String {
        update.build().unwrap().sql().to_string()
    }

    fn variables(values: impl IntoIterator<Item = Value>) -> Variables {
        let mut variables = Variables::new();
        for (position, value) in values.into_iter().enumerate() {
            variables.insert(format!("qb_{position}"), value);
        }
        variables
    }

    #[test]
    fn the_section_6_example_renders_in_grammar_order_with_two_variables() {
        let range = RecordId::new("person", RecordIdKeyRange::from(1..50));
        let document = object! { settings: object! { theme: "dark" } };
        let query = Update::new(range.clone())
            .with_noindex()
            .merge(document.clone())
            .condition(Expr::field("settings.theme").is_none())
            .returning(Return::Diff)
            .timeout(StdDuration::from_secs(10))
            .explain()
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "UPDATE $qb_0 WITH NOINDEX MERGE $qb_1 WHERE settings.theme IS NONE \
             RETURN DIFF TIMEOUT 10s EXPLAIN"
        );
        assert_eq!(
            query.variables(),
            &variables([range.into_value(), document.into_value()])
        );
    }

    #[test]
    fn clauses_render_in_grammar_order_whatever_the_call_order() {
        let query = Update::new("person")
            .explain_full()
            .timeout(StdDuration::from_secs(1))
            .returning(Return::After)
            .condition(Expr::field("age").gt(1_i64))
            .with_index(["idx_age"])
            .only()
            .set("name", "Tobie");
        assert_eq!(
            sql(query),
            "UPDATE ONLY person WITH INDEX idx_age SET name = $qb_0 \
             WHERE age > $qb_1 RETURN AFTER TIMEOUT 1s EXPLAIN FULL"
        );
    }

    #[test]
    fn an_update_without_data_builds() {
        let query = Update::new("person").build().unwrap();
        assert_eq!(query.sql(), "UPDATE person");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn set_with_all_four_operators_adds_to_one_set_clause() {
        let query = Update::new("person")
            .set("name", "Tobie")
            .set_add("tags", "new")
            .set_subtract("score", 1_i64)
            .set_add_unique("seen", "home")
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "UPDATE person SET name = $qb_0, tags += $qb_1, score -= $qb_2, seen +?= $qb_3"
        );
        assert_eq!(
            query.variables(),
            &variables([
                "Tobie".into_value(),
                "new".into_value(),
                1_i64.into_value(),
                "home".into_value(),
            ])
        );
    }

    #[test]
    fn each_set_method_may_start_the_set_clause() {
        assert_eq!(
            sql(Update::new("p").set_add("a", 1_i64)),
            "UPDATE p SET a += $qb_0"
        );
        assert_eq!(
            sql(Update::new("p").set_subtract("a", 1_i64)),
            "UPDATE p SET a -= $qb_0"
        );
        assert_eq!(
            sql(Update::new("p").set_add_unique("a", 1_i64)),
            "UPDATE p SET a +?= $qb_0"
        );
    }

    #[test]
    fn set_to_none_renders_the_keyword() {
        let query = Update::new("person")
            .set("nickname", Expr::none())
            .build()
            .unwrap();
        assert_eq!(query.sql(), "UPDATE person SET nickname = NONE");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn unset_over_two_calls_adds_to_one_unset_clause() {
        let query = Update::new("person")
            .unset(["age"])
            .unset(["tags", "value"]);
        assert_eq!(sql(query), "UPDATE person UNSET age, tags, `value`");
    }

    #[test]
    fn each_document_clause_binds_the_document_as_one_variable() {
        let document = object! { name: "Tobie" };
        let cases: [(Update<Document>, &str); 3] = [
            (Update::new("p").content(document.clone()), "CONTENT"),
            (Update::new("p").merge(document.clone()), "MERGE"),
            (Update::new("p").replace(document.clone()), "REPLACE"),
        ];
        for (update, keyword) in cases {
            let query = update.build().unwrap();
            assert_eq!(query.sql(), format!("UPDATE p {keyword} $qb_0"));
            assert_eq!(
                query.variables(),
                &variables([document.clone().into_value()])
            );
        }
    }

    #[test]
    fn patch_binds_the_operations_as_one_variable() {
        let mut operations = Array::new();
        operations.push(object! { op: "replace", path: "/name", value: "Jaime" }.into_value());
        let query = Update::new("p").patch(operations.clone()).build().unwrap();
        assert_eq!(query.sql(), "UPDATE p PATCH $qb_0");
        assert_eq!(query.variables(), &variables([operations.into_value()]));
    }

    #[test]
    fn several_targets_render_in_order_and_number_in_order() {
        let first = RecordId::new("person", 1);
        let second = RecordId::new("person", 2);
        let query = Update::new([
            Target::from(first.clone()),
            Target::from("user-archive"),
            Target::from(second.clone()),
        ])
        .set("n", 3_i64)
        .build()
        .unwrap();
        assert_eq!(
            query.sql(),
            "UPDATE $qb_0, `user-archive`, $qb_1 SET n = $qb_2"
        );
        assert_eq!(
            query.variables(),
            &variables([first.into_value(), second.into_value(), 3_i64.into_value()])
        );
    }

    #[test]
    fn each_target_kind_renders() {
        assert_eq!(sql(Update::new(Expr::param("people"))), "UPDATE $people");
        assert_eq!(
            sql(Update::new(Raw::new("person:1..3"))),
            "UPDATE person:1..3"
        );
        assert_eq!(sql(Update::new(vec!["a", "b"])), "UPDATE a, b");
    }

    #[test]
    fn with_index_renders_escaped_names() {
        assert_eq!(
            sql(Update::new("p").with_index(["idx_a", "select"])),
            "UPDATE p WITH INDEX idx_a, `select`"
        );
    }

    #[test]
    fn each_return_form_renders() {
        let cases = [
            (Return::None, "RETURN NONE"),
            (Return::Null, "RETURN NULL"),
            (Return::Diff, "RETURN DIFF"),
            (Return::After, "RETURN AFTER"),
            (Return::Before, "RETURN BEFORE"),
            (Return::value(Expr::field("id")), "RETURN VALUE id"),
            (
                Return::fields([Selection::field("name"), Selection::field("n").alias("c")]),
                "RETURN name, n AS c",
            ),
        ];
        for (returning, expected) in cases {
            assert_eq!(
                sql(Update::new("p").returning(returning)),
                format!("UPDATE p {expected}")
            );
        }
    }

    #[test]
    fn single_value_clauses_replace_on_a_repeated_call() {
        let query = Update::new("p")
            .returning(Return::Before)
            .returning(Return::After)
            .timeout(StdDuration::from_secs(5))
            .timeout(StdDuration::from_millis(1500))
            .condition(Expr::field("a"))
            .condition(Expr::field("b"));
        assert_eq!(sql(query), "UPDATE p WHERE b RETURN AFTER TIMEOUT 1s500ms");
        assert_eq!(
            sql(Update::new("p").with_index(["i"]).with_noindex()),
            "UPDATE p WITH NOINDEX"
        );
        assert_eq!(
            sql(Update::new("p").with_noindex().with_index(["i"])),
            "UPDATE p WITH INDEX i"
        );
        assert_eq!(
            sql(Update::new("p").explain().explain_full()),
            "UPDATE p EXPLAIN FULL"
        );
        assert_eq!(
            sql(Update::new("p").explain_full().explain()),
            "UPDATE p EXPLAIN"
        );
    }

    #[test]
    fn a_surrealdb_duration_is_accepted() {
        let timeout: Duration = StdDuration::from_secs(120).into();
        assert_eq!(
            sql(Update::new("p").timeout(timeout)),
            "UPDATE p TIMEOUT 2m"
        );
    }

    #[test]
    fn an_empty_target_list_fails_naming_the_targets() {
        let error = Update::new(Vec::<&str>::new()).build().unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "update" });
    }

    #[test]
    fn an_empty_index_list_fails_naming_the_clause() {
        let error = Update::new("p")
            .with_index(Vec::<String>::new())
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyList {
                clause: "with_index"
            }
        );
    }

    #[test]
    fn an_empty_index_name_fails_naming_the_clause() {
        let error = Update::new("p").with_index([""]).build().unwrap_err();
        assert_eq!(error.to_string(), "empty index name in `with_index`");
    }

    #[test]
    fn an_empty_unset_list_fails_naming_the_clause() {
        let error = Update::new("p")
            .unset(Vec::<&str>::new())
            .build()
            .unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "unset" });
    }

    #[test]
    fn an_empty_unset_field_fails_naming_the_clause() {
        let error = Update::new("p").unset(["a..b"]).build().unwrap_err();
        assert_eq!(
            error.to_string(),
            "empty part in field path `a..b` in `unset`"
        );
    }

    #[test]
    fn errors_in_other_clauses_name_their_clause() {
        let error = Update::new("").build().unwrap_err();
        assert_eq!(error.to_string(), "empty table name in `update`");
        let error = Update::new("p").set("", 1_i64).build().unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `set`");
        let error = Update::new("p")
            .condition(Expr::field(""))
            .build()
            .unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `where`");
        let error = Update::new("p")
            .returning(Return::fields(Vec::<Selection>::new()))
            .build()
            .unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "return" });
    }

    #[test]
    fn a_none_document_renders_the_keyword() {
        let query = Update::new("p").merge(Value::None).build().unwrap();
        assert_eq!(query.sql(), "UPDATE p MERGE NONE");
        assert!(query.variables().is_empty());
    }

    #[test]
    fn a_nested_update_numbers_on_from_the_outer_query() {
        let nested = Update::new(RecordId::new("person", 1)).set("n", 2_i64);
        let outer = Update::new("log")
            .set("first", 0_i64)
            .set("changed", nested.clone())
            .build()
            .unwrap();
        assert_eq!(
            outer.sql(),
            "UPDATE log SET first = $qb_0, changed = (UPDATE $qb_1 SET n = $qb_2)"
        );
        assert_eq!(outer.variables().len(), 3);
        let as_target = Update::new(Target::from(nested))
            .set("seen", true)
            .build()
            .unwrap();
        assert_eq!(
            as_target.sql(),
            "UPDATE (UPDATE $qb_0 SET n = $qb_1) SET seen = $qb_2"
        );
    }

    #[test]
    fn building_a_clone_twice_gives_equal_output() {
        let update = Update::new(RecordId::new("person", 1))
            .set("name", "Tobie")
            .condition(Expr::field("age").gt(18_i64))
            .returning(Return::After);
        assert_eq!(
            update.clone().build().unwrap(),
            update.clone().build().unwrap()
        );
        assert_eq!(update.clone().build().unwrap(), update.build().unwrap());
    }

    #[test]
    fn debug_hides_bound_values() {
        let update = Update::new(RecordId::new("person", "secret_id"))
            .set("password", "secret_password")
            .condition(Expr::field("token").eq("secret_token"));
        let printed = format!("{update:?}");
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret"), "{printed}");
        assert!(printed.contains("password"), "{printed}");
        let printed = format!("{:?}", Update::new("p").merge(object! { key: "secret" }));
        assert!(!printed.contains("secret"), "{printed}");
        let printed = format!("{:?}", Update::new("p").unset(["visible"]));
        assert!(printed.contains("visible"), "{printed}");
    }

    #[test]
    fn update_is_send_and_sync_in_each_data_state() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Update<NoData>>();
        assert_send_sync::<Update<Assign>>();
        assert_send_sync::<Update<Unset>>();
        assert_send_sync::<Update<Document>>();
    }
}

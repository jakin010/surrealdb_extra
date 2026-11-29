use std::fmt;
use std::marker::PhantomData;

use crate::query::clause::Assignment;
use crate::query::redacted::Redacted;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    Assign, BuildOptions, Content, DataState, Expr, Field, IntoExpr, IntoTargets, NoData, Query,
    QueryError, Returning, Statement, Target,
};
use crate::types::{Duration, ToSql};

/// A `CREATE` statement.
///
/// ```rust
/// use std::time::Duration;
///
/// use surrealdb_extra::query::{Create, Returning};
/// use surrealdb_extra::types::RecordId;
///
/// let query = Create::new(RecordId::new("person", "tobie"))
///     .only()
///     .set("name", "Tobie")
///     .set_add("tags", "new")
///     .set_add_unique("seen", "home")
///     .set_subtract("score", 1)
///     .returning(Returning::After)
///     .timeout(Duration::from_secs(2))
///     .build()?;
///
/// assert_eq!(
///     query.sql(),
///     "CREATE ONLY $qb_0 SET name = $qb_1, tags += $qb_2, seen +?= $qb_3, \
///      score -= $qb_4 RETURN AFTER TIMEOUT 2s"
/// );
/// assert_eq!(query.variables().len(), 5);
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
///
/// The clauses render in the grammar's order, whatever the order of the
/// calls: `CREATE [ONLY] targets [SET .. | CONTENT ..] [RETURN ..]
/// [TIMEOUT ..]`.
///
/// The data clause is part of the type. `Create<NoData>` offers the `set*`
/// methods and [`content`](Create::content). The first `set*` call gives a
/// `Create<Assign>`, where only more `set*` calls are offered, and they add
/// to the same `SET`. `content` gives a `Create<Content>`, where no data
/// method is offered. A `CREATE` without data is valid: `CREATE person`.
///
/// Several targets go to [`new`](Create::new) as a list. `returning` and
/// `timeout` replace an earlier call. `CREATE` has no `UNSET`, `MERGE`, `PATCH`, `REPLACE` or `VERSION`:
/// on a new record they do nothing or the same as `CONTENT`.
///
/// Used as an expression or a target, the statement renders in parentheses
/// and its values number on from the outer query's.
///
/// `Debug` prints each bound value as `<redacted>`.
#[derive(Clone)]
pub struct Create<D: DataState = NoData> {
    only: bool,
    targets: Vec<Target>,
    data: Data,
    returning: Option<Returning>,
    timeout: Option<Duration>,
    // `fn() -> D` keeps the builder `Send + Sync` whatever the marker.
    state: PhantomData<fn() -> D>,
}

#[derive(Clone)]
enum Data {
    None,
    Set(Vec<Assignment>),
    Content(Expr),
}

impl Create<NoData> {
    /// Starts a `CREATE` of one target or a list of them: a table name, a
    /// [`Table`](crate::types::Table), a [`RecordId`](crate::types::RecordId),
    /// an expression or a nested statement. An empty list fails
    /// [`build`](Create::build).
    #[must_use]
    pub fn new(targets: impl IntoTargets) -> Self {
        Self {
            only: false,
            targets: targets.into_targets(),
            data: Data::None,
            returning: None,
            timeout: None,
            state: PhantomData,
        }
    }

    /// Adds `SET field = value`.
    #[must_use]
    pub fn set(self, field: impl Into<Field>, value: impl IntoExpr) -> Create<Assign> {
        self.assign(Assignment::set(field, value))
    }

    /// Adds `SET field += value`.
    #[must_use]
    pub fn set_add(self, field: impl Into<Field>, value: impl IntoExpr) -> Create<Assign> {
        self.assign(Assignment::set_add(field, value))
    }

    /// Adds `SET field -= value`.
    #[must_use]
    pub fn set_subtract(self, field: impl Into<Field>, value: impl IntoExpr) -> Create<Assign> {
        self.assign(Assignment::set_subtract(field, value))
    }

    /// Adds `SET field +?= value`, which adds the value to an array unless
    /// it is already there.
    #[must_use]
    pub fn set_add_unique(self, field: impl Into<Field>, value: impl IntoExpr) -> Create<Assign> {
        self.assign(Assignment::set_add_unique(field, value))
    }

    /// Sets the whole record from the document: `CONTENT document`.
    /// A value binds as one variable, and a value that turns into
    /// `NONE` or `NULL` is written as the keyword. An expression renders in
    /// place: [`Expr::object`], [`Expr::param`], a [`Field`], a subquery.
    /// SurrealDB checks the document when the query runs; it must be an object.
    /// A [`Raw`](crate::query::Raw) document holds one expression, no
    /// further clauses.
    ///
    /// A field names a field of the record being created, which doesn't
    /// exist yet: SurrealDB fails with "Cannot use NONE in a CONTENT clause".
    ///
    /// ```rust
    /// use surrealdb_extra::query::{Batch, Create, Expr, Let};
    /// use surrealdb_extra::types::object;
    ///
    /// let query = Batch::new()
    ///     .statement(Let::new("doc", object! { name: "Tobie" }))
    ///     .statement(Create::new("person").content(Expr::param("doc")))
    ///     .build()
    ///     .unwrap();
    /// assert_eq!(query.sql(), "LET $doc = $qb_0; CREATE person CONTENT $doc;");
    /// ```
    #[must_use]
    pub fn content(self, document: impl IntoExpr) -> Create<Content> {
        Create {
            data: Data::Content(document.into_expr()),
            ..self.into_state()
        }
    }

    fn assign(self, assignment: Assignment) -> Create<Assign> {
        Create {
            data: Data::Set(vec![assignment]),
            ..self.into_state()
        }
    }
}

impl Create<Assign> {
    /// Adds `field = value` to the `SET`.
    #[must_use]
    pub fn set(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.assign(Assignment::set(field, value))
    }

    /// Adds `field += value` to the `SET`.
    #[must_use]
    pub fn set_add(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.assign(Assignment::set_add(field, value))
    }

    /// Adds `field -= value` to the `SET`.
    #[must_use]
    pub fn set_subtract(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.assign(Assignment::set_subtract(field, value))
    }

    /// Adds `field +?= value` to the `SET`, which adds the value to an array
    /// unless it is already there.
    #[must_use]
    pub fn set_add_unique(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.assign(Assignment::set_add_unique(field, value))
    }

    fn assign(mut self, assignment: Assignment) -> Self {
        if let Data::Set(assignments) = &mut self.data {
            assignments.push(assignment);
        }
        self
    }
}

impl<D: DataState> Create<D> {
    /// Renders `CREATE ONLY`, which returns one record instead of an array.
    ///
    /// The builder doesn't check the targets: SurrealDB fails at run time
    /// when an `ONLY` query gives more than one record.
    #[must_use]
    pub fn only(mut self) -> Self {
        self.only = true;
        self
    }

    /// Sets the `RETURN` clause, replacing an earlier one.
    #[must_use]
    pub fn returning(mut self, returning: Returning) -> Self {
        self.returning = Some(returning);
        self
    }

    /// Sets the `TIMEOUT`, written as a duration such as `2s`, replacing an
    /// earlier one.
    #[must_use]
    pub fn timeout(mut self, timeout: impl Into<Duration>) -> Self {
        self.timeout = Some(timeout.into());
        self
    }

    /// Renders the statement and collects its variables.
    ///
    /// # Errors
    ///
    /// Fails with a [`QueryError`] on an empty target list, an empty table
    /// name or field path, or an invalid expression in a clause.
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

    fn into_state<E: DataState>(self) -> Create<E> {
        Create {
            only: self.only,
            targets: self.targets,
            data: self.data,
            returning: self.returning,
            timeout: self.timeout,
            state: PhantomData,
        }
    }
}

impl<D: DataState> Sealed for Create<D> {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str(if self.only { "CREATE ONLY " } else { "CREATE " });
        Target::render_all(&self.targets, writer, "create")?;
        match &self.data {
            Data::None => {}
            Data::Set(assignments) => {
                writer.push_str(" SET ");
                Assignment::render_all(assignments, writer, "set")?;
            }
            Data::Content(document) => {
                writer.push_str(" CONTENT ");
                document.render_whole_value(writer, "content")?;
            }
        }
        if let Some(returning) = &self.returning {
            writer.push_str(" ");
            returning.render(writer)?;
        }
        if let Some(timeout) = &self.timeout {
            writer.push_str(" TIMEOUT ");
            writer.push_str(&timeout.to_sql());
        }
        Ok(())
    }
}

impl<D: DataState> Statement for Create<D> {}

impl<D: DataState + 'static> IntoExpr for Create<D> {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl<D: DataState + 'static> From<Create<D>> for Target {
    fn from(create: Create<D>) -> Self {
        Self::from(Expr::from_statement(create))
    }
}

impl<D: DataState> fmt::Debug for Create<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("Create");
        debug
            .field("only", &self.only)
            .field("targets", &self.targets);
        match &self.data {
            Data::None => {}
            Data::Set(assignments) => {
                debug.field("set", assignments);
            }
            Data::Content(_) => {
                debug.field("content", &Redacted);
            }
        }
        debug
            .field("returning", &self.returning)
            .field("timeout", &self.timeout)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Selection;
    use crate::types::SurrealValue;
    use crate::types::{Object, RecordId, Table, Value};

    fn sql(create: Create<impl DataState>) -> String {
        match create.build() {
            Ok(query) => query.sql().to_string(),
            Err(error) => format!("error: {error}"),
        }
    }

    #[test]
    fn the_section_six_example_renders_every_clause_in_grammar_order() {
        let query = Create::new(RecordId::new("person", "tobie"))
            .timeout(std::time::Duration::from_secs(2))
            .returning(Returning::After)
            .only()
            .set("name", "Tobie")
            .set_add("tags", "new")
            .set_add_unique("seen", "home")
            .set_subtract("score", 1)
            .build()
            .expect("the example builds");
        assert_eq!(
            query.sql(),
            "CREATE ONLY $qb_0 SET name = $qb_1, tags += $qb_2, seen +?= $qb_3, \
             score -= $qb_4 RETURN AFTER TIMEOUT 2s"
        );
        let variables = query.variables();
        assert_eq!(
            variables.get("qb_0"),
            Some(&RecordId::new("person", "tobie").into_value())
        );
        assert_eq!(variables.get("qb_1"), Some(&"Tobie".into_value()));
        assert_eq!(variables.get("qb_2"), Some(&"new".into_value()));
        assert_eq!(variables.get("qb_3"), Some(&"home".into_value()));
        assert_eq!(variables.get("qb_4"), Some(&1_i64.into_value()));
        assert_eq!(variables.len(), 5);
    }

    #[test]
    fn a_create_without_data_renders_only_the_target() {
        assert_eq!(sql(Create::new("person")), "CREATE person");
        assert_eq!(sql(Create::new(Table::from("person"))), "CREATE person");
    }

    #[test]
    fn content_binds_the_whole_document_as_one_variable() {
        let mut document = Object::new();
        document.insert("name", "Tobie");
        let query = Create::new(RecordId::new("person", "tobie"))
            .content(document.clone())
            .build()
            .expect("content builds");
        assert_eq!(query.sql(), "CREATE $qb_0 CONTENT $qb_1");
        assert_eq!(query.variables().get("qb_1"), Some(&document.into_value()));
    }

    #[test]
    fn a_none_or_null_document_renders_the_keyword_and_binds_nothing() {
        let null = Create::new("person").content(Value::Null).build().unwrap();
        assert_eq!(null.sql(), "CREATE person CONTENT NULL");
        assert!(null.variables().is_empty());
        let none = Create::new("person")
            .content(None::<Object>)
            .build()
            .unwrap();
        assert_eq!(none.sql(), "CREATE person CONTENT NONE");
        assert!(none.variables().is_empty());
    }

    #[test]
    fn each_return_form_renders_after_the_data_clause() {
        let cases = [
            (Returning::None, "RETURN NONE"),
            (Returning::Null, "RETURN NULL"),
            (Returning::Diff, "RETURN DIFF"),
            (Returning::After, "RETURN AFTER"),
            (Returning::Before, "RETURN BEFORE"),
            (Returning::value(Expr::field("name")), "RETURN VALUE name"),
            (
                Returning::fields([Selection::field("name"), Selection::field("age").alias("a")]),
                "RETURN name, age AS a",
            ),
        ];
        for (returning, expected) in cases {
            assert_eq!(
                sql(Create::new("person")
                    .set("n", Expr::inline(1))
                    .returning(returning)),
                format!("CREATE person SET n = 1 {expected}")
            );
        }
    }

    #[test]
    fn returning_and_timeout_replace_an_earlier_call() {
        let create = Create::new("person")
            .returning(Returning::Diff)
            .timeout(std::time::Duration::from_secs(1))
            .returning(Returning::None)
            .timeout(std::time::Duration::from_millis(1500));
        assert_eq!(sql(create), "CREATE person RETURN NONE TIMEOUT 1s500ms");
    }

    #[test]
    fn targets_from_a_list_render_in_order() {
        assert_eq!(sql(Create::new(["a", "b"])), "CREATE a, b");
        assert_eq!(
            sql(Create::new(vec!["a", "user-archive"])),
            "CREATE a, `user-archive`"
        );
    }

    #[test]
    fn an_empty_target_list_fails_naming_create() {
        let error = Create::new(Vec::<&str>::new())
            .build()
            .expect_err("no targets");
        assert_eq!(error, QueryError::EmptyList { clause: "create" });
        assert_eq!(
            error.to_string(),
            "empty list in `create`, which needs at least one item"
        );
    }

    #[test]
    fn an_empty_table_name_or_field_fails_the_build() {
        assert_eq!(sql(Create::new("")), "error: empty table name in `create`");
        assert_eq!(
            sql(Create::new("person").set("", 1)),
            "error: empty field path in `set`"
        );
        assert_eq!(
            sql(Create::new("person").returning(Returning::fields(Vec::<Selection>::new()))),
            "error: empty list in `return`, which needs at least one item"
        );
    }

    #[test]
    fn set_to_none_writes_the_keyword() {
        assert_eq!(
            sql(Create::new("person").set("nickname", Expr::none())),
            "CREATE person SET nickname = NONE"
        );
    }

    #[test]
    fn a_nested_create_numbers_on_from_the_outer_query() {
        let nested = Create::new("person").set("name", "inner");
        let outer = Create::new(RecordId::new("log", 1))
            .set("first", "outer")
            .set("made", nested.clone())
            .build()
            .expect("nested builds");
        assert_eq!(
            outer.sql(),
            "CREATE $qb_0 SET first = $qb_1, made = (CREATE person SET name = $qb_2)"
        );
        assert_eq!(outer.variables().get("qb_2"), Some(&"inner".into_value()));

        let as_target = Create::new(nested).build().expect("target builds");
        assert_eq!(as_target.sql(), "CREATE (CREATE person SET name = $qb_0)");
    }

    #[test]
    fn a_clone_builds_the_same_query_twice() {
        let create = Create::new("person").only().set("name", "Tobie");
        let first = create.clone().build().expect("first build");
        let second = create.build().expect("second build");
        assert_eq!(first, second);
    }

    #[test]
    fn debug_redacts_bound_values() {
        let set = Create::new(RecordId::new("person", "secret-id"))
            .set("password", "hunter2")
            .returning(Returning::value(Expr::value("returned-secret")));
        let printed = format!("{set:?}");
        assert!(
            printed.starts_with("Create { only: false, targets: ["),
            "{printed}"
        );
        assert!(printed.contains("<redacted>"), "{printed}");
        assert!(!printed.contains("secret-id"), "{printed}");
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(!printed.contains("returned-secret"), "{printed}");

        let mut document = Object::new();
        document.insert("password", "hunter2");
        let content = format!("{:?}", Create::new("person").content(document));
        assert!(content.contains("content: <redacted>"), "{content}");
        assert!(!content.contains("hunter2"), "{content}");
    }

    #[test]
    fn every_state_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Create<NoData>>();
        assert_send_sync::<Create<Assign>>();
        assert_send_sync::<Create<Content>>();
    }
}

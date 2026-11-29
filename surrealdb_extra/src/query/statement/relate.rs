use std::fmt;
use std::marker::PhantomData;

use crate::query::clause::{Assignment, Data};
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    Assign, BuildOptions, Content, DataState, Expr, Field, IntoExpr, NoData, Query, QueryError,
    Returning, Statement, Target,
};
use crate::types::{Duration, RecordId, Table, ToSql};

/// A `RELATE` statement: an edge record from one record to another.
///
/// ```text
/// RELATE [ONLY] [OR UPDATE] from->edge->to [SET .. | CONTENT ..]
///     [RETURN ..] [TIMEOUT ..]
/// ```
///
/// Clauses can be called in any order and render in this order. Repeated
/// `set*` calls add to the same `SET`; every other clause replaces an
/// earlier call.
///
/// ```
/// use surrealdb_extra::query::{Relate, Returning};
/// use surrealdb_extra::types::{Datetime, RecordId};
///
/// let person = RecordId::new("person", "tobie");
/// let article = RecordId::new("article", 1);
/// let query = Relate::new(person, "likes", article)
///     .set("liked_at", Datetime::now())
///     .returning(Returning::After)
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "RELATE $qb_0->likes->$qb_1 SET liked_at = $qb_2 RETURN AFTER"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
///
/// The ends, `from` and `to`, are any [`IntoExpr`]. A bound value (a
/// record id, an array of them, which relates each element), a parameter,
/// a nested statement or an [`Expr::group`] renders bare; anything else renders in
/// parentheses, since SurrealDB's parser takes only a parameter, a
/// statement or `( expr )` there: a path such as `$user.id`, a field, an
/// operator, a [`Raw`](crate::query::Raw) fragment, and every value
/// written as text ([`Expr::inline`], [`Expr::none`], [`Expr::null`], or
/// any value under
/// [`inline_trusted_values`](BuildOptions::inline_trusted_values)).
///
/// ```
/// use surrealdb_extra::query::{Expr, Relate, Select};
///
/// let query = Relate::new(
///     Expr::param("user").part("id"),
///     "likes",
///     Select::value(Expr::field("id")).from("article"),
/// )
/// .build()?;
/// assert_eq!(
///     query.sql(),
///     "RELATE ($user.id)->likes->(SELECT VALUE id FROM article)"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
///
/// The edge is an [`Edge`]: a table name, a [`RecordId`] for a specific
/// edge id, or an expression. With a record id, [`or_update`](Relate::or_update)
/// updates the edge when it exists already:
///
/// ```
/// use surrealdb_extra::query::Relate;
/// use surrealdb_extra::types::{RecordId, object};
///
/// let person = RecordId::new("person", "tobie");
/// let article = RecordId::new("article", 1);
/// let query = Relate::new(person, RecordId::new("likes", 5), article)
///     .or_update()
///     .content(object! { weight: 2 })
///     .build()?;
/// assert_eq!(query.sql(), "RELATE OR UPDATE $qb_0->$qb_1->$qb_2 CONTENT $qb_3");
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
///
/// The data clause is part of the type, `D`, as for
/// [`Create`](crate::query::Create): `Relate<NoData>` offers the `set*`
/// methods and [`content`](Relate::content). The `set*` methods give a
/// `Relate<Assign>`, which offers only more `set*` calls; `content` gives
/// a `Relate<Content>`, which offers no data method. So a second data
/// clause doesn't compile:
///
/// ```compile_fail
/// use surrealdb_extra::query::Relate;
/// use surrealdb_extra::types::{RecordId, Value};
///
/// let person = RecordId::new("person", "tobie");
/// let query = Relate::new(person.clone(), "likes", person)
///     .set("weight", 1)
///     .content(Value::None);
/// ```
///
/// The builder offers `SET` and `CONTENT` only; write SurrealQL's `UNSET`,
/// `MERGE`, `PATCH` or `REPLACE` with [`raw!`](crate::query::raw).
/// `RELATE` has no `WHERE`.
///
/// A builder nests in an expression or as a target, in parentheses, its
/// values numbered on from the outer query's. `Debug` prints each bound
/// value as `<redacted>`.
pub struct Relate<D: DataState = NoData> {
    only: bool,
    or_update: bool,
    from: Expr,
    edge: Edge,
    to: Expr,
    data: Data,
    returning: Option<Returning>,
    timeout: Option<Duration>,
    // `fn() -> D` keeps the builder `Send + Sync` whatever the marker.
    state: PhantomData<fn() -> D>,
}

/// The edge of a [`Relate`]: a table name, a record id or an expression.
///
/// A table name (`&str`, `String` or [`Table`]) is escaped like one; an
/// empty name makes `build` fail with [`QueryError::EmptyName`]. A
/// [`RecordId`] is bound, and creates the edge with that id. An [`Expr`]
/// renders bare when it is a parameter, a nested statement or an
/// [`Expr::group`], and in parentheses otherwise, such as
/// `(type::table($qb_0))`.
///
/// A parameter or expression must give a table or a record id: one that
/// gives a string, such as a parameter set to `'likes'`, fails at run
/// time. Turn a name held as a string into a table with `type::table`:
///
/// ```
/// use surrealdb_extra::query::{Edge, Expr, Relate};
/// use surrealdb_extra::types::RecordId;
///
/// let table = Edge::from("likes");
/// let record = Edge::from(RecordId::new("likes", 5));
/// let param = Edge::from(Expr::param("edge"));
/// let from_text = Edge::from(Expr::function("type::table", [Expr::value("likes")]));
///
/// let person = RecordId::new("person", "tobie");
/// let query = Relate::new(person.clone(), from_text, person).build()?;
/// assert_eq!(query.sql(), "RELATE $qb_0->(type::table($qb_1))->$qb_2");
/// # let _ = (table, record, param);
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone, Debug)]
pub struct Edge {
    kind: EdgeKind,
}

#[derive(Clone, Debug)]
enum EdgeKind {
    Table(Target),
    Expr(Expr),
}

impl Relate<NoData> {
    /// Relates `from` to `to` through `edge`: `RELATE from->edge->to`.
    #[must_use]
    pub fn new(from: impl IntoExpr, edge: impl Into<Edge>, to: impl IntoExpr) -> Self {
        Self {
            only: false,
            or_update: false,
            from: from.into_expr(),
            edge: edge.into(),
            to: to.into_expr(),
            data: Data::None,
            returning: None,
            timeout: None,
            state: PhantomData,
        }
    }

    /// Sets the field on the edge: `SET field = value`.
    #[must_use]
    pub fn set(self, field: impl Into<Field>, value: impl IntoExpr) -> Relate<Assign> {
        self.assign(Assignment::set(field, value))
    }

    /// Adds the value to the field, a number or an array:
    /// `SET field += value`.
    #[must_use]
    pub fn set_add(self, field: impl Into<Field>, value: impl IntoExpr) -> Relate<Assign> {
        self.assign(Assignment::set_add(field, value))
    }

    /// Subtracts the value from the field, a number or an array:
    /// `SET field -= value`.
    #[must_use]
    pub fn set_subtract(self, field: impl Into<Field>, value: impl IntoExpr) -> Relate<Assign> {
        self.assign(Assignment::set_subtract(field, value))
    }

    /// Adds the value to the array field unless it holds it already:
    /// `SET field +?= value`.
    #[must_use]
    pub fn set_add_unique(self, field: impl Into<Field>, value: impl IntoExpr) -> Relate<Assign> {
        self.assign(Assignment::set_add_unique(field, value))
    }

    /// Sets the edge's fields from the document: `CONTENT document`.
    /// A value binds as one variable, and a value that turns into
    /// `NONE` or `NULL` is written as the keyword. An expression renders in
    /// place: [`Expr::object`], [`Expr::param`], a [`Field`], a subquery.
    /// SurrealDB checks the document when the query runs; it must be an object.
    /// A [`Raw`](crate::query::Raw) document holds one expression, no
    /// further clauses.
    #[must_use]
    pub fn content(mut self, document: impl IntoExpr) -> Relate<Content> {
        self.data = Data::content(document);
        self.into_state()
    }
}

impl Relate<Assign> {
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

impl<D: DataState> Relate<D> {
    /// Fails, or returns the one edge, instead of an array:
    /// `RELATE ONLY`.
    ///
    /// The builder doesn't check the ends: SurrealDB fails at run time
    /// when an `ONLY` statement gives more than one edge, as an array end
    /// can.
    #[must_use]
    pub fn only(mut self) -> Self {
        self.only = true;
        self
    }

    /// Updates the edge when one with the same id exists already:
    /// `RELATE OR UPDATE`. It matters with an edge given as a
    /// [`RecordId`]. The update can't change the edge's ends: SurrealDB
    /// fails when `from` or `to` differs from the existing edge's.
    ///
    /// On SurrealDB 4.0 a plain `RELATE` to an existing edge id with the
    /// same ends updates that edge too. `or_update()` states the intent,
    /// so the query doesn't depend on that behaviour.
    #[must_use]
    pub fn or_update(mut self) -> Self {
        self.or_update = true;
        self
    }

    /// What the statement gives back: `RETURN ..`. Replaces an earlier
    /// call.
    #[must_use]
    pub fn returning(mut self, returning: Returning) -> Self {
        self.returning = Some(returning);
        self
    }

    /// Stops the statement after this long: `TIMEOUT 2s`, written into the
    /// text. Replaces an earlier call.
    #[must_use]
    pub fn timeout(mut self, timeout: impl Into<Duration>) -> Self {
        self.timeout = Some(timeout.into());
        self
    }

    /// Renders the SurrealQL text, without a trailing `;`, and the
    /// variables.
    ///
    /// # Errors
    ///
    /// Fails with a [`QueryError`] naming the clause on an empty edge table
    /// name (`relate`), an empty field path, an empty `RETURN` field list,
    /// an invalid function name, or a binding that clashes.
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

    fn assign(mut self, assignment: Assignment) -> Relate<Assign> {
        self.data.assign(assignment);
        self.into_state()
    }

    fn into_state<E: DataState>(self) -> Relate<E> {
        Relate {
            only: self.only,
            or_update: self.or_update,
            from: self.from,
            edge: self.edge,
            to: self.to,
            data: self.data,
            returning: self.returning,
            timeout: self.timeout,
            state: PhantomData,
        }
    }
}

impl Edge {
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        match &self.kind {
            EdgeKind::Table(table) => table.render(writer, "relate"),
            EdgeKind::Expr(expr) => expr.render_in_relate(writer, "relate"),
        }
    }
}

impl From<&str> for Edge {
    fn from(table: &str) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<String> for Edge {
    fn from(table: String) -> Self {
        Self::from(Table::from(table))
    }
}

impl From<Table> for Edge {
    fn from(table: Table) -> Self {
        Self {
            kind: EdgeKind::Table(Target::from(table)),
        }
    }
}

impl From<RecordId> for Edge {
    fn from(record: RecordId) -> Self {
        Self::from(Expr::value(record))
    }
}

impl From<Expr> for Edge {
    fn from(expr: Expr) -> Self {
        Self {
            kind: EdgeKind::Expr(expr),
        }
    }
}

impl<D: DataState> Clone for Relate<D> {
    fn clone(&self) -> Self {
        Self {
            only: self.only,
            or_update: self.or_update,
            from: self.from.clone(),
            edge: self.edge.clone(),
            to: self.to.clone(),
            data: self.data.clone(),
            returning: self.returning.clone(),
            timeout: self.timeout,
            state: PhantomData,
        }
    }
}

impl<D: DataState> fmt::Debug for Relate<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Every bound value sits in an `Expr`, whose `Debug` prints it as
        // `<redacted>`.
        formatter
            .debug_struct("Relate")
            .field("only", &self.only)
            .field("or_update", &self.or_update)
            .field("from", &self.from)
            .field("edge", &self.edge)
            .field("to", &self.to)
            .field("data", &self.data)
            .field("returning", &self.returning)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl<D: DataState> Sealed for Relate<D> {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("RELATE ");
        if self.only {
            writer.push_str("ONLY ");
        }
        if self.or_update {
            writer.push_str("OR UPDATE ");
        }
        self.from.render_in_relate(writer, "relate")?;
        writer.push_str("->");
        self.edge.render(writer)?;
        writer.push_str("->");
        self.to.render_in_relate(writer, "relate")?;
        self.data.render(writer)?;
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

impl<D: DataState> Statement for Relate<D> {}

impl<D: DataState + 'static> IntoExpr for Relate<D> {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl<D: DataState + 'static> From<Relate<D>> for Target {
    fn from(relate: Relate<D>) -> Self {
        Self::from(Expr::from_statement(relate))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration as StdDuration;

    use super::*;
    use crate::query::{Batch, Block, Create, Raw, Select, Selection, TopLevelStatement};
    use crate::types::SurrealValue;
    use crate::types::{Object, Value};

    fn person() -> RecordId {
        RecordId::new("person", "tobie")
    }

    fn sql<D: DataState>(relate: Relate<D>) -> String {
        match relate.build() {
            Ok(query) => query.sql().to_string(),
            Err(error) => format!("error: {error}"),
        }
    }

    fn inlined<D: DataState>(relate: Relate<D>) -> String {
        relate
            .build_with(BuildOptions::new().inline_trusted_values())
            .unwrap()
            .sql()
            .to_string()
    }

    #[test]
    fn a_relate_renders_its_ends_and_edge() {
        let query = Relate::new(person(), "likes", Expr::param("post"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "RELATE $qb_0->likes->$post");
        assert_eq!(query.variables().get("qb_0"), Some(&person().into_value()));
    }

    #[test]
    fn the_section_six_examples_render_exactly() {
        let query = Relate::new(person(), "likes", RecordId::new("article", 1))
            .set("liked_at", "now")
            .returning(Returning::After)
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "RELATE $qb_0->likes->$qb_1 SET liked_at = $qb_2 RETURN AFTER"
        );
        assert_eq!(query.variables().len(), 3);

        let query = Relate::new(
            Expr::param("user").part("id"),
            "likes",
            Select::value(Expr::field("id")).from("article"),
        )
        .build()
        .unwrap();
        assert_eq!(
            query.sql(),
            "RELATE ($user.id)->likes->(SELECT VALUE id FROM article)"
        );
        assert!(query.variables().is_empty());

        let mut document = Object::new();
        document.insert("weight", 2_i64);
        let query = Relate::new(person(), RecordId::new("likes", 5), person())
            .or_update()
            .content(document.clone())
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "RELATE OR UPDATE $qb_0->$qb_1->$qb_2 CONTENT $qb_3"
        );
        assert_eq!(
            query.variables().get("qb_1"),
            Some(&RecordId::new("likes", 5).into_value())
        );
        assert_eq!(query.variables().get("qb_3"), Some(&document.into_value()));
    }

    #[test]
    fn bound_values_parameters_and_statements_render_bare_as_ends() {
        let array = vec![person(), RecordId::new("person", "jaime")];
        assert_eq!(
            sql(Relate::new(array, "likes", Expr::param("post"))),
            "RELATE $qb_0->likes->$post"
        );
        let nested = Create::new("person").set("name", "x");
        assert_eq!(
            sql(Relate::new(nested, "likes", person())),
            "RELATE (CREATE person SET name = $qb_0)->likes->$qb_1"
        );
    }

    #[test]
    fn paths_fields_operators_and_raw_ends_render_in_parentheses() {
        assert_eq!(
            sql(Relate::new(
                Expr::field("id"),
                "likes",
                Expr::param("a").part("target")
            )),
            "RELATE (id)->likes->($a.target)"
        );
        assert_eq!(
            sql(Relate::new(
                Expr::param("a").or(Expr::param("b")),
                "likes",
                Raw::new("person:1")
            )),
            "RELATE ($a OR $b)->likes->(person:1)"
        );
    }

    #[test]
    fn ends_written_as_text_render_in_parentheses() {
        assert_eq!(
            sql(Relate::new(Expr::inline(person()), "likes", Expr::none())),
            "RELATE (person:tobie)->likes->(NONE)"
        );
        assert_eq!(
            sql(Relate::new(Expr::null(), "likes", Expr::param("b"))),
            "RELATE (NULL)->likes->$b"
        );
        assert_eq!(
            inlined(Relate::new(person(), "likes", vec![person()])),
            "RELATE (person:tobie)->likes->([person:tobie])"
        );
    }

    #[test]
    fn an_expression_edge_renders_bare_as_a_parameter_and_grouped_otherwise() {
        assert_eq!(
            sql(Relate::new(person(), Expr::param("edge"), person())),
            "RELATE $qb_0->$edge->$qb_1"
        );
        let table = Expr::function("type::table", [Expr::value("likes")]);
        assert_eq!(
            sql(Relate::new(person(), table, person())),
            "RELATE $qb_0->(type::table($qb_1))->$qb_2"
        );
        assert_eq!(
            inlined(Relate::new(person(), RecordId::new("likes", 5), person())),
            "RELATE (person:tobie)->(likes:5)->(person:tobie)"
        );
    }

    #[test]
    fn a_table_edge_is_escaped_and_an_empty_one_fails_naming_relate() {
        assert_eq!(
            sql(Relate::new(person(), String::from("user-likes"), person())),
            "RELATE $qb_0->`user-likes`->$qb_1"
        );
        assert_eq!(
            sql(Relate::new(person(), Table::from("likes"), person())),
            "RELATE $qb_0->likes->$qb_1"
        );
        let error = Relate::new(person(), "", person()).build().unwrap_err();
        assert!(
            matches!(
                error,
                QueryError::EmptyName {
                    clause: "relate",
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn clauses_render_in_grammar_order_whatever_the_call_order() {
        let relate = Relate::new(person(), "likes", person())
            .timeout(StdDuration::from_secs(2))
            .returning(Returning::Diff)
            .or_update()
            .only()
            .set("a", 1_i64)
            .set_add("tags", "x")
            .set_subtract("n", 1_i64)
            .set_add_unique("seen", "y");
        assert_eq!(
            sql(relate),
            "RELATE ONLY OR UPDATE $qb_0->likes->$qb_1 SET a = $qb_2, tags += $qb_3, \
             n -= $qb_4, seen +?= $qb_5 RETURN DIFF TIMEOUT 2s"
        );
    }

    #[test]
    fn returning_and_timeout_replace_an_earlier_call() {
        let relate = Relate::new(person(), "likes", person())
            .returning(Returning::Diff)
            .timeout(StdDuration::from_secs(1))
            .returning(Returning::None)
            .timeout(StdDuration::from_millis(1500));
        assert_eq!(
            sql(relate),
            "RELATE $qb_0->likes->$qb_1 RETURN NONE TIMEOUT 1s500ms"
        );
    }

    #[test]
    fn each_return_form_renders_after_the_data_clause() {
        let cases = [
            (Returning::None, "RETURN NONE"),
            (Returning::Null, "RETURN NULL"),
            (Returning::Diff, "RETURN DIFF"),
            (Returning::After, "RETURN AFTER"),
            (Returning::Before, "RETURN BEFORE"),
            (
                Returning::value(Expr::field("weight")),
                "RETURN VALUE weight",
            ),
            (
                Returning::fields([Selection::field("w"), Selection::field("target").alias("t")]),
                "RETURN w, target AS t",
            ),
        ];
        for (returning, expected) in cases {
            assert_eq!(
                sql(Relate::new(Expr::param("a"), "likes", Expr::param("b"))
                    .set("w", Expr::inline(1))
                    .returning(returning)),
                format!("RELATE $a->likes->$b SET w = 1 {expected}")
            );
        }
    }

    #[test]
    fn a_none_or_null_document_renders_the_keyword() {
        let relate = Relate::new(Expr::param("a"), "likes", Expr::param("b"));
        assert_eq!(
            sql(relate.clone().content(Value::Null)),
            "RELATE $a->likes->$b CONTENT NULL"
        );
        assert_eq!(
            sql(relate.content(None::<Object>)),
            "RELATE $a->likes->$b CONTENT NONE"
        );
    }

    #[test]
    fn an_empty_field_or_return_list_fails_the_build() {
        let relate = Relate::new(Expr::param("a"), "likes", Expr::param("b"));
        assert_eq!(
            sql(relate.clone().set("", 1_i64)),
            "error: empty field path in `set`"
        );
        assert_eq!(
            sql(relate.returning(Returning::fields(Vec::<Selection>::new()))),
            "error: empty list in `return`, which needs at least one item"
        );
    }

    #[test]
    fn a_nested_relate_renders_in_parentheses_and_numbers_on() {
        let relate = Relate::new(person(), "likes", person()).set("w", 3_i64);
        let outer = Create::new(RecordId::new("log", 1))
            .set("first", "outer")
            .set("made", relate.clone())
            .build()
            .unwrap();
        assert_eq!(
            outer.sql(),
            "CREATE $qb_0 SET first = $qb_1, made = (RELATE $qb_2->likes->$qb_3 SET w = $qb_4)"
        );
        assert_eq!(outer.variables().get("qb_4"), Some(&3_i64.into_value()));
        let nested = Select::all().from(relate).build().unwrap();
        assert_eq!(
            nested.sql(),
            "SELECT * FROM (RELATE $qb_0->likes->$qb_1 SET w = $qb_2)"
        );
    }

    #[test]
    fn a_relate_is_a_statement_an_expression_and_a_target() {
        fn assert_traits<T: Statement + TopLevelStatement + IntoExpr + Into<Target>>() {}
        assert_traits::<Relate>();
        assert_traits::<Relate<Assign>>();
        assert_traits::<Relate<Content>>();
        let relate = Relate::new(Expr::param("a"), "likes", Expr::param("b"));
        let _ = Block::from(relate.clone());
        let _ = Batch::new().statement(relate);
    }

    #[test]
    fn a_clone_builds_the_same_query_twice() {
        let relate = Relate::new(person(), "likes", person())
            .only()
            .set("w", 1_i64);
        let first = relate.clone().build().unwrap();
        let second = relate.build().unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn debug_redacts_bound_values() {
        let relate = Relate::new("hunter2", RecordId::new("likes", "edge-secret"), person())
            .set("password", "pass-secret")
            .returning(Returning::value(Expr::value("returned-secret")));
        let debug = format!("{relate:?}");
        assert!(
            debug.starts_with("Relate { only: false, or_update: false"),
            "{debug}"
        );
        assert!(debug.contains("<redacted>"), "{debug}");
        for secret in [
            "hunter2", "edge-secret", "pass-secret", "returned-secret", "tobie",
        ] {
            assert!(!debug.contains(secret), "{debug}");
        }
        let mut document = Object::new();
        document.insert("password", "doc-secret");
        let debug = format!(
            "{:?}",
            Relate::new(person(), "likes", person()).content(document)
        );
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("doc-secret"), "{debug}");
    }

    #[test]
    fn every_state_and_edge_is_send_sync_clone_and_debug() {
        fn assert_traits<T: Send + Sync + Clone + fmt::Debug>() {}
        assert_traits::<Relate<NoData>>();
        assert_traits::<Relate<Assign>>();
        assert_traits::<Relate<Content>>();
        assert_traits::<Edge>();
    }
}

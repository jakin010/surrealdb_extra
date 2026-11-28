use std::fmt;

use super::SelectFields;
use super::select_fields::Projection;
use crate::query::clause::{Explain, IndexHint, OrderBy};
use crate::query::redacted::Redacted;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    BuildOptions, Expr, Field, Group, IntoExpr, Order, Query, QueryError, Selection, Statement,
    Target,
};
use crate::types::{Datetime, Duration, ToSql};

/// A `SELECT` statement.
///
/// Start with [`Select::fields`], [`Select::all`] or [`Select::value`], then
/// give the targets with [`from`](SelectFields::from) or
/// [`from_only`](SelectFields::from_only). The clauses can be called in any
/// order and render in the order of the grammar:
///
/// ```text
/// SELECT (VALUE e | fields) [OMIT ..] FROM [ONLY] targets
/// [WITH NOINDEX | WITH INDEX ..] [WHERE ..] [SPLIT ..] [GROUP ..]
/// [ORDER BY ..] [LIMIT n] [START n] [FETCH ..] [VERSION ..] [TIMEOUT ..]
/// [FOR UPDATE] [TEMPFILES] [EXPLAIN [FULL]]
/// ```
///
/// A list clause (`omit`, `split`, `order`, `fetch`) adds to the items of
/// earlier calls. A single-value clause replaces an earlier call:
/// `condition`, `group`, `limit`, `start`, `version`, `timeout`, the index
/// hint (`with_index` and `with_noindex`, after either),
/// the random order (`order` after `order_random`, and the other way round)
/// and `explain`.
///
/// Values in the clauses are bound as `$qb_0`, `$qb_1`, … in the order of
/// the text. `LIMIT`, `START` and `TIMEOUT` are written into the text.
///
/// `build` fails with [`QueryError::EmptyList`] when a list clause was given
/// an empty list and nothing else (`fields`, `from`, `omit`, `split`,
/// `fetch`, `with_index`), or with the error of a clause's item. SurrealDB
/// 4.0 rejects grouping or splitting by a field the query doesn't select;
/// `build` doesn't check it.
///
/// Used as an expression or a target, the statement renders in parentheses
/// and its values number on from the outer query's. `Debug` prints each
/// bound value as `<redacted>`.
///
/// ```
/// use std::time::Duration;
///
/// use surrealdb_extra::query::{Expr, Order, Select};
///
/// let query = Select::fields(["name", "age"])
///     .from("person")
///     .condition(Expr::field("age").gte(18))
///     .order(Order::by("age").desc())
///     .limit(10)
///     .timeout(Duration::from_secs(5))
///     .build()?;
///
/// assert_eq!(
///     query.sql(),
///     "SELECT name, age FROM person WHERE age >= $qb_0 ORDER BY age DESC LIMIT 10 TIMEOUT 5s"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone)]
pub struct Select {
    projection: Projection,
    omit: Option<Vec<Field>>,
    only: bool,
    targets: Vec<Target>,
    index: Option<IndexHint>,
    condition: Option<Expr>,
    split: Option<Vec<Field>>,
    group: Option<Group>,
    order: Option<OrderBy>,
    limit: Option<u64>,
    start: Option<u64>,
    fetch: Option<Vec<Field>>,
    version: Option<Datetime>,
    timeout: Option<Duration>,
    for_update: bool,
    tempfiles: bool,
    explain: Option<Explain>,
}

impl Select {
    /// Selects a list of fields and expressions: `SELECT a, b AS c`.
    ///
    /// Each item is a [`Selection`]; a `&str` is a field path. An empty list
    /// makes `build` fail with [`QueryError::EmptyList`].
    #[must_use]
    pub fn fields<I>(selections: I) -> SelectFields
    where
        I: IntoIterator,
        I::Item: Into<Selection>,
    {
        SelectFields::new(Projection::Fields(
            selections.into_iter().map(Into::into).collect(),
        ))
    }

    /// Selects every field: `SELECT *`.
    #[must_use]
    pub fn all() -> SelectFields {
        SelectFields::new(Projection::Fields(vec![Selection::all()]))
    }

    /// Selects one expression and returns its values, not objects:
    /// `SELECT VALUE e`.
    #[must_use]
    pub fn value(expr: impl IntoExpr) -> SelectFields {
        SelectFields::new(Projection::Value(expr.into_expr()))
    }

    pub(super) fn new(projection: Projection, only: bool, targets: Vec<Target>) -> Self {
        Self {
            projection,
            omit: None,
            only,
            targets,
            index: None,
            condition: None,
            split: None,
            group: None,
            order: None,
            limit: None,
            start: None,
            fetch: None,
            version: None,
            timeout: None,
            for_update: false,
            tempfiles: false,
            explain: None,
        }
    }

    /// Returns one value instead of an array: `FROM ONLY`. Calling it again,
    /// or after [`from_only`](SelectFields::from_only), changes nothing.
    ///
    /// `build` doesn't count the rows: with several targets, or a target
    /// that gives several rows without `LIMIT 1`, SurrealDB fails at run
    /// time.
    ///
    /// ```
    /// use surrealdb_extra::query::Select;
    ///
    /// let query = Select::all().from("person").limit(1).only().build()?;
    /// assert_eq!(query.sql(), "SELECT * FROM ONLY person LIMIT 1");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn only(mut self) -> Self {
        self.only = true;
        self
    }

    /// Leaves fields out of the result: `OMIT a, b`. Adds to earlier calls.
    #[must_use]
    pub fn omit<I>(mut self, fields: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        Self::extend(&mut self.omit, fields);
        self
    }

    /// Uses only these indexes: `WITH INDEX a, b`. Replaces an earlier
    /// `with_index` or [`with_noindex`](Self::with_noindex).
    #[must_use]
    pub fn with_index<I>(mut self, names: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        self.index = Some(IndexHint::names(names));
        self
    }

    /// Reads the table without indexes: `WITH NOINDEX`. Replaces
    /// [`with_index`](Self::with_index).
    #[must_use]
    pub fn with_noindex(mut self) -> Self {
        self.index = Some(IndexHint::NoIndex);
        self
    }

    /// Keeps the rows that match: `WHERE e`. Replaces an earlier call.
    #[must_use]
    pub fn condition(mut self, condition: impl IntoExpr) -> Self {
        self.condition = Some(condition.into_expr());
        self
    }

    /// Splits each row into one row per item of the fields' arrays:
    /// `SPLIT a, b`. Adds to earlier calls.
    #[must_use]
    pub fn split<I>(mut self, fields: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        Self::extend(&mut self.split, fields);
        self
    }

    /// Groups the rows: `GROUP ALL` or `GROUP BY a, b`. Replaces an earlier
    /// call.
    #[must_use]
    pub fn group(mut self, group: Group) -> Self {
        self.group = Some(group);
        self
    }

    /// Orders the rows by one more item: `ORDER BY a, b`. Adds to earlier
    /// calls, and replaces [`order_random`](Self::order_random).
    #[must_use]
    pub fn order(mut self, order: Order) -> Self {
        self.order
            .get_or_insert_with(|| OrderBy::By(Vec::new()))
            .push(order);
        self
    }

    /// Orders the rows at random: `ORDER BY RAND()`. Replaces
    /// [`order`](Self::order).
    #[must_use]
    pub fn order_random(mut self) -> Self {
        self.order = Some(OrderBy::Random);
        self
    }

    /// Returns at most `limit` rows: `LIMIT n`, written into the text.
    /// Replaces an earlier call.
    #[must_use]
    pub fn limit(mut self, limit: u64) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Skips the first `start` rows: `START n`, written into the text.
    /// Replaces an earlier call.
    #[must_use]
    pub fn start(mut self, start: u64) -> Self {
        self.start = Some(start);
        self
    }

    /// Replaces the record IDs in the fields with the records they point
    /// to: `FETCH a, b`. Adds to earlier calls.
    #[must_use]
    pub fn fetch<I>(mut self, fields: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        Self::extend(&mut self.fetch, fields);
        self
    }

    /// Reads the data as it was at a point in time: `VERSION $qb_n`, with
    /// the datetime bound. Replaces an earlier call.
    ///
    /// The storage engine must keep versions; others fail at run time.
    #[must_use]
    pub fn version(mut self, version: impl Into<Datetime>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Stops the query after a duration: `TIMEOUT 5s`, written into the
    /// text. A [`std::time::Duration`] converts. Replaces an earlier call.
    #[must_use]
    pub fn timeout(mut self, timeout: impl Into<Duration>) -> Self {
        self.timeout = Some(timeout.into());
        self
    }

    /// Locks the selected records for update until the transaction ends:
    /// `FOR UPDATE`.
    #[must_use]
    pub fn for_update(mut self) -> Self {
        self.for_update = true;
        self
    }

    /// Lets the query write temporary files to disk: `TEMPFILES`.
    #[must_use]
    pub fn tempfiles(mut self) -> Self {
        self.tempfiles = true;
        self
    }

    /// Returns how the query would run, not its rows: `EXPLAIN`. Replaces
    /// [`explain_full`](Self::explain_full).
    #[must_use]
    pub fn explain(mut self) -> Self {
        self.explain = Some(Explain::Plain);
        self
    }

    /// Returns how the query would run and how many rows it reads:
    /// `EXPLAIN FULL`. Replaces [`explain`](Self::explain).
    #[must_use]
    pub fn explain_full(mut self) -> Self {
        self.explain = Some(Explain::Full);
        self
    }

    /// Renders the statement, without a trailing `;`.
    ///
    /// # Errors
    ///
    /// A [`QueryError`] when a list clause is empty, or a name, alias or
    /// function name in a clause is invalid.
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

    fn extend<I>(list: &mut Option<Vec<Field>>, fields: I)
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        list.get_or_insert_with(Vec::new)
            .extend(fields.into_iter().map(Into::into));
    }
}

impl Sealed for Select {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str("SELECT ");
        self.projection.render(writer)?;
        if let Some(omit) = &self.omit {
            writer.push_str(" OMIT ");
            Field::render_all(omit, writer, "omit")?;
        }
        writer.push_str(if self.only { " FROM ONLY " } else { " FROM " });
        Target::render_all(&self.targets, writer, "from")?;
        if let Some(index) = &self.index {
            writer.push_str(" ");
            index.render(writer)?;
        }
        if let Some(condition) = &self.condition {
            writer.push_str(" WHERE ");
            condition.render(writer, "where")?;
        }
        if let Some(split) = &self.split {
            writer.push_str(" SPLIT ");
            Field::render_all(split, writer, "split")?;
        }
        if let Some(group) = &self.group {
            writer.push_str(" ");
            group.render(writer)?;
        }
        if let Some(order) = &self.order {
            writer.push_str(" ");
            order.render(writer)?;
        }
        if let Some(limit) = self.limit {
            writer.push_str(&format!(" LIMIT {limit}"));
        }
        if let Some(start) = self.start {
            writer.push_str(&format!(" START {start}"));
        }
        if let Some(fetch) = &self.fetch {
            writer.push_str(" FETCH ");
            Field::render_all(fetch, writer, "fetch")?;
        }
        if let Some(version) = self.version {
            writer.push_str(" VERSION ");
            writer.push_value(version);
        }
        if let Some(timeout) = &self.timeout {
            writer.push_str(" TIMEOUT ");
            writer.push_str(&timeout.to_sql());
        }
        if self.for_update {
            writer.push_str(" FOR UPDATE");
        }
        if self.tempfiles {
            writer.push_str(" TEMPFILES");
        }
        if let Some(explain) = self.explain {
            writer.push_str(" ");
            explain.render(writer);
        }
        Ok(())
    }
}

impl Statement for Select {}

impl IntoExpr for Select {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl From<Select> for Target {
    fn from(select: Select) -> Self {
        Self::from(Expr::from_statement(select))
    }
}

impl fmt::Debug for Select {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Select")
            .field("projection", &self.projection)
            .field("omit", &self.omit)
            .field("only", &self.only)
            .field("targets", &self.targets)
            .field("index", &self.index)
            .field("condition", &self.condition)
            .field("split", &self.split)
            .field("group", &self.group)
            .field("order", &self.order)
            .field("limit", &self.limit)
            .field("start", &self.start)
            .field("fetch", &self.fetch)
            .field("version", &self.version.as_ref().map(|_| Redacted))
            .field("timeout", &self.timeout)
            .field("for_update", &self.for_update)
            .field("tempfiles", &self.tempfiles)
            .field("explain", &self.explain)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use crate::types::{RecordId, RecordIdKeyRange, SurrealValue, Value, Variables};

    fn datetime() -> Datetime {
        Datetime::from_str("2026-01-01T00:00:00Z").unwrap()
    }

    fn variables(values: Vec<(&str, Value)>) -> Variables {
        let mut variables = Variables::new();
        for (name, value) in values {
            variables.insert(name, value);
        }
        variables
    }

    fn sql(select: Select) -> String {
        let query = select.build().unwrap();
        query.sql().to_string()
    }

    fn assert_unbound(select: Select, expected: &str) {
        let query = select.build().unwrap();
        assert_eq!(query.sql(), expected);
        assert!(query.variables().is_empty(), "{query:?}");
    }

    fn empty_list_clause(select: Select) -> &'static str {
        match select.build() {
            Err(QueryError::EmptyList { clause }) => clause,
            other => panic!("expected an empty-list error, got {other:?}"),
        }
    }

    fn section_six_example() -> Select {
        Select::fields([
            Selection::field("name").alias("full_name"),
            Selection::expr(Expr::function("math::sum", [Expr::field("orders.total")]))
                .alias("spent"),
        ])
        .from(["person", "user-archive"])
        .omit(["password"])
        .with_index(["idx_age"])
        .condition(
            Expr::field("age")
                .gte(18)
                .and(Expr::field("tags").contains("vip")),
        )
        .split(["emails"])
        .group(Group::by(["full_name"]))
        .order(Order::by("spent").numeric().desc())
        .order(Order::by("full_name").collate().asc())
        .limit(10)
        .start(20)
        .fetch(["friends"])
        .version(datetime())
        .timeout(std::time::Duration::from_secs(5))
        .for_update()
        .tempfiles()
        .explain_full()
    }

    // `password` is a SurrealQL keyword, so it renders in backticks (R-10).
    const SECTION_SIX_SQL: &str = "SELECT name AS full_name, math::sum(orders.total) AS spent \
        OMIT `password` FROM person, `user-archive` WITH INDEX idx_age \
        WHERE age >= $qb_0 AND tags CONTAINS $qb_1 SPLIT emails GROUP BY full_name \
        ORDER BY spent NUMERIC DESC, full_name COLLATE ASC LIMIT 10 START 20 \
        FETCH friends VERSION $qb_2 TIMEOUT 5s FOR UPDATE TEMPFILES EXPLAIN FULL";

    #[test]
    fn the_section_six_example_renders_every_clause_with_three_variables() {
        let query = section_six_example().build().unwrap();
        assert_eq!(query.sql(), SECTION_SIX_SQL);
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 18_i64.into_value()),
                ("qb_1", "vip".to_string().into_value()),
                ("qb_2", datetime().into_value()),
            ])
        );
    }

    #[test]
    fn clauses_called_in_a_scrambled_order_render_in_the_grammar_order() {
        let scrambled = Select::fields([
            Selection::field("name").alias("full_name"),
            Selection::expr(Expr::function("math::sum", [Expr::field("orders.total")]))
                .alias("spent"),
        ])
        .from(["person", "user-archive"])
        .explain_full()
        .tempfiles()
        .for_update()
        .timeout(std::time::Duration::from_secs(5))
        .version(datetime())
        .fetch(["friends"])
        .start(20)
        .limit(10)
        .order(Order::by("spent").numeric().desc())
        .group(Group::by(["full_name"]))
        .split(["emails"])
        .condition(
            Expr::field("age")
                .gte(18)
                .and(Expr::field("tags").contains("vip")),
        )
        .order(Order::by("full_name").collate().asc())
        .with_index(["idx_age"])
        .omit(["password"]);
        let query = scrambled.build().unwrap();
        assert_eq!(query, section_six_example().build().unwrap());
        assert_eq!(query.sql(), SECTION_SIX_SQL);
    }

    #[test]
    fn list_clauses_append_on_repeated_calls() {
        assert_unbound(
            Select::all()
                .from(["a", "b"])
                .omit(["x"])
                .omit(["y", "z"])
                .split(["s"])
                .split(["t"])
                .order(Order::by("o"))
                .order(Order::by("p").desc())
                .fetch(["f"])
                .fetch(["g"]),
            "SELECT * OMIT x, y, z FROM a, b SPLIT s, t \
             ORDER BY o, p DESC FETCH f, g",
        );
    }

    #[test]
    fn targets_keep_the_order_given() {
        assert_unbound(
            Select::all().from(vec!["c", "a", "b"]),
            "SELECT * FROM c, a, b",
        );
        assert_unbound(Select::all().from("a"), "SELECT * FROM a");
    }

    #[test]
    fn single_value_clauses_replace_earlier_calls() {
        let later = Datetime::from_str("2027-02-03T04:05:06Z").unwrap();
        let query = Select::all()
            .from("a")
            .condition(Expr::field("x").eq(1))
            .condition(Expr::field("y").eq(2))
            .group(Group::all())
            .group(Group::by(["g"]))
            .limit(5)
            .limit(6)
            .start(7)
            .start(8)
            .version(datetime())
            .version(later)
            .timeout(std::time::Duration::from_secs(1))
            .timeout(std::time::Duration::from_secs(2))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "SELECT * FROM a WHERE y = $qb_0 GROUP BY g LIMIT 6 START 8 VERSION $qb_1 TIMEOUT 2s"
        );
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 2_i64.into_value()),
                ("qb_1", later.into_value()),
            ])
        );
        assert_unbound(
            Select::all()
                .from("a")
                .group(Group::by(["g"]))
                .group(Group::all()),
            "SELECT * FROM a GROUP ALL",
        );
    }

    #[test]
    fn order_and_order_random_replace_each_other_in_both_directions() {
        assert_unbound(
            Select::all()
                .from("a")
                .order(Order::by("x"))
                .order(Order::by("y"))
                .order_random(),
            "SELECT * FROM a ORDER BY RAND()",
        );
        assert_unbound(
            Select::all()
                .from("a")
                .order_random()
                .order(Order::by("x"))
                .order(Order::by("y")),
            "SELECT * FROM a ORDER BY x, y",
        );
        assert_unbound(
            Select::all().from("a").order_random().order_random(),
            "SELECT * FROM a ORDER BY RAND()",
        );
    }

    #[test]
    fn index_hints_and_explain_forms_share_one_slot() {
        assert_unbound(
            Select::all().from("a").with_index(["i"]).with_noindex(),
            "SELECT * FROM a WITH NOINDEX",
        );
        assert_unbound(
            Select::all().from("a").with_noindex().with_index(["i"]),
            "SELECT * FROM a WITH INDEX i",
        );
        assert_unbound(
            Select::all().from("a").with_index(["i"]).with_index(["j"]),
            "SELECT * FROM a WITH INDEX j",
        );
        assert_unbound(
            Select::all().from("a").explain_full().explain(),
            "SELECT * FROM a EXPLAIN",
        );
        assert_unbound(
            Select::all().from("a").explain().explain_full(),
            "SELECT * FROM a EXPLAIN FULL",
        );
    }

    #[test]
    fn limit_start_and_timeout_are_written_as_text() {
        assert_unbound(
            Select::all()
                .from("a")
                .limit(0)
                .start(20)
                .timeout(Duration::from_str("5s").unwrap()),
            "SELECT * FROM a LIMIT 0 START 20 TIMEOUT 5s",
        );
        assert_unbound(
            Select::all()
                .from("a")
                .limit(u64::MAX)
                .timeout(std::time::Duration::from_millis(1500)),
            "SELECT * FROM a LIMIT 18446744073709551615 TIMEOUT 1s500ms",
        );
    }

    #[test]
    fn the_projection_forms_render() {
        assert_unbound(Select::all().from("a"), "SELECT * FROM a");
        assert_unbound(
            Select::fields(["name", "address.city"]).from("a"),
            "SELECT name, address.city FROM a",
        );
        assert_unbound(
            Select::fields([Selection::all(), Selection::field("name").alias("n")]).from("a"),
            "SELECT *, name AS n FROM a",
        );
        assert_unbound(
            Select::value(Field::new("name")).from("a"),
            "SELECT VALUE name FROM a",
        );
        let query = Select::value(Expr::field("age") + 1)
            .from("a")
            .build()
            .unwrap();
        assert_eq!(query.sql(), "SELECT VALUE age + $qb_0 FROM a");
    }

    #[test]
    fn from_only_record_and_range_targets_render() {
        let query = Select::all()
            .from_only(RecordId::new("person", "tobie"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "SELECT * FROM ONLY $qb_0");
        assert_eq!(
            query.variables(),
            &variables(vec![(
                "qb_0",
                RecordId::new("person", "tobie").into_value()
            )])
        );
        let range = RecordId::new("person", RecordIdKeyRange::from(1..3));
        let query = Select::all().from(range.clone()).build().unwrap();
        assert_eq!(query.sql(), "SELECT * FROM $qb_0");
        assert_eq!(
            query.variables(),
            &variables(vec![("qb_0", range.into_value())])
        );
        assert_eq!(
            sql(Select::all().from_only(["a", "b"])),
            "SELECT * FROM ONLY a, b"
        );
    }

    #[test]
    fn only_renders_from_only_in_grammar_order_whatever_the_call_order() {
        let expected = "SELECT * FROM ONLY person WHERE ok LIMIT 1";
        assert_unbound(
            Select::all()
                .from("person")
                .condition(Field::new("ok"))
                .limit(1)
                .only(),
            expected,
        );
        assert_unbound(
            Select::all()
                .from("person")
                .only()
                .limit(1)
                .condition(Field::new("ok")),
            expected,
        );
    }

    #[test]
    fn only_called_again_or_after_from_only_changes_nothing() {
        let expected = "SELECT * FROM ONLY person LIMIT 1";
        assert_unbound(
            Select::all().from("person").limit(1).only().only(),
            expected,
        );
        assert_unbound(Select::all().from_only("person").limit(1).only(), expected);
    }

    #[test]
    fn index_names_are_escaped_like_names() {
        assert_unbound(
            Select::all().from("a").with_index(["idx-age", "select"]),
            "SELECT * FROM a WITH INDEX `idx-age`, `select`",
        );
    }

    #[test]
    fn each_empty_list_fails_build_naming_its_clause() {
        assert_eq!(
            empty_list_clause(Select::fields(Vec::<&str>::new()).from("a")),
            "fields"
        );
        assert_eq!(
            empty_list_clause(Select::all().from(Vec::<&str>::new())),
            "from"
        );
        assert_eq!(
            empty_list_clause(Select::all().from("a").omit(Vec::<&str>::new())),
            "omit"
        );
        assert_eq!(
            empty_list_clause(Select::all().from("a").split(Vec::<&str>::new())),
            "split"
        );
        assert_eq!(
            empty_list_clause(Select::all().from("a").fetch(Vec::<&str>::new())),
            "fetch"
        );
        assert_eq!(
            empty_list_clause(Select::all().from("a").with_index(Vec::<&str>::new())),
            "with index"
        );
        assert_eq!(
            empty_list_clause(Select::all().from("a").group(Group::by(Vec::<&str>::new()))),
            "group by"
        );
    }

    #[test]
    fn grouping_or_splitting_by_an_unselected_field_renders() {
        assert_unbound(
            Select::fields(["name"])
                .from("a")
                .split(["emails"])
                .group(Group::by(["city"])),
            "SELECT name FROM a SPLIT emails GROUP BY city",
        );
    }

    #[test]
    fn an_empty_list_followed_by_items_builds() {
        assert_unbound(
            Select::all()
                .from("a")
                .omit(Vec::<&str>::new())
                .omit(["x"])
                .with_index(Vec::<&str>::new())
                .with_index(["i"]),
            "SELECT * OMIT x FROM a WITH INDEX i",
        );
    }

    #[test]
    fn errors_of_clause_items_are_the_build_error() {
        assert_eq!(
            Select::all().from("a").with_index(["i", ""]).build(),
            Err(QueryError::EmptyName {
                kind: "index name",
                input: String::new(),
                clause: "with index",
            })
        );
        assert_eq!(
            Select::all().from("").build(),
            Err(QueryError::EmptyName {
                kind: "table name",
                input: String::new(),
                clause: "from",
            })
        );
        assert_eq!(
            Select::fields([Selection::field("a").alias("")])
                .from("t")
                .build(),
            Err(QueryError::EmptyAlias { clause: "fields" })
        );
        assert_eq!(
            Select::all().from("t").omit(["a..b"]).build(),
            Err(QueryError::EmptyName {
                kind: "field path",
                input: "a..b".to_string(),
                clause: "omit",
            })
        );
        assert_eq!(
            Select::all()
                .from("t")
                .condition(Expr::function("bad name", [1]))
                .build(),
            Err(QueryError::InvalidFunctionName {
                name: "bad name".to_string(),
            })
        );
        assert_eq!(
            Select::value(Expr::field("")).from("t").build(),
            Err(QueryError::EmptyName {
                kind: "field path",
                input: String::new(),
                clause: "value",
            })
        );
        assert_eq!(
            Select::all()
                .from("t")
                .order(Order::function("", [Expr::field("a")]))
                .build(),
            Err(QueryError::InvalidFunctionName {
                name: String::new(),
            })
        );
    }

    #[test]
    fn a_select_as_an_expression_renders_in_parentheses_numbering_on() {
        let inner = Select::value(Field::new("id"))
            .from("friend")
            .condition(Expr::field("score").gt(5));
        let query = Select::all()
            .from("person")
            .condition(
                Expr::field("age")
                    .gte(18)
                    .and(Expr::field("id").is_in(inner)),
            )
            .limit(3)
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "SELECT * FROM person WHERE age >= $qb_0 AND id IN \
             (SELECT VALUE id FROM friend WHERE score > $qb_1) LIMIT 3"
        );
        assert_eq!(
            query.variables(),
            &variables(vec![
                ("qb_0", 18_i64.into_value()),
                ("qb_1", 5_i64.into_value()),
            ])
        );
    }

    #[test]
    fn a_select_as_a_target_renders_in_parentheses_numbering_on() {
        let inner = Select::all()
            .from("person")
            .condition(Expr::field("age").gte(18));
        let query = Select::value(Expr::field("name"))
            .from([Target::from(inner), Target::from("other")])
            .condition(Expr::field("name").ne("x"))
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM (SELECT * FROM person WHERE age >= $qb_0), other \
             WHERE name != $qb_1"
        );
        assert_eq!(query.variables().len(), 2);
        let direct = Select::all()
            .from(Select::all().from("person"))
            .build()
            .unwrap();
        assert_eq!(direct.sql(), "SELECT * FROM (SELECT * FROM person)");
    }

    #[test]
    fn an_error_inside_a_nested_select_is_the_outer_build_error() {
        let inner = Select::all().from(Vec::<&str>::new());
        assert_eq!(
            Select::all()
                .from("a")
                .condition(Expr::field("id").is_in(inner))
                .build(),
            Err(QueryError::EmptyList { clause: "from" })
        );
    }

    #[test]
    fn rendering_as_a_statement_gives_the_same_query_as_build() {
        let mut writer = SqlWriter::new();
        Sealed::render(&section_six_example(), &mut writer).unwrap();
        assert_eq!(writer.finish(), section_six_example().build().unwrap());
        assert!(!SECTION_SIX_SQL.ends_with(';'));
    }

    #[test]
    fn a_cloned_select_builds_to_equal_queries() {
        let select = section_six_example();
        let first = select.clone().build().unwrap();
        let second = select.clone().build().unwrap();
        assert_eq!(first, second);
        assert_eq!(first, select.build().unwrap());
        let fields = Select::fields(["a"]);
        assert_eq!(
            fields.clone().from("t").build().unwrap(),
            fields.from("t").build().unwrap()
        );
    }

    #[test]
    fn debug_redacts_bound_values() {
        let select = Select::value(Expr::value("hunter2-value"))
            .from("user")
            .condition(Expr::field("password").eq("hunter2-secret"))
            .version(datetime())
            .limit(4);
        let debug = format!("{select:?}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(!debug.contains("2026"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(debug.contains("version: Some(<redacted>)"), "{debug}");
        assert!(debug.contains("limit: Some(4)"), "{debug}");
        assert!(debug.starts_with("Select {"), "{debug}");

        let fields = Select::value(Expr::value("hunter2-value"));
        let debug = format!("{fields:#?}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(debug.starts_with("SelectFields {"), "{debug}");
    }

    #[test]
    fn select_and_select_fields_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Select>();
        assert_send_sync::<SelectFields>();
    }
}

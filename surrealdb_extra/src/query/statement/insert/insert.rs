use std::fmt;
use std::marker::PhantomData;

use super::{InsertData, InsertFields, InsertInto, InsertRows, InsertValue};
use crate::query::clause::Assignment;
use crate::query::sql_writer::SqlWriter;
use crate::query::statement::Sealed;
use crate::query::{
    BuildOptions, Expr, Field, IntoExpr, Query, QueryError, Returning, Statement, TableRef, Target,
};
use crate::types::{Duration, ToSql};

/// An `INSERT` statement.
///
/// ```text
/// INSERT [RELATION] [IGNORE] [INTO table] data
///     [ON DUPLICATE KEY UPDATE ..] [RETURN ..] [TIMEOUT ..]
/// ```
///
/// A constructor names the table and gives an [`InsertInto`], whose data
/// methods give the `Insert`. The data form is part of the type, `D`:
///
/// - [`InsertInto::value`] gives `Insert<InsertValue>`: one value after the
///   table, an object, an array of objects, a parameter or a nested
///   statement.
/// - [`InsertInto::fields`] then [`InsertFields::values`] give
///   `Insert<InsertRows>`: a field list and `VALUES` rows, which offers more
///   [`values`](Insert::values) calls.
///
/// So an `INSERT` without data doesn't compile:
///
/// ```compile_fail
/// use surrealdb_extra::query::Insert;
///
/// let query = Insert::into("person").build();
/// ```
///
/// Inserting a record whose id exists fails at run time ("Database record
/// `person:1` already exists"), unless [`ignore`](Insert::ignore) skips the
/// row or an `on_duplicate_*` call updates the record. `IGNORE` and
/// `ON DUPLICATE KEY UPDATE` share one slot: a later call of one kind
/// replaces the other. Repeated `on_duplicate_*` calls add to the clause;
/// `returning` and `timeout` replace an earlier call.
///
/// Without `INTO`, each row's `id` must be a record id, which names its
/// table; a row whose `id` is not one fails at run time ("Cannot execute
/// INSERT statement where property 'id' is: 1").
///
/// A builder nests in an expression or as a target, in parentheses, its
/// values numbered on from the outer query's. `Debug` prints each bound
/// value as `<redacted>`.
///
/// ```
/// use surrealdb_extra::query::{Expr, Insert, Returning};
/// use surrealdb_extra::types::object;
///
/// let query = Insert::into("person")
///     .value(vec![object! { id: 1, name: "Tobie" }, object! { id: 2, name: "Jaime" }])
///     .on_duplicate_set_add("visits", 1)
///     .on_duplicate_set("name", Expr::param("input").part("name"))
///     .returning(Returning::After)
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "INSERT INTO person $qb_0 ON DUPLICATE KEY UPDATE visits += $qb_1, \
///      name = $input.name RETURN AFTER"
/// );
///
/// let query = Insert::into("person")
///     .fields(["id", "name"])
///     .values([Expr::value(1), Expr::value("Tobie")])
///     .values([Expr::value(2), Expr::value("Jaime")])
///     .ignore()
///     .build()?;
/// assert_eq!(
///     query.sql(),
///     "INSERT IGNORE INTO person (id, name) VALUES ($qb_0, $qb_1), ($qb_2, $qb_3)"
/// );
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
pub struct Insert<D: InsertData> {
    relation: bool,
    table: Option<TableRef>,
    data: Data,
    conflict: Option<Conflict>,
    returning: Option<Returning>,
    timeout: Option<Duration>,
    state: PhantomData<fn() -> D>,
}

#[derive(Clone, Debug)]
enum Data {
    Value(Expr),
    Rows {
        fields: Vec<Field>,
        rows: Vec<Vec<Expr>>,
    },
}

/// What happens when a row's id exists: `IGNORE` or
/// `ON DUPLICATE KEY UPDATE`.
#[derive(Clone, Debug)]
enum Conflict {
    Ignore,
    Update(Vec<Assignment>),
}

impl Insert<InsertValue> {
    /// Starts an `INSERT INTO table`: a table name, escaped like one, or
    /// [`TableRef::param`] (`INTO $table`), whose value is a table name or
    /// a `type::table(..)`. An empty name makes `build` fail with
    /// [`QueryError::EmptyName`] naming `insert`.
    ///
    /// ```
    /// use surrealdb_extra::query::{Insert, TableRef};
    /// use surrealdb_extra::types::object;
    ///
    /// let query = Insert::into(TableRef::param("table"))
    ///     .value(object! { name: "Tobie" })
    ///     .build()?;
    /// assert_eq!(query.sql(), "INSERT INTO $table $qb_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn into(table: impl Into<TableRef>) -> InsertInto {
        InsertInto {
            relation: false,
            table: Some(table.into()),
        }
    }

    /// Starts an `INSERT RELATION INTO table`: each row is an edge with
    /// `in` and `out`.
    ///
    /// ```
    /// use surrealdb_extra::query::Insert;
    /// use surrealdb_extra::types::{RecordId, object};
    ///
    /// let query = Insert::relation_into("likes")
    ///     .value(object! { "in": RecordId::new("person", 1), "out": RecordId::new("post", 1) })
    ///     .build()?;
    /// assert_eq!(query.sql(), "INSERT RELATION INTO likes $qb_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn relation_into(table: impl Into<TableRef>) -> InsertInto {
        InsertInto {
            relation: true,
            table: Some(table.into()),
        }
    }

    /// Starts an `INSERT` without `INTO`: each row's `id` is a record id,
    /// which names its table.
    ///
    /// ```
    /// use surrealdb_extra::query::Insert;
    /// use surrealdb_extra::types::{RecordId, object};
    ///
    /// let query = Insert::without_into()
    ///     .value(vec![
    ///         object! { id: RecordId::new("person", 1) },
    ///         object! { id: RecordId::new("post", 1) },
    ///     ])
    ///     .build()?;
    /// assert_eq!(query.sql(), "INSERT $qb_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn without_into() -> InsertInto {
        InsertInto {
            relation: false,
            table: None,
        }
    }

    /// Starts an `INSERT RELATION` without `INTO`: each row's `id` is a
    /// record id, which names its edge table.
    ///
    /// ```
    /// use surrealdb_extra::query::Insert;
    /// use surrealdb_extra::types::{RecordId, object};
    ///
    /// let query = Insert::relation_without_into()
    ///     .value(object! {
    ///         id: RecordId::new("likes", 1),
    ///         "in": RecordId::new("person", 1),
    ///         "out": RecordId::new("post", 1),
    ///     })
    ///     .build()?;
    /// assert_eq!(query.sql(), "INSERT RELATION $qb_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn relation_without_into() -> InsertInto {
        InsertInto {
            relation: true,
            table: None,
        }
    }

    pub(super) fn from_value(into: InsertInto, value: Expr) -> Self {
        Self::from_parts(into.relation, into.table, Data::Value(value))
    }
}

impl Insert<InsertRows> {
    pub(super) fn from_fields(insert: InsertFields, row: Vec<Expr>) -> Self {
        Self::from_parts(
            insert.relation,
            insert.table,
            Data::Rows {
                fields: insert.fields,
                rows: vec![row],
            },
        )
    }

    /// Adds a row to `VALUES`: one value for each field, in the field
    /// list's order. A row of another length makes `build` fail with
    /// [`QueryError::RowLength`], an empty one with
    /// [`QueryError::EmptyList`] naming `values`.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, Insert};
    ///
    /// let query = Insert::into("person")
    ///     .fields(["id", "name"])
    ///     .values([Expr::value(1), Expr::value("Tobie")])
    ///     .values([Expr::value(2), Expr::value("Jaime")])
    ///     .build()?;
    /// assert_eq!(
    ///     query.sql(),
    ///     "INSERT INTO person (id, name) VALUES ($qb_0, $qb_1), ($qb_2, $qb_3)"
    /// );
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn values<I>(mut self, row: I) -> Self
    where
        I: IntoIterator,
        I::Item: IntoExpr,
    {
        // `from_fields` is the only way to an `Insert<InsertRows>`, so the
        // data is always `Rows`.
        if let Data::Rows { rows, .. } = &mut self.data {
            rows.push(row.into_iter().map(IntoExpr::into_expr).collect());
        }
        self
    }
}

impl<D: InsertData> Insert<D> {
    /// Skips each row whose id exists: `INSERT IGNORE`. Replaces the
    /// `ON DUPLICATE KEY UPDATE` items of earlier `on_duplicate_*` calls.
    #[must_use]
    pub fn ignore(mut self) -> Self {
        self.conflict = Some(Conflict::Ignore);
        self
    }

    /// Sets the field of a record whose id exists to the value:
    /// `ON DUPLICATE KEY UPDATE field = value`. `$input` is the row being
    /// inserted ([`Expr::param("input")`](Expr::param)). Adds to earlier
    /// `on_duplicate_*` calls and replaces an earlier
    /// [`ignore`](Self::ignore).
    ///
    /// An empty field makes `build` fail with [`QueryError::EmptyName`]
    /// naming `on duplicate key update`.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, Insert};
    /// use surrealdb_extra::types::object;
    ///
    /// let query = Insert::into("person")
    ///     .value(object! { id: 1, name: "Tobie" })
    ///     .on_duplicate_set("name", Expr::param("input").part("name"))
    ///     .build()?;
    /// assert_eq!(
    ///     query.sql(),
    ///     "INSERT INTO person $qb_0 ON DUPLICATE KEY UPDATE name = $input.name"
    /// );
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[must_use]
    pub fn on_duplicate_set(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.on_duplicate(Assignment::set(field, value))
    }

    /// Adds the value to the field of a record whose id exists, a number
    /// or an array: `ON DUPLICATE KEY UPDATE field += value`. Otherwise as
    /// [`on_duplicate_set`](Self::on_duplicate_set).
    #[must_use]
    pub fn on_duplicate_set_add(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.on_duplicate(Assignment::set_add(field, value))
    }

    /// Subtracts the value from the field of a record whose id exists, a
    /// number or an array: `ON DUPLICATE KEY UPDATE field -= value`.
    /// Otherwise as [`on_duplicate_set`](Self::on_duplicate_set).
    #[must_use]
    pub fn on_duplicate_set_subtract(self, field: impl Into<Field>, value: impl IntoExpr) -> Self {
        self.on_duplicate(Assignment::set_subtract(field, value))
    }

    /// Adds the value to the array field of a record whose id exists,
    /// unless it holds it already: `ON DUPLICATE KEY UPDATE field +?= value`.
    /// Otherwise as [`on_duplicate_set`](Self::on_duplicate_set).
    #[must_use]
    pub fn on_duplicate_set_add_unique(
        self, field: impl Into<Field>, value: impl IntoExpr,
    ) -> Self {
        self.on_duplicate(Assignment::set_add_unique(field, value))
    }

    /// What the statement gives back: `RETURN ..`. Replaces an earlier
    /// call.
    #[must_use]
    pub fn returning(mut self, returning: Returning) -> Self {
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

    /// Renders the SurrealQL text, without a trailing `;`, and the
    /// variables.
    ///
    /// # Errors
    ///
    /// Fails with a [`QueryError`] naming the clause on an empty table
    /// name or parameter (`insert`), an empty field list (`fields`), an
    /// empty row (`values`), a row whose length differs from the field
    /// list's ([`QueryError::RowLength`]), an empty field path, an empty
    /// `RETURN` field list, an invalid function name, or a binding that
    /// clashes.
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

    fn from_parts(relation: bool, table: Option<TableRef>, data: Data) -> Self {
        Self {
            relation,
            table,
            data,
            conflict: None,
            returning: None,
            timeout: None,
            state: PhantomData,
        }
    }

    fn on_duplicate(mut self, assignment: Assignment) -> Self {
        match &mut self.conflict {
            Some(Conflict::Update(assignments)) => assignments.push(assignment),
            _ => self.conflict = Some(Conflict::Update(vec![assignment])),
        }
        self
    }
}

impl Data {
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        match self {
            Self::Value(value) => {
                writer.push_str(" ");
                value.render(writer, "value")
            }
            Self::Rows { fields, rows } => {
                writer.push_str(" (");
                Field::render_all(fields, writer, "fields")?;
                writer.push_str(") VALUES ");
                for (position, row) in rows.iter().enumerate() {
                    if row.is_empty() {
                        return Err(QueryError::EmptyList { clause: "values" });
                    }
                    if row.len() != fields.len() {
                        return Err(QueryError::RowLength {
                            expected: fields.len(),
                            found: row.len(),
                            row: position,
                        });
                    }
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    writer.push_str("(");
                    for (column, value) in row.iter().enumerate() {
                        if column > 0 {
                            writer.push_str(", ");
                        }
                        value.render(writer, "values")?;
                    }
                    writer.push_str(")");
                }
                Ok(())
            }
        }
    }
}

impl<D: InsertData> Clone for Insert<D> {
    fn clone(&self) -> Self {
        Self {
            relation: self.relation,
            table: self.table.clone(),
            data: self.data.clone(),
            conflict: self.conflict.clone(),
            returning: self.returning.clone(),
            timeout: self.timeout,
            state: PhantomData,
        }
    }
}

impl<D: InsertData> fmt::Debug for Insert<D> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Every bound value sits in an `Expr`, whose `Debug` prints it as
        // `<redacted>`.
        formatter
            .debug_struct("Insert")
            .field("relation", &self.relation)
            .field("table", &self.table)
            .field("data", &self.data)
            .field("conflict", &self.conflict)
            .field("returning", &self.returning)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl<D: InsertData> Sealed for Insert<D> {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        writer.push_str(if self.relation {
            "INSERT RELATION"
        } else {
            "INSERT"
        });
        if let Some(Conflict::Ignore) = self.conflict {
            writer.push_str(" IGNORE");
        }
        if let Some(table) = &self.table {
            writer.push_str(" INTO ");
            table.render(writer, "insert")?;
        }
        self.data.render(writer)?;
        if let Some(Conflict::Update(assignments)) = &self.conflict {
            writer.push_str(" ON DUPLICATE KEY UPDATE ");
            Assignment::render_all(assignments, writer, "on duplicate key update")?;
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

impl<D: InsertData> Statement for Insert<D> {}

impl<D: InsertData + 'static> IntoExpr for Insert<D> {
    fn into_expr(self) -> Expr {
        Expr::from_statement(self)
    }
}

impl<D: InsertData + 'static> From<Insert<D>> for Target {
    fn from(insert: Insert<D>) -> Self {
        Self::from(Expr::from_statement(insert))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration as StdDuration;

    use super::*;
    use crate::query::{Batch, Block, Select, TopLevelStatement};
    use crate::types::{Array, SurrealValue, Value, object};

    fn sql<D: InsertData>(insert: Insert<D>) -> String {
        insert.build().unwrap().sql().to_string()
    }

    #[test]
    fn into_needs_no_type_annotation() {
        let into = Insert::into("person");
        assert!(format!("{into:?}").starts_with("InsertInto"));
    }

    #[test]
    fn each_constructor_renders_its_keywords() {
        let value = || Expr::param("rows");
        assert_eq!(
            sql(Insert::into("person").value(value())),
            "INSERT INTO person $rows"
        );
        assert_eq!(
            sql(Insert::relation_into("likes").value(value())),
            "INSERT RELATION INTO likes $rows"
        );
        assert_eq!(sql(Insert::without_into().value(value())), "INSERT $rows");
        assert_eq!(
            sql(Insert::relation_without_into().value(value())),
            "INSERT RELATION $rows"
        );
        assert_eq!(
            sql(Insert::into(TableRef::param("table")).value(value())),
            "INSERT INTO $table $rows"
        );
    }

    #[test]
    fn ignore_renders_after_relation_and_before_into() {
        assert_eq!(
            sql(Insert::relation_into("likes")
                .value(Expr::param("e"))
                .ignore()),
            "INSERT RELATION IGNORE INTO likes $e"
        );
        assert_eq!(
            sql(Insert::relation_without_into()
                .value(Expr::param("e"))
                .ignore()),
            "INSERT RELATION IGNORE $e"
        );
    }

    #[test]
    fn the_later_of_ignore_and_on_duplicate_wins() {
        let insert = Insert::into("t").value(Expr::param("d"));
        assert_eq!(
            sql(insert.clone().on_duplicate_set("a", 1).ignore()),
            "INSERT IGNORE INTO t $d"
        );
        assert_eq!(
            sql(insert
                .clone()
                .ignore()
                .on_duplicate_set("a", Expr::param("x"))),
            "INSERT INTO t $d ON DUPLICATE KEY UPDATE a = $x"
        );
        assert_eq!(
            sql(insert
                .on_duplicate_set("a", Expr::param("x"))
                .ignore()
                .on_duplicate_set_add("b", Expr::param("y"))),
            "INSERT INTO t $d ON DUPLICATE KEY UPDATE b += $y"
        );
    }

    #[test]
    fn on_duplicate_calls_add_with_all_four_operators() {
        let query = Insert::into("t")
            .value(Expr::param("d"))
            .on_duplicate_set("a", 1)
            .on_duplicate_set_add("b", 2)
            .on_duplicate_set_subtract("c", 3)
            .on_duplicate_set_add_unique("d", 4)
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "INSERT INTO t $d ON DUPLICATE KEY UPDATE a = $qb_0, b += $qb_1, c -= $qb_2, \
             d +?= $qb_3"
        );
        assert_eq!(query.variables().len(), 4);
    }

    #[test]
    fn clauses_render_in_grammar_order_whatever_the_call_order() {
        let query = Insert::into("t")
            .fields(["a"])
            .values([1])
            .timeout(StdDuration::from_secs(1))
            .returning(Returning::After)
            .on_duplicate_set("n", 2)
            .values([3]);
        assert_eq!(
            sql(query),
            "INSERT INTO t (a) VALUES ($qb_0), ($qb_1) ON DUPLICATE KEY UPDATE n = $qb_2 \
             RETURN AFTER TIMEOUT 1s"
        );
    }

    #[test]
    fn rows_bind_their_values_in_order() {
        let query = Insert::into("person")
            .fields(["id", "name"])
            .values([Expr::value(1), Expr::value("Tobie")])
            .values([Expr::value(2), Expr::value("Jaime")])
            .build()
            .unwrap();
        assert_eq!(
            query.sql(),
            "INSERT INTO person (id, name) VALUES ($qb_0, $qb_1), ($qb_2, $qb_3)"
        );
        assert_eq!(query.variables().get("qb_3"), Some(&"Jaime".into_value()));
    }

    #[test]
    fn inlined_values_render_as_literals() {
        let query = Insert::into("person")
            .fields(["id", "name"])
            .values([Expr::value(1), Expr::value("Tobie")])
            .build_with(BuildOptions::new().inline_trusted_values())
            .unwrap();
        assert_eq!(
            query.sql(),
            "INSERT INTO person (id, name) VALUES (1, 'Tobie')"
        );
        let query = Insert::into("person")
            .value(object! { id: 1 })
            .build_with(BuildOptions::new().inline_trusted_values())
            .unwrap();
        assert_eq!(query.sql(), "INSERT INTO person { id: 1 }");
    }

    #[test]
    fn none_and_an_empty_array_build() {
        assert_eq!(
            sql(Insert::into("t").value(Expr::none())),
            "INSERT INTO t NONE"
        );
        let query = Insert::into("t").value(Array::new()).build().unwrap();
        assert_eq!(query.sql(), "INSERT INTO t $qb_0");
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&Value::Array(Array::new()))
        );
    }

    #[test]
    fn each_error_names_its_input() {
        let error = Insert::into("").value(1).build().unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyName {
                clause: "insert",
                ..
            }
        ));
        let error = Insert::into(TableRef::param(""))
            .value(1)
            .build()
            .unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyName {
                clause: "insert",
                ..
            }
        ));
        let error = Insert::into("t")
            .fields(Vec::<Field>::new())
            .values([1])
            .build()
            .unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "fields" });
        let error = Insert::into("t")
            .fields(["a"])
            .values(Vec::<Expr>::new())
            .build()
            .unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "values" });
        let error = Insert::into("t")
            .fields(["a", "b"])
            .values([1, 2])
            .values([1, 2, 3])
            .build()
            .unwrap_err();
        assert_eq!(
            error,
            QueryError::RowLength {
                expected: 2,
                found: 3,
                row: 1
            }
        );
        let error = Insert::into("t")
            .value(1)
            .on_duplicate_set("", 1)
            .build()
            .unwrap_err();
        assert!(matches!(
            error,
            QueryError::EmptyName {
                clause: "on duplicate key update",
                ..
            }
        ));
    }

    #[test]
    fn an_insert_is_a_statement_an_expression_and_a_target() {
        fn assert_traits<T: Statement + TopLevelStatement + IntoExpr + Into<Target>>() {}
        assert_traits::<Insert<InsertValue>>();
        assert_traits::<Insert<InsertRows>>();
        let insert = Insert::into("person").value(object! { id: 1 });
        let nested = Select::all()
            .from(insert.clone())
            .condition(Expr::field("a").eq(insert.clone()))
            .build()
            .unwrap();
        assert_eq!(
            nested.sql(),
            "SELECT * FROM (INSERT INTO person $qb_0) WHERE a = (INSERT INTO person $qb_1)"
        );
        let _ = Block::from(insert.clone());
        let _ = Batch::new().statement(insert);
    }

    #[test]
    fn debug_redacts_every_value() {
        let insert = Insert::into("person")
            .fields(["name"])
            .values(["secret"])
            .on_duplicate_set("name", "hidden");
        let printed = format!("{insert:?}");
        assert!(!printed.contains("secret"), "{printed}");
        assert!(!printed.contains("hidden"), "{printed}");
        let printed = format!("{:?}", Insert::into("person").value("secret"));
        assert!(!printed.contains("secret"), "{printed}");
    }

    #[test]
    fn insert_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + Clone + fmt::Debug>() {}
        assert_send_sync::<Insert<InsertValue>>();
        assert_send_sync::<Insert<InsertRows>>();
        assert_send_sync::<InsertInto>();
        assert_send_sync::<InsertFields>();
    }
}

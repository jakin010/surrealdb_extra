use super::IntoRecordKey;
#[cfg(feature = "query")]
use crate::query::{
    Create, Delete, Field, Insert, InsertInto, IntoExpr, NoData, Select, Selection, Update, Upsert,
};
use crate::types::RecordId;

/// A database table. Derive it with `#[derive(Table)]`.
///
#[cfg_attr(
    feature = "query",
    doc = "With the `query` feature, every table also gets query shortcuts:
[`select`](Table::select), [`select_all`](Table::select_all),
[`select_value`](Table::select_value), [`select_field`](Table::select_field),
[`create`](Table::create), [`create_record`](Table::create_record),
[`update`](Table::update), [`update_record`](Table::update_record),
[`upsert`](Table::upsert), [`upsert_record`](Table::upsert_record),
[`insert`](Table::insert),
[`delete`](Table::delete) and [`delete_record`](Table::delete_record).
They start a builder of [`crate::query`] aimed at the table or at one of
its records."
)]
#[cfg_attr(
    not(feature = "query"),
    doc = "With the `query` feature, every table also gets query shortcuts:
`select`, `select_all`, `select_value`, `select_field`, `create`,
`create_record`, `update`, `update_record`, `upsert`, `upsert_record`,
`insert`, `delete` and `delete_record`. They start a query builder
aimed at the table or at one of its records."
)]
///
/// A shortcut is an ordinary trait method. When the struct has an inherent
/// method of the same name, `Person::select(..)` calls the inherent one, and
/// `<Person as Table>::select(..)` calls the shortcut. When another trait
/// with a method of the same name is in scope, `Person::select(..)` is
/// ambiguous, and `<Person as Table>::select(..)` resolves it too.
pub trait Table {
    /// The table's name in the database.
    const TABLE_NAME: &'static str;

    /// Creates a record ID in this table, e.g. `user:abc`.
    ///
    /// The key is any [`IntoRecordKey`]: a `&str`, `String`, `i64`,
    /// `uuid::Uuid`, or any other type [`RecordIdKey`](crate::types::RecordIdKey)
    /// converts from.
    ///
    /// ```
    /// use surrealdb_extra::table::Table;
    /// use surrealdb_extra::types::RecordId;
    ///
    /// #[derive(Table)]
    /// #[table(name = "person")]
    /// struct Person;
    ///
    /// assert_eq!(Person::create_record_id("tobie"), RecordId::new("person", "tobie"));
    /// assert_eq!(Person::create_record_id(42), RecordId::new("person", 42));
    /// ```
    fn create_record_id(id: impl IntoRecordKey) -> RecordId {
        RecordId::new(Self::TABLE_NAME, id.into_record_key())
    }

    /// Selects a list of fields from this table: `SELECT a, b FROM person`.
    ///
    /// The same as [`Select::fields`]`(selections).from(Self::TABLE_NAME)`.
    ///
    /// ```
    /// use surrealdb_extra::table::Table;
    ///
    /// #[derive(Table)]
    /// #[table(name = "person")]
    /// struct Person;
    ///
    /// let query = Person::select(["name", "age"]).build()?;
    /// assert_eq!(query.sql(), "SELECT name, age FROM person");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[cfg(feature = "query")]
    fn select<I>(selections: I) -> Select
    where
        I: IntoIterator,
        I::Item: Into<Selection>,
    {
        Select::fields(selections).from(Self::TABLE_NAME)
    }

    /// Selects every field from this table: `SELECT * FROM person`.
    ///
    /// The same as [`Select::all`]`().from(Self::TABLE_NAME)`.
    #[cfg(feature = "query")]
    fn select_all() -> Select {
        Select::all().from(Self::TABLE_NAME)
    }

    /// Selects one expression's values from this table, not objects:
    /// `SELECT VALUE id FROM person`.
    ///
    /// The same as [`Select::value`]`(expr).from(Self::TABLE_NAME)`. As
    /// everywhere an expression is taken, a string is a bound value, so a
    /// field is named with [`Field`] or
    /// [`Expr::field`](crate::query::Expr::field). To select one field,
    /// [`select_field`](Table::select_field) takes its name directly.
    ///
    /// ```
    /// use surrealdb_extra::query::{Expr, Field};
    /// use surrealdb_extra::table::Table;
    ///
    /// #[derive(Table)]
    /// #[table(name = "person")]
    /// struct Person;
    ///
    /// let query = Person::select_value(Field::new("id"))
    ///     .condition(Expr::field("age").gte(18))
    ///     .build()?;
    /// assert_eq!(query.sql(), "SELECT VALUE id FROM person WHERE age >= $qb_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[cfg(feature = "query")]
    fn select_value(expr: impl IntoExpr) -> Select {
        Select::value(expr).from(Self::TABLE_NAME)
    }

    /// Selects one field's values from this table, not objects:
    /// `SELECT VALUE id FROM person`.
    ///
    /// The same as [`Select::value`]`(field.into()).from(Self::TABLE_NAME)`.
    /// A string here names the field, unlike in
    /// [`select_value`](Table::select_value), where it is a bound value.
    ///
    /// ```
    /// use surrealdb_extra::table::Table;
    ///
    /// #[derive(Table)]
    /// #[table(name = "person")]
    /// struct Person;
    ///
    /// let query = Person::select_field("id").build()?;
    /// assert_eq!(query.sql(), "SELECT VALUE id FROM person");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[cfg(feature = "query")]
    fn select_field(field: impl Into<Field>) -> Select {
        Select::value(field.into()).from(Self::TABLE_NAME)
    }

    /// Creates a record in this table with a random ID: `CREATE person`.
    ///
    /// The same as [`Create::new`]`(types::Table::from(Self::TABLE_NAME))`.
    #[cfg(feature = "query")]
    fn create() -> Create<NoData> {
        Create::new(crate::types::Table::from(Self::TABLE_NAME))
    }

    /// Creates the record with this ID in this table: `CREATE $qb_0`, with
    /// `$qb_0` bound to the record ID.
    ///
    /// The same as [`Create::new`]`(Self::create_record_id(id))`.
    /// The key is any [`IntoRecordKey`], as for
    /// [`create_record_id`](Table::create_record_id).
    #[cfg(feature = "query")]
    fn create_record(id: impl IntoRecordKey) -> Create<NoData> {
        Create::new(Self::create_record_id(id))
    }

    /// Updates every record in this table: `UPDATE person`.
    ///
    /// The same as [`Update::new`]`(types::Table::from(Self::TABLE_NAME))`.
    #[cfg(feature = "query")]
    fn update() -> Update<NoData> {
        Update::new(crate::types::Table::from(Self::TABLE_NAME))
    }

    /// Updates the record with this ID in this table: `UPDATE $qb_0`, with
    /// `$qb_0` bound to the record ID.
    ///
    /// The same as [`Update::new`]`(Self::create_record_id(id))`.
    /// The key is any [`IntoRecordKey`], as for
    /// [`create_record_id`](Table::create_record_id).
    #[cfg(feature = "query")]
    fn update_record(id: impl IntoRecordKey) -> Update<NoData> {
        Update::new(Self::create_record_id(id))
    }

    /// Upserts records in this table: `UPSERT person`.
    ///
    /// The same as [`Upsert::new`]`(types::Table::from(Self::TABLE_NAME))`.
    /// With a [`condition`](Upsert::condition), the database updates the
    /// matching records, or creates one record when none match. Without one,
    /// it creates one new record and changes none of the others.
    ///
    /// ```
    /// use surrealdb_extra::query::Expr;
    /// use surrealdb_extra::table::Table;
    ///
    /// #[derive(Table)]
    /// #[table(name = "person")]
    /// struct Person;
    ///
    /// let query = Person::upsert()
    ///     .set("active", true)
    ///     .condition(Expr::field("name").eq("Tobie"))
    ///     .build()?;
    /// assert_eq!(query.sql(), "UPSERT person SET active = $qb_0 WHERE name = $qb_1");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[cfg(feature = "query")]
    fn upsert() -> Upsert<NoData> {
        Upsert::new(crate::types::Table::from(Self::TABLE_NAME))
    }

    /// Upserts the record with this ID in this table: `UPSERT $qb_0`, with
    /// `$qb_0` bound to the record ID.
    ///
    /// The same as [`Upsert::new`]`(Self::create_record_id(id))`.
    /// The key is any [`IntoRecordKey`], as for
    /// [`create_record_id`](Table::create_record_id).
    ///
    /// ```
    /// use surrealdb_extra::table::Table;
    /// use surrealdb_extra::types::{RecordId, SurrealValue};
    ///
    /// #[derive(Table)]
    /// #[table(name = "person")]
    /// struct Person;
    ///
    /// let query = Person::upsert_record("tobie").set("age", 30).build()?;
    /// assert_eq!(query.sql(), "UPSERT $qb_0 SET age = $qb_1");
    /// assert_eq!(
    ///     query.variables().get("qb_0"),
    ///     Some(&RecordId::new("person", "tobie").into_value()),
    /// );
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[cfg(feature = "query")]
    fn upsert_record(id: impl IntoRecordKey) -> Upsert<NoData> {
        Upsert::new(Self::create_record_id(id))
    }

    /// Inserts into this table: `INSERT INTO person`, followed by the
    /// value or the fields and rows.
    ///
    /// The same as [`Insert::into`]`(Self::TABLE_NAME)`.
    ///
    /// ```
    /// use surrealdb_extra::table::Table;
    /// use surrealdb_extra::types::object;
    ///
    /// #[derive(Table)]
    /// #[table(name = "person")]
    /// struct Person;
    ///
    /// let query = Person::insert().value(object! { name: "Tobie" }).build()?;
    /// assert_eq!(query.sql(), "INSERT INTO person $qb_0");
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[cfg(feature = "query")]
    fn insert() -> InsertInto {
        Insert::into(Self::TABLE_NAME)
    }

    /// Deletes every record in this table: `DELETE person`.
    ///
    /// The same as [`Delete::new`]`(types::Table::from(Self::TABLE_NAME))`.
    #[cfg(feature = "query")]
    fn delete() -> Delete {
        Delete::new(crate::types::Table::from(Self::TABLE_NAME))
    }

    /// Deletes the record with this ID in this table: `DELETE $qb_0`, with
    /// `$qb_0` bound to the record ID.
    ///
    /// The same as [`Delete::new`]`(Self::create_record_id(id))`.
    /// The key is any [`IntoRecordKey`], as for
    /// [`create_record_id`](Table::create_record_id).
    ///
    /// ```
    /// use surrealdb_extra::table::Table;
    /// use surrealdb_extra::types::{RecordId, SurrealValue};
    ///
    /// #[derive(Table)]
    /// #[table(name = "person")]
    /// struct Person;
    ///
    /// let query = Person::delete_record("tobie").build()?;
    /// assert_eq!(query.sql(), "DELETE $qb_0");
    /// assert_eq!(
    ///     query.variables().get("qb_0"),
    ///     Some(&RecordId::new("person", "tobie").into_value()),
    /// );
    /// # Ok::<(), surrealdb_extra::query::QueryError>(())
    /// ```
    #[cfg(feature = "query")]
    fn delete_record(id: impl IntoRecordKey) -> Delete {
        Delete::new(Self::create_record_id(id))
    }
}

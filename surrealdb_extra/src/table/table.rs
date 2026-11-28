use super::IntoRecordKey;
#[cfg(feature = "query")]
use crate::query::{Create, Delete, IntoExpr, NoData, Select, Selection, Update};
use crate::types::RecordId;

/// A database table. Derive it with `#[derive(Table)]`.
///
#[cfg_attr(
    feature = "query",
    doc = "With the `query` feature, every table also gets query shortcuts:
[`select`](Table::select), [`select_all`](Table::select_all),
[`select_value`](Table::select_value),
[`create`](Table::create), [`create_record`](Table::create_record),
[`update`](Table::update), [`update_record`](Table::update_record),
[`delete`](Table::delete) and [`delete_record`](Table::delete_record).
They start a builder of [`crate::query`] aimed at the table or at one of
its records."
)]
#[cfg_attr(
    not(feature = "query"),
    doc = "With the `query` feature, every table also gets query shortcuts:
`select`, `select_all`, `select_value`, `create`, `create_record`, `update`,
`update_record`, `delete` and `delete_record`. They start a query builder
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
    /// field is named with [`Field`](crate::query::Field) or
    /// [`Expr::field`](crate::query::Expr::field).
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

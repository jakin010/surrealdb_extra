use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{Expr, Field, Select, SelectFields};
use surrealdb_extra::table::Table;

use crate::embedded_db::{fetch, fresh, run, select_value};

#[derive(Table)]
#[table(name = "person")]
struct Person;

#[derive(Table)]
#[table(name = "user-archive")]
struct UserArchive;

#[derive(Table)]
#[table(name = "select")]
struct Keyword;

#[derive(Table)]
#[table(name = "person")]
struct Shadowed;

impl Shadowed {
    fn select(_fields: &[&str]) -> &'static str {
        "inherent"
    }
}

trait OtherSelect {
    fn select_all() -> &'static str {
        "other"
    }
}

#[derive(Table)]
#[table(name = "person")]
struct Clashing;

impl OtherSelect for Clashing {}

fn tobie() -> Value {
    RecordId::new("person", "tobie").into_value()
}

#[test]
fn select_renders_the_fields_from_the_table() {
    let query = Person::select(["name", "age"]).build().unwrap();
    assert_eq!(query.sql(), "SELECT name, age FROM person");
    assert!(query.variables().is_empty());
}

#[test]
fn select_all_renders_every_field_from_the_table() {
    let query = <Person as Table>::select_all().build().unwrap();
    assert_eq!(query.sql(), "SELECT * FROM person");
    assert!(query.variables().is_empty());
}

#[test]
fn select_value_renders_the_values_of_one_expression_from_the_table() {
    let query = Person::select_value(Field::new("name")).build().unwrap();
    assert_eq!(query.sql(), "SELECT VALUE name FROM person");
    assert!(query.variables().is_empty());
}

#[test]
fn select_value_binds_a_string_as_a_value_like_every_expression() {
    let query = Person::select_value("name").build().unwrap();
    assert_eq!(query.sql(), "SELECT VALUE $qb_0 FROM person");
    assert_eq!(query.variables().get("qb_0"), Some(&"name".into_value()));
}

#[test]
fn create_renders_the_bare_table() {
    let query = Person::create().build().unwrap();
    assert_eq!(query.sql(), "CREATE person");
    assert!(query.variables().is_empty());
}

#[test]
fn create_record_binds_the_record_id() {
    let query = Person::create_record("tobie").build().unwrap();
    assert_eq!(query.sql(), "CREATE $qb_0");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("qb_0"), Some(&tobie()));
}

#[test]
fn update_renders_the_bare_table() {
    let query = Person::update().build().unwrap();
    assert_eq!(query.sql(), "UPDATE person");
    assert!(query.variables().is_empty());
}

#[test]
fn update_record_binds_the_record_id() {
    let query = Person::update_record("tobie").build().unwrap();
    assert_eq!(query.sql(), "UPDATE $qb_0");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("qb_0"), Some(&tobie()));
}

#[test]
fn delete_renders_the_bare_table() {
    let query = Person::delete().build().unwrap();
    assert_eq!(query.sql(), "DELETE person");
    assert!(query.variables().is_empty());
}

#[test]
fn delete_record_binds_the_record_id() {
    let query = Person::delete_record("tobie").build().unwrap();
    assert_eq!(query.sql(), "DELETE $qb_0");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("qb_0"), Some(&tobie()));
}

#[test]
fn a_record_shortcut_takes_any_record_id_key() {
    let query = Person::delete_record(7).build().unwrap();
    assert_eq!(
        query.variables().get("qb_0"),
        Some(&RecordId::new("person", 7).into_value())
    );
}

#[test]
fn a_record_shortcut_takes_a_uuid_crate_uuid() {
    let uuid = uuid::Uuid::new_v4();
    let expected = RecordId::new("person", surrealdb::types::Uuid::from(uuid));
    assert_eq!(Person::create_record_id(uuid), expected);
    for query in [
        Person::create_record(uuid).build().unwrap(),
        Person::update_record(uuid).build().unwrap(),
        Person::delete_record(uuid).build().unwrap(),
    ] {
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&expected.clone().into_value())
        );
    }
}

#[test]
fn the_database_creates_a_record_with_a_uuid_key() {
    run(async {
        let db = fresh().await?;
        let uuid = uuid::Uuid::new_v4();

        let created: Vec<Value> = fetch(&db, Person::create_record(uuid).build()?).await?;
        assert_eq!(created.len(), 1);
        let ids: Vec<RecordId> =
            fetch(&db, Person::select_value(Field::new("id")).build()?).await?;
        assert_eq!(
            ids,
            [RecordId::new("person", surrealdb::types::Uuid::from(uuid))]
        );
        let key_is_uuid: bool = select_value(
            &db,
            "RETURN (SELECT VALUE record::id(id) FROM ONLY person LIMIT 1).is_uuid()",
        )
        .await?;
        assert!(key_is_uuid);
        Ok(())
    });
}

#[test]
fn the_shortcuts_equal_the_builders_they_stand_for() {
    let fields: SelectFields = Select::fields(["name"]);
    assert_eq!(
        Person::select(["name"]).build().unwrap().sql(),
        fields.from("person").build().unwrap().sql()
    );
    assert_eq!(
        Person::select_value(Expr::field("name")).build().unwrap(),
        Select::value(Expr::field("name"))
            .from("person")
            .build()
            .unwrap()
    );
}

#[test]
fn a_shortcut_keeps_building_like_the_builder() {
    let query = Person::update()
        .set("age", 30)
        .condition(Expr::field("name").eq("Tobie"))
        .build()
        .unwrap();
    assert_eq!(
        query.sql(),
        "UPDATE person SET age = $qb_0 WHERE name = $qb_1"
    );
    assert_eq!(query.variables().len(), 2);
}

#[test]
fn a_table_name_that_is_not_an_identifier_is_escaped() {
    assert_eq!(
        UserArchive::select_all().build().unwrap().sql(),
        "SELECT * FROM `user-archive`"
    );
    assert_eq!(
        UserArchive::delete().build().unwrap().sql(),
        "DELETE `user-archive`"
    );
}

#[test]
fn a_table_name_that_is_a_keyword_is_escaped() {
    assert_eq!(Keyword::create().build().unwrap().sql(), "CREATE `select`");
}

#[test]
fn an_inherent_method_wins_and_the_shortcut_stays_reachable() {
    assert_eq!(Shadowed::select(&["name"]), "inherent");
    let query = <Shadowed as Table>::select(["name"]).build().unwrap();
    assert_eq!(query.sql(), "SELECT name FROM person");
}

#[test]
fn another_trait_of_the_same_name_is_resolved_by_naming_the_trait() {
    assert_eq!(<Clashing as OtherSelect>::select_all(), "other");
    let query = <Clashing as Table>::select_all().build().unwrap();
    assert_eq!(query.sql(), "SELECT * FROM person");
}

#[test]
fn the_database_runs_every_shortcut() {
    run(async {
        let db = fresh().await?;

        let _: Value = fetch(&db, Person::create_record("tobie").set("age", 30).build()?).await?;
        let _: Value = fetch(&db, Person::create().set("age", 10).build()?).await?;
        let count: usize = select_value(&db, "RETURN count(SELECT * FROM person)").await?;
        assert_eq!(count, 2);

        let _: Value = fetch(
            &db,
            Person::update_record("tobie")
                .set("name", "Tobie")
                .build()?,
        )
        .await?;
        let _: Value = fetch(&db, Person::update().set_add("age", 1).build()?).await?;
        let rows: Vec<Value> = fetch(
            &db,
            Person::select(["name"])
                .condition(Expr::field("age").eq(31))
                .build()?,
        )
        .await?;
        assert_eq!(rows.len(), 1);
        let mut ages: Vec<i64> =
            fetch(&db, Person::select_value(Field::new("age")).build()?).await?;
        ages.sort_unstable();
        assert_eq!(ages, [11, 31]);

        let _: Value = fetch(&db, Person::delete_record("tobie").build()?).await?;
        let rows: Vec<Value> = fetch(&db, Person::select_all().build()?).await?;
        assert_eq!(rows.len(), 1);

        let _: Value = fetch(&db, Person::delete().build()?).await?;
        let rows: Vec<Value> = fetch(&db, Person::select_all().build()?).await?;
        assert!(rows.is_empty());
        Ok(())
    });
}

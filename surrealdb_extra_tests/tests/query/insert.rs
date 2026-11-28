use surrealdb_extra::query::{Insert, InsertInto, TableRef};

#[test]
fn insert_into_needs_no_type_annotation() {
    let into: InsertInto = Insert::into("person");
    let _ = Insert::relation_into(TableRef::param("table"));
    let _ = Insert::without_into();
    let _ = Insert::relation_without_into();
    assert!(format!("{into:?}").starts_with("InsertInto"));
}

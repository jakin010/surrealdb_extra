use surrealdb::types::RecordId;
use surrealdb_extra::query::Upsert;

#[test]
fn an_upsert_builds() -> Result<(), Box<dyn std::error::Error>> {
    let query = Upsert::new(RecordId::new("person", "tobie")).build()?;
    assert!(query.sql().starts_with("UPSERT "), "{}", query.sql());
    Ok(())
}

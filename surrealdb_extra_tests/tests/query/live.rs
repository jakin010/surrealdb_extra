use surrealdb_extra::query::{Kill, Live};

#[test]
fn a_live_and_a_kill_build() -> Result<(), Box<dyn std::error::Error>> {
    let query = Live::all().from("person").build()?;
    assert!(query.sql().starts_with("LIVE SELECT "), "{}", query.sql());
    let query = Kill::param("id").build()?;
    assert!(query.sql().starts_with("KILL "), "{}", query.sql());
    Ok(())
}

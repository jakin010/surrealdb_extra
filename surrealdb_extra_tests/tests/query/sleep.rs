use std::time::Duration;

use surrealdb_extra::query::Sleep;

#[test]
fn a_sleep_builds() -> Result<(), Box<dyn std::error::Error>> {
    let query = Sleep::new(Duration::from_millis(500)).build()?;
    assert!(query.sql().starts_with("SLEEP "), "{}", query.sql());
    Ok(())
}

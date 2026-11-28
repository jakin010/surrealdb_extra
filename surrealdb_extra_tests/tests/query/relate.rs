use surrealdb::types::RecordId;
use surrealdb_extra::query::{Expr, Relate};

#[test]
fn a_relate_builds() -> Result<(), Box<dyn std::error::Error>> {
    let query = Relate::new(
        RecordId::new("person", "tobie"),
        "likes",
        Expr::param("post"),
    )
    .build()?;
    assert!(query.sql().starts_with("RELATE "), "{}", query.sql());
    Ok(())
}

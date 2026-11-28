use surrealdb_extra::query::{Expr, Return};

#[test]
fn a_return_builds() -> Result<(), Box<dyn std::error::Error>> {
    let query = Return::new(Expr::param("total")).build()?;
    assert!(query.sql().starts_with("RETURN "), "{}", query.sql());
    Ok(())
}

use surrealdb_extra::query::{Break, Continue, Expr, For};

#[test]
fn a_for_builds() -> Result<(), Box<dyn std::error::Error>> {
    let query = For::new("n", Expr::param("list"), Break).build()?;
    assert!(query.sql().starts_with("FOR "), "{}", query.sql());
    assert_eq!(Break.build()?.sql(), "BREAK");
    assert_eq!(Continue.build()?.sql(), "CONTINUE");
    Ok(())
}

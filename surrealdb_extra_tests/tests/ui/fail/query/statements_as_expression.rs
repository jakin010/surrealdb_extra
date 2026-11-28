use surrealdb_extra::query::{Expr, Let, Statements};

fn main() {
    let _ = Expr::field("a").eq(Statements::new().statement(Let::new("x", 1)));
}

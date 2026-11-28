use surrealdb_extra::query::{Expr, Relate};
use surrealdb_extra::types::Value;

fn main() {
    let _ = Relate::new(Expr::param("a"), "likes", Expr::param("b"))
        .set("weight", 1)
        .content(Value::None);
    let _ = Relate::new(Expr::param("a"), "likes", Expr::param("b"))
        .content(Value::None)
        .set("weight", 1);
}

use surrealdb_extra::query::{Expr, Relate};
use surrealdb_extra::types::Value;

fn main() {
    let _ = Relate::new(Expr::param("a"), "likes", Expr::param("b")).unset(["age"]);
    let _ = Relate::new(Expr::param("a"), "likes", Expr::param("b")).merge(Value::None);
    let _ = Relate::new(Expr::param("a"), "likes", Expr::param("b")).condition(Expr::field("age"));
}

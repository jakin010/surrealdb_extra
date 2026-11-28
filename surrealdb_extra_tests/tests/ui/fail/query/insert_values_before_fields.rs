use surrealdb_extra::query::{Expr, Insert};

fn main() {
    let _ = Insert::into("t").values([Expr::value(1)]);
}

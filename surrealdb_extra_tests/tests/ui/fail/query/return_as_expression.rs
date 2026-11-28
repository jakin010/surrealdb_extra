use surrealdb_extra::query::{Expr, Return};

fn main() {
    let _ = Expr::field("a").eq(Return::new(1));
}

use surrealdb_extra::query::{Block, Break, Expr, For, Let};

fn main() {
    let _ = Let::new("x", For::new("n", Expr::param("list"), Block::new()));
    let _ = Expr::param("x").eq(Break);
}

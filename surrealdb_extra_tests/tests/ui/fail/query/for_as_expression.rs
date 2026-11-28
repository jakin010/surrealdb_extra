use surrealdb_extra::query::{Block, Break, Continue, Expr, For, Let};

fn main() {
    let _ = Let::new("x", For::new("n", Expr::param("list"), Block::new()));
    let _ = Expr::param("x").eq(Break);
    let _ = Expr::param("x").eq(Continue);
}

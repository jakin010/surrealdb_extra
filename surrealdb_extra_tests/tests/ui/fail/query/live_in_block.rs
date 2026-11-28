use surrealdb_extra::query::{Block, Expr, If, Live, Select};

fn main() {
    let _ = Block::new().statement(Live::all().from("person"));
    let _ = If::when(true).then(Live::all().from("person"));
    let _ = Expr::field("a").eq(Live::all().from("person"));
    let _ = Select::all().from(Live::all().from("person"));
}

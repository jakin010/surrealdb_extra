use surrealdb_extra::query::{Expr, Kill, Select};

fn main() {
    let _ = Expr::field("a").eq(Kill::param("id"));
    let _ = Select::all().from(Kill::param("id"));
}

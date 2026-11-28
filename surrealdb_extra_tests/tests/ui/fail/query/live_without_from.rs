use surrealdb_extra::query::{Expr, Live};

fn main() {
    let _ = Live::all().build();
    let _ = Live::diff().condition(Expr::field("age").gte(18));
    let _ = Live::value("name").fetch(["friend"]);
}

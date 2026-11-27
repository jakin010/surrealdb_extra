#![deny(unused_must_use)]

use surrealdb_extra::query::{Delete, Expr, If, Let, Select, Throw, Update};
use surrealdb_extra::types::Value;

fn main() {
    Update::new("person");
    Update::new("person").set("name", "Tobie");
    Update::new("person").unset(["age"]);
    Update::new("person").merge(Value::None);
    Delete::new("person");
    Let::new("a", 1);
    Throw::new("failed");
    Select::all();
    Select::all().from("person");
    If::when(Expr::inline(true));
    If::when(Expr::inline(true)).then(Expr::inline(1));
    If::when(Expr::inline(true))
        .then(Expr::inline(1))
        .otherwise(Expr::inline(2));
}

use surrealdb_extra::query::Create;
use surrealdb_extra::types::Value;

fn main() {
    let _ = Create::new("person")
        .set("name", "Tobie")
        .content(Value::None);
    let _ = Create::new("person")
        .content(Value::None)
        .set("name", "Tobie");
    let _ = Create::new("person")
        .content(Value::None)
        .content(Value::None);
}

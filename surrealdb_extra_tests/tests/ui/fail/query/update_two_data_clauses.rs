use surrealdb_extra::query::Update;
use surrealdb_extra::types::Value;

fn main() {
    let _ = Update::new("person")
        .merge(Value::None)
        .content(Value::None);
    let _ = Update::new("person")
        .content(Value::None)
        .set("name", "Tobie");
    let _ = Update::new("person")
        .set("name", "Tobie")
        .merge(Value::None);
    let _ = Update::new("person").unset(["age"]).patch(Value::None);
    let _ = Update::new("person").replace(Value::None).unset(["age"]);
}

use surrealdb_extra::query::Upsert;
use surrealdb_extra::types::Value;

fn main() {
    let _ = Upsert::new("person")
        .merge(Value::None)
        .content(Value::None);
    let _ = Upsert::new("person")
        .content(Value::None)
        .set("name", "Tobie");
    let _ = Upsert::new("person")
        .set("name", "Tobie")
        .merge(Value::None);
    let _ = Upsert::new("person").unset(["age"]).patch(Value::None);
    let _ = Upsert::new("person").replace(Value::None).unset(["age"]);
}

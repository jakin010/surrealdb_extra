use surrealdb_extra::query::Create;
use surrealdb_extra::types::Value;

fn main() {
    let _ = Create::new("person").unset(["age"]);
    let _ = Create::new("person").merge(Value::None);
    let _ = Create::new("person").patch(Value::None);
    let _ = Create::new("person").replace(Value::None);
}

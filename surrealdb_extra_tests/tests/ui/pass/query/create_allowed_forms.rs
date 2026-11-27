use surrealdb_extra::query::Create;
use surrealdb_extra::types::Value;

fn main() {
    let _ = Create::new("person").build();
    let _ = Create::new("person")
        .set("name", "Tobie")
        .set_add("tags", "new")
        .set("age", 30)
        .build();
    let _ = Create::new("person").only().content(Value::None).build();
    let _ = Create::new("person").only().set("name", "Tobie").build();
}

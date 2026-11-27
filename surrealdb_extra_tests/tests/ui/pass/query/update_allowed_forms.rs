use surrealdb_extra::query::Update;
use surrealdb_extra::types::Value;

fn touch() -> Update {
    Update::new("person")
}

fn main() {
    let _ = touch().build();
    let _ = Update::new("person").build();
    let _ = Update::new("person")
        .set("name", "Tobie")
        .set_subtract("tags", "old")
        .set_add_unique("tags", "new")
        .build();
    let _ = Update::new("person")
        .unset(["age"])
        .unset(["email"])
        .build();
    let _ = Update::new("person").only().content(Value::None).build();
    let _ = Update::new("person").only().merge(Value::None).build();
    let _ = Update::new("person").only().patch(Value::None).build();
    let _ = Update::new("person").only().replace(Value::None).build();
    let _ = Update::new("person")
        .only()
        .set("name", "Tobie")
        .condition(true)
        .build();
}

use surrealdb_extra::query::Update;

fn main() {
    let _ = Update::new("person").set("name", "Tobie").unset(["age"]);
    let _ = Update::new("person").unset(["age"]).set("name", "Tobie");
    let _ = Update::new("person").unset(["age"]).set_add("tags", "new");
}

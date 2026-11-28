use surrealdb_extra::query::Upsert;

fn main() {
    let _ = Upsert::new("person").set("name", "Tobie").unset(["age"]);
    let _ = Upsert::new("person").unset(["age"]).set("name", "Tobie");
    let _ = Upsert::new("person").unset(["age"]).set_add("tags", "new");
}

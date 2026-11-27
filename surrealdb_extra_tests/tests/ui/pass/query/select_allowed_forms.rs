use surrealdb_extra::query::Select;

fn main() {
    let _ = Select::all().from("person").build();
    let _ = Select::fields(["name", "age"])
        .from_only("person")
        .condition(true)
        .limit(10)
        .build();
    let _ = Select::value("name").from(["person", "user"]).build();
}

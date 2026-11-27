use surrealdb_extra::query::Select;

fn main() {
    let _ = Select::value("name").fields(["age"]);
    let _ = Select::fields(["age"]).value("name");
    let _ = Select::value("name").from("person").fields(["age"]);
}

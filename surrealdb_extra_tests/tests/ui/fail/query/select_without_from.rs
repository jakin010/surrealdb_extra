use surrealdb_extra::query::Select;

fn main() {
    let _ = Select::all().build();
    let _ = Select::fields(["name"]).condition(true);
    let _ = Select::value("name").limit(10);
}

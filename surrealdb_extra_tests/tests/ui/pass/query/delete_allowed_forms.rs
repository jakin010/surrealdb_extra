use surrealdb_extra::query::Delete;

fn main() {
    let _ = Delete::new("person").only().condition(true).build();
}

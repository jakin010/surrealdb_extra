use surrealdb_extra::query::Insert;

fn main() {
    let _ = Insert::into("t").build();
}

use surrealdb_extra::query::raw;

fn main() {
    let _ = raw!("age > {a}", 1);
}

use surrealdb_extra::query::raw;

fn main() {
    let _ = raw!("age > {a}", a = 1, a = 2);
}

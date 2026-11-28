use surrealdb_extra::query::raw;

fn main() {
    let x = "person";
    let _ = raw!("INFO FOR TABLE {x:idnt}");
}

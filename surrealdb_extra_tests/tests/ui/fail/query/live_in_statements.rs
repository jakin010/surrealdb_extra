use surrealdb_extra::query::{Live, Statements};

fn main() {
    let _ = Statements::new().statement(Live::all().from("person"));
}

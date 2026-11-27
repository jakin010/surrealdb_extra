use surrealdb_extra::query::{Select, Transaction};

fn main() {
    let _ = Transaction::begin()
        .statement(Select::all().from("person"))
        .build();
}

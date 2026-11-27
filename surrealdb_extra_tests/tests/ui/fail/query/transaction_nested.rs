use surrealdb_extra::query::{Batch, Block, Select, Transaction};

fn main() {
    let inner = Transaction::begin()
        .statement(Select::all().from("person"))
        .commit();
    let _ = Transaction::begin().statement(inner.clone()).commit();
    let batch = Batch::new().statement(Select::all().from("person"));
    let _ = Batch::new().statement(batch);
    let _ = Block::new().statement(inner);
}

use surrealdb_extra::query::{Batch, If};

fn main() {
    let _ = If::when(true).build();
    let _ = Batch::new().statement(If::when(true));
}

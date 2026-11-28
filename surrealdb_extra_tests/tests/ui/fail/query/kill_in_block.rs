use surrealdb_extra::query::{Block, If, Kill};

fn main() {
    let _ = Block::new().statement(Kill::param("id"));
    let _ = If::when(true).then(Kill::param("id"));
}

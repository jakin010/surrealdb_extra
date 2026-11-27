use surrealdb_extra::query::{Block, If};

fn main() {
    let _ = If::when(true)
        .then(Block::new())
        .otherwise(Block::new())
        .else_if(false, Block::new());
    let _ = If::when(true)
        .then(Block::new())
        .otherwise(Block::new())
        .otherwise(Block::new());
}

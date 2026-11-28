use std::time::Duration;

use surrealdb_extra::query::{Let, Sleep};

fn main() {
    let _ = Let::new("x", Sleep::new(Duration::from_secs(1)));
}

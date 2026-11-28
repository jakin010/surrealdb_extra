use std::fmt;

use crate::query::TableRef;

/// An `INSERT` that has its table but no data yet.
///
/// [`Insert::into`](super::Insert::into) and the other `Insert`
/// constructors return it. It has no `build`, so an `INSERT` without data
/// doesn't compile.
#[derive(Clone)]
pub struct InsertInto {
    pub(super) relation: bool,
    pub(super) table: Option<TableRef>,
}

impl fmt::Debug for InsertInto {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InsertInto")
            .field("relation", &self.relation)
            .field("table", &self.table)
            .finish()
    }
}

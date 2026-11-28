use std::fmt;

use crate::query::{Field, TableRef};

/// An `INSERT` that has its field list but no `VALUES` row yet.
///
/// `Debug` prints each bound value as `<redacted>`.
#[derive(Clone)]
pub struct InsertFields {
    relation: bool,
    table: Option<TableRef>,
    fields: Vec<Field>,
}

impl fmt::Debug for InsertFields {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InsertFields")
            .field("relation", &self.relation)
            .field("table", &self.table)
            .field("fields", &self.fields)
            .finish()
    }
}

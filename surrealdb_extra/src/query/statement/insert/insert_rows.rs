use super::insert_data::{InsertData, sealed::Sealed};

/// The data form of an `Insert` whose data is a field list and `VALUES`
/// rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InsertRows;

impl Sealed for InsertRows {}

impl InsertData for InsertRows {}

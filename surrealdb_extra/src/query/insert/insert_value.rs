use super::insert_data::{InsertData, sealed::Sealed};

/// The data form of an `Insert` whose data is one value after the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InsertValue;

impl Sealed for InsertValue {}

impl InsertData for InsertValue {}

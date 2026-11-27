use super::data_state::{DataState, sealed::Sealed};

/// The data state after a `set` call: the statement has a `SET` clause.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Assign;

impl Sealed for Assign {}

impl DataState for Assign {}

use super::data_state::{DataState, sealed::Sealed};

/// The data state after `unset` on an `Update` builder: the statement has
/// an `UNSET` clause.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unset;

impl Sealed for Unset {}

impl DataState for Unset {}

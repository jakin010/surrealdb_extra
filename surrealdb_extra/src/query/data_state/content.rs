use super::data_state::{DataState, sealed::Sealed};

/// The data state after `content` on a `Create` builder: the statement has
/// a `CONTENT` clause.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Content;

impl Sealed for Content {}

impl DataState for Content {}

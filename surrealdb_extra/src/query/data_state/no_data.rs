use super::data_state::{DataState, sealed::Sealed};

/// The data state of a `Create` or `Update` builder with no data clause yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoData;

impl Sealed for NoData {}

impl DataState for NoData {}

use super::data_state::{DataState, sealed::Sealed};

/// The data state after `content`, `merge`, `patch` or `replace` on an
/// `Update` builder: the statement replaces or changes the whole record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Document;

impl Sealed for Document {}

impl DataState for Document {}

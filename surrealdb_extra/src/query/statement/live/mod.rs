#[expect(clippy::module_inception, reason = "one file per type, named after it")]
mod live;
mod live_fields;

pub use live::Live;
pub use live_fields::LiveFields;

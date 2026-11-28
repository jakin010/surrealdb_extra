#[expect(clippy::module_inception, reason = "one file per type, named after it")]
mod insert;
mod insert_data;
mod insert_fields;
mod insert_into;
mod insert_rows;
mod insert_value;

pub use insert::Insert;
pub use insert_data::InsertData;
pub use insert_fields::InsertFields;
pub use insert_into::InsertInto;
pub use insert_rows::InsertRows;
pub use insert_value::InsertValue;

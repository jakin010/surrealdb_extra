use crate::types::{Array, Object, RecordIdKey, RecordIdKeyRange, Uuid};

/// A value that can be the key of a record ID, the `abc` of `person:abc`.
///
/// The [`Table`](super::Table) methods that take a key take this trait. It
/// is implemented for every type [`RecordIdKey`] converts from
/// ([`RecordIdKey`], `i64`, `String`, `&str`, [`Uuid`], [`Object`],
/// [`Array`], [`RecordIdKeyRange`] and `Box<RecordIdKeyRange>`), and for
/// `uuid::Uuid`.
///
/// ```
/// use surrealdb_extra::table::IntoRecordKey;
/// use surrealdb_extra::types::RecordIdKey;
///
/// assert_eq!("tobie".into_record_key(), RecordIdKey::from("tobie"));
/// assert_eq!(42_i64.into_record_key(), RecordIdKey::from(42_i64));
/// ```
pub trait IntoRecordKey {
    /// Converts the value into a record ID key.
    fn into_record_key(self) -> RecordIdKey;
}

impl IntoRecordKey for RecordIdKey {
    fn into_record_key(self) -> RecordIdKey {
        self
    }
}

impl IntoRecordKey for i64 {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(self)
    }
}

impl IntoRecordKey for String {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(self)
    }
}

impl IntoRecordKey for &str {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(self)
    }
}

impl IntoRecordKey for Uuid {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(self)
    }
}

impl IntoRecordKey for uuid::Uuid {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(Uuid::from(self))
    }
}

impl IntoRecordKey for Object {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(self)
    }
}

impl IntoRecordKey for Array {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(self)
    }
}

impl IntoRecordKey for RecordIdKeyRange {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(self)
    }
}

impl IntoRecordKey for Box<RecordIdKeyRange> {
    fn into_record_key(self) -> RecordIdKey {
        RecordIdKey::from(self)
    }
}

#[cfg(test)]
mod tests {
    use super::IntoRecordKey;
    use crate::types::{Array, Object, RecordIdKey, RecordIdKeyRange, Uuid};

    fn range() -> RecordIdKeyRange {
        RecordIdKeyRange::from(1_i64..10_i64)
    }

    #[test]
    fn a_record_id_key_stays_the_same() {
        let key = RecordIdKey::from("tobie");
        assert_eq!(key.clone().into_record_key(), key);
    }

    #[test]
    fn an_integer_gives_the_same_key_as_record_id_key_from() {
        assert_eq!(42_i64.into_record_key(), RecordIdKey::from(42_i64));
    }

    #[test]
    fn a_string_gives_the_same_key_as_record_id_key_from() {
        assert_eq!(
            String::from("tobie").into_record_key(),
            RecordIdKey::from(String::from("tobie"))
        );
    }

    #[test]
    fn a_str_gives_the_same_key_as_record_id_key_from() {
        assert_eq!("tobie".into_record_key(), RecordIdKey::from("tobie"));
    }

    #[test]
    fn a_surrealdb_uuid_gives_the_same_key_as_record_id_key_from() {
        let uuid = Uuid::new_v4();
        assert_eq!(uuid.into_record_key(), RecordIdKey::from(uuid));
    }

    #[test]
    fn a_uuid_crate_uuid_gives_the_same_key_as_the_surrealdb_uuid() {
        let uuid = uuid::Uuid::new_v4();
        assert_eq!(uuid.into_record_key(), RecordIdKey::from(Uuid::from(uuid)));
    }

    #[test]
    fn an_object_gives_the_same_key_as_record_id_key_from() {
        let mut object = Object::new();
        object.insert("a", 1_i64);
        assert_eq!(object.clone().into_record_key(), RecordIdKey::from(object));
    }

    #[test]
    fn an_array_gives_the_same_key_as_record_id_key_from() {
        let array = Array::from(vec![1_i64, 2_i64]);
        assert_eq!(array.clone().into_record_key(), RecordIdKey::from(array));
    }

    #[test]
    fn a_range_gives_the_same_key_as_record_id_key_from() {
        assert_eq!(range().into_record_key(), RecordIdKey::from(range()));
    }

    #[test]
    fn a_boxed_range_gives_the_same_key_as_record_id_key_from() {
        assert_eq!(
            Box::new(range()).into_record_key(),
            RecordIdKey::from(Box::new(range()))
        );
    }
}

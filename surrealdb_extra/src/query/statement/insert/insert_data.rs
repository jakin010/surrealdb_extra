/// The data form an [`Insert<D>`](super::Insert) has: one value
/// ([`InsertValue`](super::InsertValue)) or a field list with rows
/// ([`InsertRows`](super::InsertRows)).
///
/// The trait is sealed: only this crate adds forms.
///
/// ```compile_fail
/// use surrealdb_extra::query::InsertData;
///
/// struct Mine;
///
/// impl InsertData for Mine {}
/// ```
pub trait InsertData: sealed::Sealed {}

pub(super) mod sealed {
    pub trait Sealed {}
}

#[cfg(test)]
mod tests {
    use super::super::{InsertRows, InsertValue};
    use super::InsertData;

    fn assert_data<D: InsertData + Send + Sync + Copy + Default + 'static>() {}

    #[test]
    fn every_marker_is_a_send_and_sync_insert_data() {
        assert_data::<InsertValue>();
        assert_data::<InsertRows>();
    }

    #[test]
    fn markers_are_zero_sized() {
        assert_eq!(size_of::<InsertValue>(), 0);
        assert_eq!(size_of::<InsertRows>(), 0);
    }
}

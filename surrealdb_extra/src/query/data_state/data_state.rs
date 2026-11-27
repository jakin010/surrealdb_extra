/// The data clause a `Create<D>` or `Update<D>` builder has so far.
///
/// Each data clause method moves the builder to another state, so the
/// compiler rejects a second, conflicting data clause. The states are
/// [`NoData`](super::NoData), [`Assign`](super::Assign),
/// [`Unset`](super::Unset), [`Content`](super::Content) and
/// [`Document`](super::Document).
///
/// The trait is sealed: only this crate adds states.
///
/// ```compile_fail
/// use surrealdb_extra::query::DataState;
///
/// struct Mine;
///
/// impl DataState for Mine {}
/// ```
pub trait DataState: sealed::Sealed {}

pub(super) mod sealed {
    pub trait Sealed {}
}

#[cfg(test)]
mod tests {
    use super::super::{Assign, Content, Document, NoData, Unset};
    use super::DataState;

    fn assert_state<D: DataState + Send + Sync + Copy + Default + 'static>() {}

    #[test]
    fn every_marker_is_a_send_and_sync_data_state() {
        assert_state::<NoData>();
        assert_state::<Assign>();
        assert_state::<Unset>();
        assert_state::<Content>();
        assert_state::<Document>();
    }

    #[test]
    fn markers_are_zero_sized() {
        assert_eq!(size_of::<NoData>(), 0);
        assert_eq!(size_of::<Assign>(), 0);
        assert_eq!(size_of::<Unset>(), 0);
        assert_eq!(size_of::<Content>(), 0);
        assert_eq!(size_of::<Document>(), 0);
    }
}

use std::fmt;

use super::Select;
use crate::query::IntoTargets;
use crate::query::clause::Projection;

/// A `SELECT` that has its fields but no `FROM` yet.
///
/// [`Select::fields`], [`Select::all`] and [`Select::value`] return it. Its
/// only methods are [`from`](Self::from) and [`from_only`](Self::from_only),
/// which give the [`Select`] that has every other clause and `build`, so a
/// `SELECT` without `FROM` doesn't compile.
///
/// `Debug` prints each bound value as `<redacted>`.
#[derive(Clone)]
pub struct SelectFields {
    projection: Projection,
}

impl SelectFields {
    pub(super) fn new(projection: Projection) -> Self {
        Self { projection }
    }

    /// Reads from one target or a list of them: `FROM a, b`.
    ///
    /// An empty list makes `build` fail with
    /// [`QueryError::EmptyList`](crate::query::QueryError::EmptyList).
    #[must_use]
    pub fn from(self, targets: impl IntoTargets) -> Select {
        Select::new(self.projection, false, targets.into_targets())
    }

    /// Reads from the targets and returns a single row, not a list:
    /// `FROM ONLY a`.
    ///
    /// SurrealDB fails at run time when the query gives more than one row.
    #[must_use]
    pub fn from_only(self, targets: impl IntoTargets) -> Select {
        Select::new(self.projection, true, targets.into_targets())
    }
}

impl fmt::Debug for SelectFields {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SelectFields")
            .field("projection", &self.projection)
            .finish()
    }
}

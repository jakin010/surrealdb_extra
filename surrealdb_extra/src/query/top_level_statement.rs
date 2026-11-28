use std::fmt;

use super::sql_writer::SqlWriter;
use super::{QueryError, Statement};

/// A statement that `statement(..)` adds to a [`Batch`](crate::query::Batch)
/// or an [`OpenTransaction`](crate::query::OpenTransaction).
///
/// Every [`Statement`] is one, and so are [`Live`](crate::query::Live) and
/// [`Kill`](crate::query::Kill), which are not `Statement`s. A
/// `TopLevelStatement` that is not a `Statement` is accepted only at the top
/// level of a query: a batch or a transaction takes it, a
/// [`Block`](crate::query::Block), an `IF` branch or a subquery doesn't.
///
/// `Transaction` and `Batch` don't implement it, so neither nests inside the
/// other.
///
/// The trait is sealed: only this crate implements it.
///
/// ```compile_fail
/// use surrealdb_extra::query::TopLevelStatement;
///
/// struct Mine;
///
/// impl TopLevelStatement for Mine {}
/// ```
pub trait TopLevelStatement: sealed::Sealed {}

impl<T: Statement> TopLevelStatement for T {}

impl<T: Statement> sealed::Sealed for T {
    #[expect(
        private_interfaces,
        reason = "only this crate implements or calls it; outside the crate the trait can't be named"
    )]
    fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        super::statement::sealed::Sealed::render(self, writer)
    }
}

/// A statement that a batch or a transaction holds. Shared, not copied, on
/// `clone`: a statement is never changed after it is added.
pub(crate) trait BatchStatement: TopLevelStatement + fmt::Debug + Send + Sync {}

impl<T: TopLevelStatement + fmt::Debug + Send + Sync> BatchStatement for T {}

pub(crate) mod sealed {
    use super::{QueryError, SqlWriter};

    pub trait Sealed {
        /// Writes the statement, without a trailing `;`.
        #[expect(
            private_interfaces,
            reason = "only this crate implements or calls it; outside the crate the trait can't be named"
        )]
        fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError>;
    }
}

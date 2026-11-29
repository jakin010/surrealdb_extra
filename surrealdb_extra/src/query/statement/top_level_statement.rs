use std::fmt;

use super::Statement;
use super::statement::sealed;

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
/// other. To reuse several statements inside both, keep them in a
/// [`Statements`](crate::query::Statements).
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

/// A statement that a batch or a transaction holds. Shared, not copied, on
/// `clone`: a statement is never changed after it is added.
pub(crate) trait BatchStatement: TopLevelStatement + fmt::Debug + Send + Sync {}

impl<T: TopLevelStatement + fmt::Debug + Send + Sync> BatchStatement for T {}

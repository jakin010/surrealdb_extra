use super::QueryError;
use super::sql_writer::SqlWriter;

/// A statement that `statement(..)` adds to a batch or a transaction.
///
/// These types implement it: `Select`, `Create<D>`, `Update<D>`, `Delete`,
/// `Let`, `If`, `IfElse`, `Throw`, `Expr` and `Raw`. `Transaction` and
/// `Batch` don't, so neither nests inside the other.
///
/// The trait is sealed: only this crate implements it.
///
/// ```compile_fail
/// use surrealdb_extra::query::Statement;
///
/// struct Mine;
///
/// impl Statement for Mine {}
/// ```
pub trait Statement: sealed::Sealed {}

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

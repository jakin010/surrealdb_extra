use crate::query::QueryError;
use crate::query::sql_writer::SqlWriter;

/// A statement that can sit anywhere a statement goes: in a
/// [`Block`](crate::query::Block), an `IF` branch, a batch or a
/// transaction. Those that also implement
/// [`IntoExpr`](crate::query::IntoExpr) nest as a subquery too.
///
/// These types implement it: `Select`, `Create<D>`, `Update<D>`,
/// `Upsert<D>`, `Delete`, `Insert<D>`, `Relate<D>`, `Let`, `If`, `IfElse`,
/// `For`, `Break`, `Continue`, `Return`, `Throw`, `Sleep`, `Statements`,
/// `Expr` and `Raw`. `Statements` goes into a block but is not an
/// expression. `Live`, `Kill`, `Transaction` and `Batch` don't: `Live` and
/// `Kill` go only at the top level of a query, and `Transaction` and
/// `Batch` don't nest inside each other.
///
/// Every `Statement` is also a
/// [`TopLevelStatement`](crate::query::TopLevelStatement), which is what a
/// [`Batch`](crate::query::Batch) and a transaction take. A
/// `TopLevelStatement` that is not a `Statement` goes only at the top level
/// of a query, never in a block or a subquery.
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

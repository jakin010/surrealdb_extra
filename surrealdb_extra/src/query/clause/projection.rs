use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, QueryError, Selection};

/// What a `SELECT` or `LIVE SELECT` returns: a field list, or `VALUE` and one
/// expression.
#[derive(Clone, Debug)]
pub(crate) enum Projection {
    Fields(Vec<Selection>),
    Value(Expr),
}

impl Projection {
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        match self {
            Self::Fields(selections) => Selection::render_all(selections, writer, "fields"),
            Self::Value(expr) => {
                writer.push_str("VALUE ");
                expr.render_whole_value(writer, "value")
            }
        }
    }
}

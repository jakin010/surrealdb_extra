use std::fmt;

use super::Live;
use crate::query::sql_writer::SqlWriter;
use crate::query::{Expr, QueryError, Selection, TableRef};

/// A `LIVE SELECT` that has its fields but no `FROM` yet.
///
/// [`Live::all`], [`Live::fields`], [`Live::value`] and [`Live::diff`]
/// return it. Its only method is [`from`](Self::from), which gives the
/// [`Live`] that has `build`, so a `LIVE SELECT` without `FROM` doesn't
/// compile.
///
/// `Debug` prints each bound value as `<redacted>`.
#[derive(Clone)]
pub struct LiveFields {
    projection: LiveProjection,
}

/// What a `LIVE SELECT` sends: a field list, `VALUE` and one expression, or
/// `DIFF`.
#[derive(Clone, Debug)]
pub(super) enum LiveProjection {
    Fields(Vec<Selection>),
    Value(Expr),
    Diff,
}

impl LiveFields {
    pub(super) fn new(projection: LiveProjection) -> Self {
        Self { projection }
    }

    /// Watches one table: a table name, or [`TableRef::param`] for a
    /// parameter that holds the table.
    #[must_use]
    pub fn from(self, table: impl Into<TableRef>) -> Live {
        Live::new(self.projection, table.into())
    }
}

impl LiveProjection {
    pub(super) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        match self {
            Self::Fields(selections) => Selection::render_all(selections, writer, "fields"),
            Self::Value(expr) => {
                writer.push_str("VALUE ");
                expr.render(writer, "value")
            }
            Self::Diff => {
                writer.push_str("DIFF");
                Ok(())
            }
        }
    }
}

impl fmt::Debug for LiveFields {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveFields")
            .field("projection", &self.projection)
            .finish()
    }
}

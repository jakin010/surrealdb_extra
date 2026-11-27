use crate::query::sql_writer::SqlWriter;

/// The `EXPLAIN` clause of `SELECT`, `UPDATE` and `DELETE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Explain {
    Plain,
    Full,
}

impl Explain {
    /// Writes the whole clause, `EXPLAIN [FULL]`.
    pub(crate) fn render(self, writer: &mut SqlWriter) {
        writer.push_str(match self {
            Self::Plain => "EXPLAIN",
            Self::Full => "EXPLAIN FULL",
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sql(explain: Explain) -> String {
        let mut writer = SqlWriter::new();
        explain.render(&mut writer);
        writer.finish().sql().to_string()
    }

    #[test]
    fn plain_renders_explain_and_full_renders_explain_full() {
        assert_eq!(sql(Explain::Plain), "EXPLAIN");
        assert_eq!(sql(Explain::Full), "EXPLAIN FULL");
    }
}

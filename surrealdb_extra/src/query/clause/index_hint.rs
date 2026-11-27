use crate::query::QueryError;
use crate::query::sql_writer::SqlWriter;

/// The index hint of `SELECT`, `UPDATE` and `DELETE`: `WITH NOINDEX` or
/// `WITH INDEX a, b`. A builder holds one; a later call replaces it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IndexHint {
    NoIndex,
    Names(Vec<String>),
}

impl IndexHint {
    pub(crate) fn names<I>(names: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<String>,
    {
        Self::Names(names.into_iter().map(Into::into).collect())
    }

    /// Writes the whole clause, `WITH ..`.
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        const CLAUSE: &str = "with index";
        match self {
            Self::NoIndex => writer.push_str("WITH NOINDEX"),
            Self::Names(names) => {
                if names.is_empty() {
                    return Err(QueryError::EmptyList { clause: CLAUSE });
                }
                writer.push_str("WITH INDEX ");
                for (position, name) in names.iter().enumerate() {
                    if name.is_empty() {
                        return Err(QueryError::EmptyName {
                            kind: "index name",
                            input: String::new(),
                            clause: CLAUSE,
                        });
                    }
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    writer.push_name(name);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::Query;

    fn built(hint: &IndexHint) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        hint.render(&mut writer)?;
        Ok(writer.finish())
    }

    #[test]
    fn no_index_renders_with_noindex() {
        assert_eq!(built(&IndexHint::NoIndex).unwrap().sql(), "WITH NOINDEX");
    }

    #[test]
    fn names_join_with_commas_and_are_escaped() {
        assert_eq!(
            built(&IndexHint::names(["idx_age", "idx-name"]))
                .unwrap()
                .sql(),
            "WITH INDEX idx_age, `idx-name`"
        );
    }

    #[test]
    fn an_empty_list_fails_naming_with_index() {
        let error = built(&IndexHint::names(Vec::<String>::new())).unwrap_err();
        assert_eq!(
            error,
            QueryError::EmptyList {
                clause: "with index"
            }
        );
    }

    #[test]
    fn an_empty_name_fails_naming_with_index() {
        let error = built(&IndexHint::names(["a", ""])).unwrap_err();
        assert_eq!(error.to_string(), "empty index name in `with index`");
    }
}

use crate::query::sql_writer::SqlWriter;
use crate::query::{Field, QueryError};

/// The `GROUP` clause of `SELECT`: `GROUP ALL` or `GROUP BY` a list of
/// fields.
///
/// | Group | SurrealQL |
/// |---|---|
/// | `Group::all()` | `GROUP ALL` |
/// | `Group::by(["country", "city"])` | `GROUP BY country, city` |
///
/// An empty `by` list makes `build` fail with [`QueryError::EmptyList`].
///
/// ```
/// use surrealdb_extra::query::Group;
///
/// let everything = Group::all();
/// let by_place = Group::by(["country", "city"]);
/// # let _ = (everything, by_place);
/// ```
#[derive(Clone, Debug)]
pub struct Group {
    kind: Kind,
}

#[derive(Clone, Debug)]
enum Kind {
    All,
    By(Vec<Field>),
}

impl Group {
    /// Groups every row into one: `GROUP ALL`.
    pub fn all() -> Self {
        Self { kind: Kind::All }
    }

    /// Groups by the fields: `GROUP BY a, b`.
    pub fn by<I>(fields: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Field>,
    {
        Self {
            kind: Kind::By(fields.into_iter().map(Into::into).collect()),
        }
    }

    /// Writes the whole clause, `GROUP ..`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the SELECT builder of T-10 calls it")
    )]
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        const CLAUSE: &str = "group by";
        match &self.kind {
            Kind::All => writer.push_str("GROUP ALL"),
            Kind::By(fields) => {
                if fields.is_empty() {
                    return Err(QueryError::EmptyList { clause: CLAUSE });
                }
                writer.push_str("GROUP BY ");
                for (position, field) in fields.iter().enumerate() {
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    field.render(writer, CLAUSE)?;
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

    fn built(group: &Group) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        group.render(&mut writer)?;
        Ok(writer.finish())
    }

    #[test]
    fn all_renders_group_all() {
        assert_eq!(built(&Group::all()).unwrap().sql(), "GROUP ALL");
    }

    #[test]
    fn by_renders_the_fields_joined_with_commas() {
        assert_eq!(
            built(&Group::by(["a", "b"])).unwrap().sql(),
            "GROUP BY a, b"
        );
        assert_eq!(
            built(&Group::by([Field::new("address.city")]))
                .unwrap()
                .sql(),
            "GROUP BY address.city"
        );
        assert_eq!(
            built(&Group::by(vec![String::from("value")]))
                .unwrap()
                .sql(),
            "GROUP BY `value`"
        );
    }

    #[test]
    fn an_empty_by_list_fails_naming_the_clause() {
        let error = built(&Group::by(Vec::<&str>::new())).unwrap_err();
        assert_eq!(error, QueryError::EmptyList { clause: "group by" });
        assert_eq!(
            error.to_string(),
            "empty list in `group by`, which needs at least one item"
        );
    }

    #[test]
    fn an_empty_field_fails_naming_the_clause() {
        let error = built(&Group::by(["a", ""])).unwrap_err();
        assert_eq!(error.to_string(), "empty field path in `group by`");
    }

    #[test]
    fn group_is_clone_and_debug() {
        let printed = format!("{:?}", Group::by(["a"]).clone());
        assert!(printed.contains("By"), "{printed}");
    }
}

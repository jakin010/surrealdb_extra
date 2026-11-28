use super::QueryError;
use super::sql_writer::{GENERATED_PREFIX, is_identifier};

/// How `build_with` renders a query: the prefix of the generated variables
/// and whether values are bound or written into the text.
///
/// `build()` is `build_with(BuildOptions::new())`: values bound as `$qb_0`,
/// `$qb_1` and so on.
///
/// ```
/// use surrealdb_extra::query::{BuildOptions, Create, Expr};
/// use surrealdb_extra::types::RecordId;
///
/// let fragment = Expr::field("age")
///     .gte(18)
///     .build_with(BuildOptions::new().prefix("adult"))?;
/// assert_eq!(fragment.sql(), "age >= $adult_0");
///
/// let seed = Create::new(RecordId::new("person", "tobie"))
///     .set("name", "Tobie")
///     .build_with(BuildOptions::new().inline_trusted_values())?;
/// assert_eq!(seed.sql(), "CREATE person:tobie SET name = 'Tobie'");
/// assert!(seed.variables().is_empty());
/// # Ok::<(), surrealdb_extra::query::QueryError>(())
/// ```
#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    prefix: Option<String>,
    inline_trusted_values: bool,
}

impl BuildOptions {
    /// The default options: values bound as `$qb_0`, `$qb_1`, ...
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Names the generated variables `$name_0`, `$name_1`, ... in place of
    /// `$qb_0`, `$qb_1`, ..., so fragments built on their own don't bind
    /// over each other's variables. Replaces an earlier prefix.
    ///
    /// The name must match `[A-Za-z_][A-Za-z0-9_]*` and must not start with
    /// `qb_`, or `build_with` fails with [`QueryError::InvalidPrefix`]. With
    /// a prefix set, a `LET` name, parameter name or raw bind name that
    /// starts with `name_` fails with [`QueryError::ReservedPrefix`], as one
    /// starting with `qb_` always does.
    #[must_use]
    pub fn prefix(mut self, name: impl Into<String>) -> Self {
        self.prefix = Some(name.into());
        self
    }

    /// Writes every value that would be bound into the text through its
    /// SurrealQL form, so the query has no generated variables. A [`Raw`]
    /// fragment's own bindings stay variables. A [`Table`] value is written
    /// `type::table('name')`, since SurrealDB reads a bare name as a field.
    ///
    /// **Never use this with user input.** An inlined value is part of the
    /// SQL text, not kept apart from it as a bound value is, and it shows
    /// wherever the query is printed or logged. It suits seed data and
    /// constants the program itself holds.
    ///
    /// [`Raw`]: crate::query::Raw
    /// [`Table`]: crate::types::Table
    #[must_use]
    pub fn inline_trusted_values(mut self) -> Self {
        self.inline_trusted_values = true;
        self
    }

    /// The prefix of the generated variables, with its trailing `_`: `qb_`,
    /// or `name_` for [`prefix`](Self::prefix). Fails on an invalid prefix.
    pub(crate) fn generated_prefix(self) -> Result<String, QueryError> {
        let Some(prefix) = self.prefix else {
            return Ok(GENERATED_PREFIX.to_string());
        };
        if !is_identifier(&prefix) || prefix.starts_with(GENERATED_PREFIX) {
            return Err(QueryError::InvalidPrefix { prefix });
        }
        Ok(format!("{prefix}_"))
    }

    pub(crate) fn inlines_values(&self) -> bool {
        self.inline_trusted_values
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_prefix_is_qb() {
        assert_eq!(BuildOptions::new().generated_prefix().unwrap(), "qb_");
        assert_eq!(BuildOptions::default().generated_prefix().unwrap(), "qb_");
        assert!(!BuildOptions::new().inlines_values());
    }

    #[test]
    fn a_prefix_gets_a_trailing_underscore() {
        for (name, expected) in [
            ("adult", "adult_"),
            ("_a1", "_a1_"),
            ("qb", "qb_"),
            ("QB_x", "QB_x_"),
        ] {
            assert_eq!(
                BuildOptions::new().prefix(name).generated_prefix().unwrap(),
                expected
            );
        }
    }

    #[test]
    fn a_prefix_that_is_not_an_identifier_or_starts_with_qb_is_invalid() {
        for name in ["", "a b", "1a", "qb_x", "qb_", "a-b", "naïve"] {
            assert_eq!(
                BuildOptions::new()
                    .prefix(name)
                    .generated_prefix()
                    .unwrap_err(),
                QueryError::InvalidPrefix {
                    prefix: name.to_string()
                }
            );
        }
    }

    #[test]
    fn a_later_prefix_replaces_an_earlier_one() {
        let options = BuildOptions::new().prefix("a").prefix("b");
        assert_eq!(options.generated_prefix().unwrap(), "b_");
    }

    #[test]
    fn inline_trusted_values_turns_inlining_on() {
        assert!(BuildOptions::new().inline_trusted_values().inlines_values());
    }
}

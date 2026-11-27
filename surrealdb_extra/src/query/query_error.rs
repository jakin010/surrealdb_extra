use std::fmt;

use crate::types::{Error, ValidationError};

/// Why `build` refused a query.
///
/// Each variant names the input that is wrong, or the clause where it was
/// given. No variant holds a bound value, so the error can be logged.
///
/// `?` converts it into a [`surrealdb_types::Error`](crate::types::Error), a
/// validation error with the same message.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum QueryError {
    /// A name or field path is empty, or has an empty part (`""`, `"a..b"`).
    #[non_exhaustive]
    EmptyName {
        /// What the name is, such as `field path` or `table name`.
        kind: &'static str,
        /// The input as given: empty, or with an empty part.
        input: String,
        /// The clause or call where it was given, such as `omit`.
        clause: &'static str,
    },
    /// A list the grammar needs non-empty is empty.
    #[non_exhaustive]
    EmptyList {
        /// The clause or call that got the empty list, such as `fetch`.
        clause: &'static str,
    },
    /// A user variable starts with `qb_`, the prefix of generated variables.
    #[non_exhaustive]
    ReservedPrefix {
        /// The variable name.
        name: String,
    },
    /// A bind name isn't an identifier: `[A-Za-z_][A-Za-z0-9_]*`.
    #[non_exhaustive]
    InvalidBindName {
        /// The bind name.
        name: String,
    },
    /// A `LET` sets one of SurrealDB's protected variables: `access`,
    /// `auth`, `token` or `session`.
    #[non_exhaustive]
    ProtectedVariable {
        /// The variable name.
        name: String,
    },
    /// A function name doesn't match `ident(::ident)*` (`""`, `"string::"`,
    /// `"a b"`).
    #[non_exhaustive]
    InvalidFunctionName {
        /// The function name.
        name: String,
    },
    /// An alias is empty.
    #[non_exhaustive]
    EmptyAlias {
        /// The clause where the alias was given, such as `fields`.
        clause: &'static str,
    },
    /// One variable name is bound to two different values.
    #[non_exhaustive]
    ConflictingBinding {
        /// The variable name.
        name: String,
    },
    /// A `LET` sets a variable that a raw fragment of the same query also
    /// binds.
    #[non_exhaustive]
    LetShadowsBinding {
        /// The variable name.
        name: String,
    },
    /// A batch has no statements.
    #[non_exhaustive]
    EmptyBatch,
}

impl fmt::Display for QueryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName {
                kind,
                input,
                clause,
            } => {
                if input.is_empty() {
                    write!(formatter, "empty {kind} in `{clause}`")
                } else {
                    write!(formatter, "empty part in {kind} `{input}` in `{clause}`")
                }
            }
            Self::EmptyList { clause } => {
                write!(
                    formatter,
                    "empty list in `{clause}`, which needs at least one item"
                )
            }
            Self::ReservedPrefix { name } => {
                write!(
                    formatter,
                    "variable `{name}` uses the reserved prefix `qb_`"
                )
            }
            Self::InvalidBindName { name } => write!(
                formatter,
                "bind name `{name}` is not an identifier: expected `[A-Za-z_][A-Za-z0-9_]*`"
            ),
            Self::ProtectedVariable { name } => write!(
                formatter,
                "variable `{name}` is protected and can't be set with `LET`"
            ),
            Self::InvalidFunctionName { name } => {
                if name.is_empty() {
                    formatter.write_str("empty function name")
                } else {
                    write!(
                        formatter,
                        "function name `{name}` doesn't match `ident(::ident)*`"
                    )
                }
            }
            Self::EmptyAlias { clause } => write!(formatter, "empty alias in `{clause}`"),
            Self::ConflictingBinding { name } => {
                write!(
                    formatter,
                    "variable `{name}` is bound to two different values"
                )
            }
            Self::LetShadowsBinding { name } => write!(
                formatter,
                "variable `{name}` is set by `LET` and also bound by a raw fragment"
            ),
            Self::EmptyBatch => {
                formatter.write_str("empty batch, which needs at least one statement")
            }
        }
    }
}

impl std::error::Error for QueryError {}

impl From<QueryError> for Error {
    fn from(error: QueryError) -> Self {
        Error::validation(error.to_string(), ValidationError::InvalidRequest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(name: &str) -> String {
        name.to_string()
    }

    #[test]
    fn every_variant_displays_a_lowercase_sentence_naming_the_input() {
        let cases = [
            (
                QueryError::EmptyName {
                    kind: "field path",
                    input: name(""),
                    clause: "omit",
                },
                "empty field path in `omit`",
            ),
            (
                QueryError::EmptyName {
                    kind: "field path",
                    input: name("a..b"),
                    clause: "fields",
                },
                "empty part in field path `a..b` in `fields`",
            ),
            (
                QueryError::EmptyList { clause: "fetch" },
                "empty list in `fetch`, which needs at least one item",
            ),
            (
                QueryError::ReservedPrefix { name: name("qb_x") },
                "variable `qb_x` uses the reserved prefix `qb_`",
            ),
            (
                QueryError::InvalidBindName { name: name("a b") },
                "bind name `a b` is not an identifier: expected `[A-Za-z_][A-Za-z0-9_]*`",
            ),
            (
                QueryError::ProtectedVariable { name: name("auth") },
                "variable `auth` is protected and can't be set with `LET`",
            ),
            (
                QueryError::InvalidFunctionName { name: name("") },
                "empty function name",
            ),
            (
                QueryError::InvalidFunctionName {
                    name: name("string::"),
                },
                "function name `string::` doesn't match `ident(::ident)*`",
            ),
            (
                QueryError::EmptyAlias { clause: "fields" },
                "empty alias in `fields`",
            ),
            (
                QueryError::ConflictingBinding { name: name("age") },
                "variable `age` is bound to two different values",
            ),
            (
                QueryError::LetShadowsBinding { name: name("age") },
                "variable `age` is set by `LET` and also bound by a raw fragment",
            ),
            (
                QueryError::EmptyBatch,
                "empty batch, which needs at least one statement",
            ),
        ];

        for (error, expected) in cases {
            let message = error.to_string();
            assert_eq!(message, expected);
            assert!(
                message.starts_with(|c: char| c.is_ascii_lowercase()),
                "{message} doesn't start lowercase"
            );
        }
    }

    #[test]
    fn question_mark_turns_a_query_error_into_a_validation_error() {
        fn build() -> Result<(), Error> {
            Err(QueryError::EmptyList { clause: "from" })?;
            Ok(())
        }

        let error = build().expect_err("the conversion keeps the failure");
        assert!(error.is_validation());
        assert_eq!(
            error.validation_details(),
            Some(&ValidationError::InvalidRequest)
        );
        assert_eq!(
            error.message(),
            "empty list in `from`, which needs at least one item"
        );
    }

    #[test]
    fn query_error_is_a_std_error() {
        let error: Box<dyn std::error::Error + Send + Sync> = Box::new(QueryError::EmptyBatch);
        assert_eq!(
            error.to_string(),
            "empty batch, which needs at least one statement"
        );
        assert!(error.source().is_none());
    }
}

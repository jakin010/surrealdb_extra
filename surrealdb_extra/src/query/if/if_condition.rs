use std::fmt;

use crate::query::{Block, Expr, If};

/// The condition of an `IF` that has no branch yet: [`If::when`] returns it,
/// and its only method is [`then`](Self::then).
///
/// It doesn't build and is no statement or expression, so an `IF` without
/// a branch doesn't compile:
///
/// ```compile_fail
/// use surrealdb_extra::query::{Expr, If};
///
/// let query = If::when(Expr::param("ready")).build();
/// ```
///
/// `Debug` prints each bound value as `<redacted>`.
#[derive(Clone)]
pub struct IfCondition {
    condition: Expr,
}

impl IfCondition {
    pub(super) fn new(condition: Expr) -> Self {
        Self { condition }
    }

    /// The branch taken when the condition holds: `IF condition { block }`.
    #[must_use]
    pub fn then(self, block: impl Into<Block>) -> If {
        If::new(self.condition, block.into())
    }
}

impl fmt::Debug for IfCondition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IfCondition")
            .field("condition", &self.condition)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn then_turns_the_condition_into_an_if() {
        let query = If::when(Expr::param("ready"))
            .then(Expr::param("a"))
            .build()
            .unwrap();
        assert_eq!(query.sql(), "IF $ready { $a }");
    }

    #[test]
    fn a_cloned_condition_gives_the_same_if() {
        let condition = If::when(Expr::field("age").gt(18));
        let first = condition.clone().then(Block::new()).build().unwrap();
        let second = condition.then(Block::new()).build().unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn debug_redacts_the_bound_value() {
        let condition = If::when(Expr::field("password").eq("hunter2"));
        let debug = format!("{condition:?}");
        assert!(debug.starts_with("IfCondition { condition: "), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(!format!("{condition:#?}").contains("hunter2"));
    }

    #[test]
    fn if_condition_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<IfCondition>();
    }
}

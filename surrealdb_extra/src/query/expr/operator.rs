/// A binary operator of an [`Expr`](super::Expr).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operator {
    NullishOr,
    TruthyOr,
    Or,
    And,
    Eq,
    Ne,
    Is,
    IsNot,
    Lt,
    Lte,
    Gt,
    Gte,
    In,
    NotIn,
    AllInside,
    AnyInside,
    NoneInside,
    Contains,
    ContainsNot,
    ContainsAll,
    ContainsAny,
    ContainsNone,
    Matches,
    Add,
    Sub,
    Mul,
    Div,
}

impl Operator {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::NullishOr => "??",
            Self::TruthyOr => "?:",
            Self::Or => "OR",
            Self::And => "AND",
            Self::Eq => "=",
            Self::Ne => "!=",
            Self::Is => "IS",
            Self::IsNot => "IS NOT",
            Self::Lt => "<",
            Self::Lte => "<=",
            Self::Gt => ">",
            Self::Gte => ">=",
            Self::In => "IN",
            Self::NotIn => "NOT IN",
            Self::AllInside => "ALLINSIDE",
            Self::AnyInside => "ANYINSIDE",
            Self::NoneInside => "NONEINSIDE",
            Self::Contains => "CONTAINS",
            Self::ContainsNot => "CONTAINSNOT",
            Self::ContainsAll => "CONTAINSALL",
            Self::ContainsAny => "CONTAINSANY",
            Self::ContainsNone => "CONTAINSNONE",
            Self::Matches => "@@",
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
        }
    }

    /// How tightly the operator binds, from 0 (`??`, `?:`) to 6 (`*`, `/`),
    /// as the SurrealDB 4.0 parser's `BINARY_BP` orders them. `@@` parses at
    /// the level of `=` but the parser's chain check treats it as level 4,
    /// as this does.
    pub(crate) fn level(self) -> u8 {
        match self {
            Self::NullishOr | Self::TruthyOr => 0,
            Self::Or => 1,
            Self::And => 2,
            Self::Eq | Self::Ne | Self::Is | Self::IsNot => 3,
            Self::Lt
            | Self::Lte
            | Self::Gt
            | Self::Gte
            | Self::In
            | Self::NotIn
            | Self::AllInside
            | Self::AnyInside
            | Self::NoneInside
            | Self::Contains
            | Self::ContainsNot
            | Self::ContainsAll
            | Self::ContainsAny
            | Self::ContainsNone
            | Self::Matches => 4,
            Self::Add | Self::Sub => 5,
            Self::Mul | Self::Div => 6,
        }
    }

    /// The parser rejects one comparison as the bare operand of another:
    /// `a = b = c`.
    pub(crate) fn is_comparison(self) -> bool {
        matches!(self.level(), 3 | 4)
    }

    /// Whether a right-nested chain of this operator renders without
    /// parentheses: `a AND (b AND c)` as `a AND b AND c`.
    pub(crate) fn chains_flat(self) -> bool {
        matches!(
            self,
            Self::NullishOr | Self::TruthyOr | Self::Or | Self::And | Self::Add | Self::Mul
        )
    }

    /// `??` and `?:` share a level but are different operators: one inside
    /// the other is grouped on either side, `(a ?? b) ?: c`.
    pub(crate) fn mixes_with(self, other: Self) -> bool {
        self != other && self.level() == 0 && other.level() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_follow_the_parser_from_loosest_to_tightest() {
        let levels = [
            (Operator::NullishOr, 0),
            (Operator::TruthyOr, 0),
            (Operator::Or, 1),
            (Operator::And, 2),
            (Operator::Eq, 3),
            (Operator::Ne, 3),
            (Operator::Is, 3),
            (Operator::IsNot, 3),
            (Operator::Lt, 4),
            (Operator::Lte, 4),
            (Operator::Gt, 4),
            (Operator::Gte, 4),
            (Operator::In, 4),
            (Operator::NotIn, 4),
            (Operator::AllInside, 4),
            (Operator::AnyInside, 4),
            (Operator::NoneInside, 4),
            (Operator::Contains, 4),
            (Operator::ContainsNot, 4),
            (Operator::ContainsAll, 4),
            (Operator::ContainsAny, 4),
            (Operator::ContainsNone, 4),
            (Operator::Matches, 4),
            (Operator::Add, 5),
            (Operator::Sub, 5),
            (Operator::Mul, 6),
            (Operator::Div, 6),
        ];
        for (operator, level) in levels {
            assert_eq!(operator.level(), level, "{operator:?}");
            assert_eq!(
                operator.is_comparison(),
                level == 3 || level == 4,
                "{operator:?}"
            );
        }
    }

    #[test]
    fn only_the_fallbacks_and_or_plus_and_times_chain_flat() {
        for operator in [
            Operator::NullishOr,
            Operator::TruthyOr,
            Operator::Or,
            Operator::And,
            Operator::Add,
            Operator::Mul,
        ] {
            assert!(operator.chains_flat(), "{operator:?}");
        }
        for operator in [Operator::Sub, Operator::Div, Operator::Eq, Operator::Lt] {
            assert!(!operator.chains_flat(), "{operator:?}");
        }
    }

    #[test]
    fn only_nullish_or_and_truthy_or_mix_with_each_other() {
        assert!(Operator::NullishOr.mixes_with(Operator::TruthyOr));
        assert!(Operator::TruthyOr.mixes_with(Operator::NullishOr));
        assert!(!Operator::NullishOr.mixes_with(Operator::NullishOr));
        assert!(!Operator::TruthyOr.mixes_with(Operator::TruthyOr));
        assert!(!Operator::NullishOr.mixes_with(Operator::Or));
        assert!(!Operator::Or.mixes_with(Operator::And));
    }
}

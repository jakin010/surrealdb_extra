use crate::query::sql_writer::SqlWriter;
use crate::query::{Order, QueryError};

/// The `ORDER BY` clause of `SELECT`: a list of orders, or `RAND()`. An
/// order adds to the list and replaces `RAND()`; `RAND()` replaces the list.
#[derive(Clone, Debug)]
pub(crate) enum OrderBy {
    Random,
    By(Vec<Order>),
}

impl OrderBy {
    pub(crate) fn push(&mut self, order: Order) {
        match self {
            Self::By(orders) => orders.push(order),
            Self::Random => *self = Self::By(vec![order]),
        }
    }

    /// Writes the whole clause, `ORDER BY ..`.
    pub(crate) fn render(&self, writer: &mut SqlWriter) -> Result<(), QueryError> {
        match self {
            Self::Random => writer.push_str("ORDER BY RAND()"),
            Self::By(orders) => {
                writer.push_str("ORDER BY ");
                for (position, order) in orders.iter().enumerate() {
                    if position > 0 {
                        writer.push_str(", ");
                    }
                    order.render(writer)?;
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

    fn built(order_by: &OrderBy) -> Result<Query, QueryError> {
        let mut writer = SqlWriter::new();
        order_by.render(&mut writer)?;
        Ok(writer.finish())
    }

    #[test]
    fn random_renders_rand() {
        assert_eq!(built(&OrderBy::Random).unwrap().sql(), "ORDER BY RAND()");
    }

    #[test]
    fn orders_join_with_commas_in_push_order() {
        let mut order_by = OrderBy::By(vec![Order::by("name").asc()]);
        order_by.push(Order::by("age").desc());
        assert_eq!(
            built(&order_by).unwrap().sql(),
            "ORDER BY name ASC, age DESC"
        );
    }

    #[test]
    fn an_order_pushed_onto_random_replaces_it() {
        let mut order_by = OrderBy::Random;
        order_by.push(Order::by("name"));
        assert_eq!(built(&order_by).unwrap().sql(), "ORDER BY name");
    }

    #[test]
    fn an_order_error_comes_through() {
        let order_by = OrderBy::By(vec![Order::function(
            "not a name",
            Vec::<crate::query::Expr>::new(),
        )]);
        assert!(matches!(
            built(&order_by),
            Err(QueryError::InvalidFunctionName { .. })
        ));
    }
}

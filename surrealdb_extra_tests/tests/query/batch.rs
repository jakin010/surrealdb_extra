use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Batch, Block, Create, Expr, If, Let, Query, QueryError, Raw, Transaction, Update,
};

use crate::embedded_db::{TestError, fresh, run};

/// Sends the query with its variables and gives back every statement's
/// result, in order.
async fn results(db: &Surreal<Db>, query: Query) -> Result<Vec<Value>, TestError> {
    let (sql, variables) = query.into_parts();
    let mut response = db.query(sql).bind(variables).await?.check()?;
    let mut values = Vec::new();
    for index in 0..response.num_statements() {
        values.push(response.take::<Value>(index)?);
    }
    Ok(values)
}

fn let_user_then_set_account_owner() -> Batch {
    Batch::new()
        .statement(Let::new(
            "user",
            Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"),
        ))
        .statement(
            Update::new(RecordId::new("account", "tobie"))
                .set("owner", Expr::param("user").part("id")),
        )
}

#[test]
fn a_let_then_an_update_render_with_one_numbering_in_statement_order() {
    let query = let_user_then_set_account_owner().build().unwrap();
    assert_eq!(
        query.sql(),
        "LET $user = (CREATE $qb_0 SET name = $qb_1); UPDATE $qb_2 SET owner = $user.id;"
    );
    assert_eq!(query.variables().len(), 3);
    assert_eq!(
        query.variables().get("qb_0"),
        Some(&RecordId::new("person", "tobie").into_value())
    );
    assert_eq!(
        query.variables().get("qb_1"),
        Some(&"Tobie".to_string().into_value())
    );
    assert_eq!(
        query.variables().get("qb_2"),
        Some(&RecordId::new("account", "tobie").into_value())
    );
}

#[test]
fn an_update_reads_the_variable_an_earlier_let_set_and_each_statement_gives_one_result() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE account:tobie").await?.check()?;
        let values = results(&db, let_user_then_set_account_owner().build()?).await?;
        assert_eq!(values.len(), 2);
        assert_eq!(values[0], Value::None);

        let owner: Option<RecordId> = db
            .query("SELECT VALUE owner FROM ONLY account:tobie")
            .await?
            .check()?
            .take(0)?;
        assert_eq!(owner, Some(RecordId::new("person", "tobie")));

        let updated: Vec<Option<RecordId>> = db
            .query("$result.owner")
            .bind(("result", values[1].clone()))
            .await?
            .check()?
            .take(0)?;
        assert_eq!(updated, vec![Some(RecordId::new("person", "tobie"))]);
        Ok(())
    });
}

fn flag_batch() -> Batch {
    Batch::new()
        .statement(Let::new(
            "v",
            If::when(Expr::param("flag"))
                .then(Expr::value("yes"))
                .otherwise(Expr::value("no")),
        ))
        .statement(Expr::param("v"))
}

#[test]
fn an_if_as_a_let_value_renders_in_parentheses_and_gives_the_taken_branch() {
    run(async {
        let db = fresh().await?;
        let query = flag_batch().build()?;
        assert_eq!(
            query.sql(),
            "LET $v = (IF $flag { $qb_0 } ELSE { $qb_1 }); $v;"
        );
        for (flag, expected) in [(true, "yes"), (false, "no")] {
            let (sql, variables) = flag_batch().build()?.into_parts();
            let mut response = db
                .query(sql)
                .bind(variables)
                .bind(("flag", flag))
                .await?
                .check()?;
            assert_eq!(response.num_statements(), 2);
            assert_eq!(response.take::<Value>(0)?, Value::None);
            assert_eq!(
                response.take::<Value>(1)?,
                expected.to_string().into_value()
            );
        }
        Ok(())
    });
}

#[test]
fn an_empty_batch_fails_with_an_error_naming_the_empty_batch() {
    let error = Batch::new().build().unwrap_err();
    assert!(matches!(error, QueryError::EmptyBatch { .. }), "{error:?}");
    assert!(error.to_string().contains("empty batch"), "{error}");
}

#[test]
fn a_let_and_a_raw_binding_of_one_name_fail_in_either_order_naming_it() {
    let let_first = Batch::new()
        .statement(Let::new("x", 2_i64))
        .statement(Raw::new("$x").bind("x", 1_i64));
    let raw_first = Batch::new()
        .statement(Raw::new("$x").bind("x", 1_i64))
        .statement(Let::new("x", 2_i64));
    for batch in [let_first, raw_first] {
        let error = batch.build().unwrap_err();
        assert!(
            matches!(&error, QueryError::LetShadowsBinding { name, .. } if name == "x"),
            "{error:?}"
        );
        assert!(error.to_string().contains("`x`"), "{error}");
    }
}

#[test]
fn a_let_read_by_a_raw_fragment_that_binds_nothing_builds_and_runs() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(Let::new("x", 41_i64))
            .statement(Raw::new("$x + 1"))
            .build()?;
        assert_eq!(query.sql(), "LET $x = $qb_0; $x + 1;");
        let values = results(&db, query).await?;
        assert_eq!(values, vec![Value::None, 42_i64.into_value()]);
        Ok(())
    });
}

#[test]
fn every_statement_gives_one_result_in_order() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(Expr::value(1_i64))
            .statement(Let::new("a", 2_i64))
            .statement(Expr::value(3_i64))
            .statement(Expr::param("a"))
            .build()?;
        assert_eq!(query.sql(), "$qb_0; LET $a = $qb_1; $qb_2; $a;");
        let values = results(&db, query).await?;
        assert_eq!(
            values,
            vec![
                1_i64.into_value(),
                Value::None,
                3_i64.into_value(),
                2_i64.into_value(),
            ]
        );
        Ok(())
    });
}

#[test]
fn batch_is_clone_send_and_sync() {
    fn assert_traits<T: Clone + Send + Sync>() {}
    assert_traits::<Batch>();
}

#[test]
fn debug_of_a_batch_redacts_bound_values() {
    let batch = Batch::new()
        .statement(Let::new("secret", "hunter2"))
        .statement(Raw::new("$p").bind("p", "hunter3"))
        .statement(Update::new(RecordId::new("account", "a")).set("password", "hunter4"));
    for debug in [format!("{batch:?}"), format!("{batch:#?}")] {
        assert!(debug.contains("<redacted>"), "{debug}");
        assert!(!debug.contains("hunter"), "{debug}");
    }
}

#[test]
fn a_let_inside_a_block_sets_its_variable_only_until_the_end_of_the_block() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(
                If::when(true).then(
                    Block::new()
                        .statement(Let::new("x", 1_i64))
                        .statement(Expr::param("x")),
                ),
            )
            .statement(Expr::param("x"))
            .build()?;
        assert_eq!(query.sql(), "IF $qb_0 { LET $x = $qb_1; $x }; $x;");
        let values = results(&db, query).await?;
        assert_eq!(values, vec![1_i64.into_value(), Value::None]);
        Ok(())
    });
}

#[test]
fn a_let_inside_a_block_rejects_a_raw_binding_of_its_name_in_another_statement() {
    let block_let = || If::when(true).then(Block::new().statement(Let::new("x", 1_i64)));
    let let_first = Batch::new()
        .statement(block_let())
        .statement(Raw::new("$x").bind("x", 2));
    let raw_first = Batch::new()
        .statement(Raw::new("$x").bind("x", 2))
        .statement(block_let());
    for batch in [let_first, raw_first] {
        let error = batch.build().unwrap_err();
        assert!(
            matches!(&error, QueryError::LetShadowsBinding { name, .. } if name == "x"),
            "{error:?}"
        );
    }
}

#[test]
fn an_expr_statement_comparing_a_parameter_with_equals_runs_as_a_comparison() {
    run(async {
        let db = fresh().await?;
        let batch = Batch::new()
            .statement(Let::new("a", 1))
            .statement(Expr::param("a").eq(1))
            .statement(Expr::value(3).eq(3));
        let query = batch.build()?;
        assert_eq!(
            query.sql(),
            "LET $a = $qb_0; ($a = $qb_1); ($qb_2 = $qb_3);"
        );
        let values = results(&db, query).await?;
        assert_eq!(values[1..], [Value::Bool(true), Value::Bool(true)]);
        Ok(())
    });
}

#[test]
fn a_transaction_with_a_parameter_comparison_in_an_if_block_runs() {
    run(async {
        let db = fresh().await?;
        let transaction = Transaction::begin()
            .statement(Let::new("bal", 5))
            .statement(If::when(Expr::inline(true)).then(Expr::param("bal").eq(5)))
            .commit();
        let values = results(&db, transaction.build()?).await?;
        assert_eq!(values.get(2), Some(&Value::Bool(true)));
        Ok(())
    });
}

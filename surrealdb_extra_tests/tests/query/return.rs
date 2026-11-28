use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Batch, Block, Create, Expr, Field, If, Let, Query, QueryError, Return, Select,
};

use crate::embedded_db::{TestError, fetch, fresh, run};

/// Each of the query's results, in order; `count` is how many it has.
async fn results(db: &Surreal<Db>, query: Query, count: usize) -> Result<Vec<Value>, TestError> {
    let (sql, variables) = query.into_parts();
    let mut response = db.query(sql).bind(variables).await?.check()?;
    let mut values = Vec::with_capacity(count);
    for index in 0..count {
        values.push(response.take::<Value>(index)?);
    }
    Ok(values)
}

/// `person:1` with `friend` and `other` both pointing at `person:2`.
async fn people() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "DEFINE TABLE person;
         CREATE person:2 SET name = 'b';
         CREATE person:1 SET friend = person:2, other = person:2;",
    )
    .await?
    .check()?;
    Ok(db)
}

fn field_of(value: &Value, name: &str) -> Value {
    match value {
        Value::Object(object) => object.get(name).cloned().unwrap_or(Value::None),
        other => panic!("not an object: {other:?}"),
    }
}

fn person_two() -> Value {
    Value::from_t(RecordId::new("person", 2))
}

#[test]
fn a_return_of_a_parameter_gives_the_value_let_set() {
    run(async {
        let db = fresh().await?;
        let query = Return::new(Expr::param("total")).build()?;
        assert_eq!(query.sql(), "RETURN $total");
        assert!(query.variables().is_empty());
        let batch = Batch::new()
            .statement(Let::new("total", 3))
            .statement(Return::new(Expr::param("total")))
            .build()?;
        let values = results(&db, batch, 2).await?;
        assert_eq!(values[1], 3_i64.into_value());
        Ok(())
    });
}

#[test]
fn a_return_of_a_record_fetches_the_fields_given() {
    run(async {
        let db = people().await?;
        let query = Return::new(RecordId::new("person", 1))
            .fetch(["friend"])
            .build()?;
        assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend");
        let record: Value = fetch(&db, query).await?;
        assert_eq!(
            field_of(&field_of(&record, "friend"), "name"),
            "b".into_value()
        );
        assert_eq!(field_of(&record, "other"), person_two());
        Ok(())
    });
}

#[test]
fn two_fetch_calls_append_and_fetch_both_fields() {
    run(async {
        let db = people().await?;
        let query = Return::new(RecordId::new("person", 1))
            .fetch(["friend"])
            .fetch(["other"])
            .build()?;
        assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend, other");
        let record: Value = fetch(&db, query).await?;
        assert_eq!(
            field_of(&field_of(&record, "friend"), "name"),
            "b".into_value()
        );
        assert_eq!(
            field_of(&field_of(&record, "other"), "name"),
            "b".into_value()
        );
        Ok(())
    });
}

#[test]
fn a_fetching_return_of_a_record_fails_while_its_table_does_not_exist() {
    run(async {
        let db = fresh().await?;
        let query = Return::new(RecordId::new("person", 1))
            .fetch(["friend"])
            .build()?;
        let error = fetch::<Value>(&db, query)
            .await
            .expect_err("the table doesn't exist");
        assert!(error.to_string().contains("does not exist"), "{error}");
        Ok(())
    });
}

#[test]
fn a_top_level_return_is_one_more_result_and_later_statements_run() {
    run(async {
        let db = fresh().await?;
        db.query("DEFINE TABLE log").await?.check()?;
        let batch = Batch::new()
            .statement(Return::new(1))
            .statement(Create::new(RecordId::new("log", "after")))
            .statement(Return::new(2))
            .build()?;
        let values = results(&db, batch, 3).await?;
        assert_eq!(values[0], 1_i64.into_value());
        assert_eq!(values[2], 2_i64.into_value());
        let logs: Vec<Value> = fetch(&db, Select::all().from("log").build()?).await?;
        assert_eq!(logs.len(), 1);
        Ok(())
    });
}

#[test]
fn a_return_in_an_if_branch_ends_the_block_with_its_value() {
    run(async {
        let db = fresh().await?;
        db.query("DEFINE TABLE log").await?.check()?;
        let query = If::when(true)
            .then(
                Block::new()
                    .statement(Return::new(1))
                    .statement(Create::new(RecordId::new("log", "skipped")))
                    .statement(Expr::value(2)),
            )
            .build()?;
        assert_eq!(
            query.sql(),
            "IF $qb_0 { RETURN $qb_1; CREATE $qb_2; $qb_3 }"
        );
        let value: Value = fetch(&db, query).await?;
        assert_eq!(value, 1_i64.into_value());
        let logs: Vec<Value> = fetch(&db, Select::all().from("log").build()?).await?;
        assert!(logs.is_empty(), "{logs:?}");
        Ok(())
    });
}

/// E-9: the `RETURN` ends the `LET` itself, so `$v` stays unset.
#[test]
fn a_return_in_an_if_assigned_by_let_ends_the_let_and_leaves_the_variable_unset() {
    run(async {
        let db = fresh().await?;
        let batch = Batch::new()
            .statement(Let::new("v", If::when(true).then(Return::new(1))))
            .statement(Return::new(Expr::param("v")))
            .statement(Return::new(5))
            .build()?;
        assert_eq!(
            batch.sql(),
            "LET $v = (IF $qb_0 { RETURN $qb_1 }); RETURN $v; RETURN $qb_2;"
        );
        let values = results(&db, batch, 3).await?;
        assert_eq!(
            values,
            vec![1_i64.into_value(), Value::None, 5_i64.into_value()]
        );
        Ok(())
    });
}

#[test]
fn an_empty_fetch_list_fails_build_naming_fetch() {
    let error = Return::new(1).fetch(Vec::<Field>::new()).build();
    assert!(
        matches!(
            error,
            Err(QueryError::EmptyList {
                clause: "fetch",
                ..
            })
        ),
        "{error:?}"
    );
}

#[test]
fn an_empty_fetch_field_fails_build_naming_fetch() {
    for input in ["", "a..b"] {
        let error = Return::new(1).fetch(["friend", input]).build();
        assert!(
            matches!(
                &error,
                Err(QueryError::EmptyName { clause: "fetch", input: given, .. }) if given == input
            ),
            "{input}: {error:?}"
        );
    }
}

#[test]
fn a_return_is_clone_send_sync_and_debug_hides_values() {
    fn assert_traits<T: Clone + Send + Sync + std::fmt::Debug>() {}
    assert_traits::<Return>();
    let statement = Return::new("hunter2").fetch(["friend"]);
    let debug = format!("{:?}", statement.clone());
    assert!(!debug.contains("hunter2"), "{debug}");
    assert!(debug.contains("friend"), "{debug}");
}

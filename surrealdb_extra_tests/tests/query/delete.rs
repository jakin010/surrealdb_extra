use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{Delete, Expr, Query, Return, Selection, Target};

use crate::embedded_db::run;

async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("t").use_db("t").await?;
    db.query(
        "DEFINE INDEX idx_age ON person FIELDS age;
         CREATE person:1 SET name = 'a', age = 10;
         CREATE person:2 SET name = 'b', age = 15;
         CREATE person:3 SET name = 'c', age = 30;
         CREATE user:1, user:2;
         RELATE person:1->likes->person:3;
         RELATE person:2->likes->person:3;",
    )
    .await?
    .check()?;
    Ok(db)
}

async fn execute(db: &Surreal<Db>, query: Query) -> Result<Value, surrealdb::Error> {
    let (sql, variables) = query.into_parts();
    db.query(sql).bind(variables).await?.check()?.take(0)
}

async fn count(db: &Surreal<Db>, table: &str) -> Result<usize, surrealdb::Error> {
    let rows: Vec<Value> = db.query(format!("SELECT * FROM {table}")).await?.take(0)?;
    Ok(rows.len())
}

fn rows(value: Value) -> Vec<Value> {
    match value {
        Value::Array(array) => array.into_iter().collect(),
        other => panic!("expected an array, got {other:?}"),
    }
}

fn person(id: i64) -> RecordId {
    RecordId::new("person", id)
}

#[test]
fn the_section_six_example_renders_with_one_variable() {
    let query = Delete::new("person")
        .with_noindex()
        .condition(Expr::field("age").lt(18))
        .returning(Return::Before)
        .timeout(Duration::from_secs(5))
        .explain()
        .build()
        .unwrap();
    assert_eq!(
        query.sql(),
        "DELETE person WITH NOINDEX WHERE age < $qb_0 RETURN BEFORE TIMEOUT 5s EXPLAIN"
    );
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("qb_0"), Some(&18_i64.into_value()));
}

#[test]
fn the_example_returns_the_deleted_records_and_keeps_the_others() {
    run(async {
        let db = seeded().await?;
        let query = Delete::new("person")
            .with_noindex()
            .condition(Expr::field("age").lt(18))
            .returning(Return::Before)
            .timeout(Duration::from_secs(5))
            .build()?;
        let deleted = rows(execute(&db, query).await?);
        assert_eq!(deleted.len(), 2);

        let remaining: Vec<RecordId> = db.query("SELECT VALUE id FROM person").await?.take(0)?;
        assert_eq!(remaining, vec![person(3)]);
        Ok(())
    });
}

#[test]
fn the_database_accepts_each_shape_of_delete() {
    run(async {
        let db = seeded().await?;

        let record = Delete::new(person(1)).build()?;
        assert_eq!(record.sql(), "DELETE $qb_0");
        execute(&db, record).await?;

        let only = Delete::new(person(2))
            .only()
            .returning(Return::Before)
            .build()?;
        assert_eq!(only.sql(), "DELETE ONLY $qb_0 RETURN BEFORE");
        let deleted = execute(&db, only).await?;
        assert!(matches!(deleted, Value::Object(_)), "{deleted:?}");

        let several = Delete::new([
            Target::from(RecordId::new("user", 1)),
            Target::from(RecordId::new("user", 2)),
        ])
        .explain()
        .build()?;
        assert_eq!(several.sql(), "DELETE $qb_0, $qb_1 EXPLAIN");
        execute(&db, several).await?;

        let table = Delete::new("person")
            .with_noindex()
            .condition(Expr::field("age").gte(18))
            .returning(Return::Diff)
            .timeout(Duration::from_secs(5))
            .build()?;
        assert_eq!(
            table.sql(),
            "DELETE person WITH NOINDEX WHERE age >= $qb_0 RETURN DIFF TIMEOUT 5s"
        );
        execute(&db, table).await?;
        assert_eq!(count(&db, "person").await?, 0);

        let indexed = Delete::new("person")
            .with_index(["idx_age"])
            .condition(Expr::field("age").gt(1))
            .explain_full()
            .build()?;
        assert_eq!(
            indexed.sql(),
            "DELETE person WITH INDEX idx_age WHERE age > $qb_0 EXPLAIN FULL"
        );
        execute(&db, indexed).await?;
        Ok(())
    });
}

#[test]
fn explain_gives_the_plan_and_deletes_nothing() {
    run(async {
        let db = seeded().await?;
        let query = Delete::new([Target::from("person"), Target::from("user")])
            .explain()
            .build()?;
        assert_eq!(query.sql(), "DELETE person, `user` EXPLAIN");
        execute(&db, query).await?;
        assert_eq!(count(&db, "person").await?, 3);
        assert_eq!(count(&db, "user").await?, 2);
        Ok(())
    });
}

#[test]
fn an_edge_target_deletes_the_edge() {
    run(async {
        let db = seeded().await?;
        let query = Delete::new(Expr::value(person(1)).outgoing("likes")).build()?;
        assert_eq!(query.sql(), "DELETE $qb_0->likes");
        execute(&db, query).await?;

        let edges: Vec<RecordId> = db.query("SELECT VALUE in FROM likes").await?.take(0)?;
        assert_eq!(edges, vec![person(2)]);
        assert_eq!(count(&db, "person").await?, 3);
        Ok(())
    });
}

#[test]
fn a_delete_of_a_missing_record_builds_and_returns_an_empty_array() {
    run(async {
        let db = seeded().await?;
        let query = Delete::new(person(99)).returning(Return::Before).build()?;
        assert_eq!(rows(execute(&db, query).await?), Vec::<Value>::new());

        let plain = Delete::new(person(99)).build()?;
        assert_eq!(rows(execute(&db, plain).await?), Vec::<Value>::new());
        Ok(())
    });
}

#[test]
fn each_return_form_runs_and_after_gives_none_for_each_deleted_record() {
    run(async {
        let cases = [
            (Return::None, "DELETE $qb_0 RETURN NONE"),
            (Return::Null, "DELETE $qb_0 RETURN NULL"),
            (Return::Diff, "DELETE $qb_0 RETURN DIFF"),
            (Return::After, "DELETE $qb_0 RETURN AFTER"),
            (Return::Before, "DELETE $qb_0 RETURN BEFORE"),
            (
                Return::value(Expr::field("id")),
                "DELETE $qb_0 RETURN VALUE id",
            ),
            (
                Return::fields([
                    Selection::field("name"),
                    Selection::field("age").alias("years"),
                ]),
                "DELETE $qb_0 RETURN name, age AS years",
            ),
        ];
        for (returning, expected) in cases {
            let db = seeded().await?;
            let query = Delete::new(person(1)).returning(returning).build()?;
            assert_eq!(query.sql(), expected);
            execute(&db, query).await?;
            assert_eq!(count(&db, "person").await?, 2, "{expected}");
        }

        // SurrealDB 4.0.1 gives `NONE` for each deleted record, not the empty
        // array the docs describe.
        let db = seeded().await?;
        let after = Delete::new(person(1)).returning(Return::After).build()?;
        assert_eq!(rows(execute(&db, after).await?), vec![Value::None]);

        let default = Delete::new(RecordId::new("user", 1)).build()?;
        assert_eq!(rows(execute(&db, default).await?), Vec::<Value>::new());

        let before = Delete::new(person(2)).returning(Return::Before).build()?;
        assert_eq!(rows(execute(&db, before).await?).len(), 1);

        let value = Delete::new(person(3))
            .returning(Return::value(Expr::field("id")))
            .build()?;
        let ids = rows(execute(&db, value).await?);
        assert_eq!(ids, vec![Value::None]);
        Ok(())
    });
}

#[test]
fn delete_only_with_two_targets_builds_and_fails_at_run_time() {
    run(async {
        let db = seeded().await?;
        let query = Delete::new([person(1), person(2)])
            .only()
            .returning(Return::Before)
            .build()?;
        assert_eq!(query.sql(), "DELETE ONLY $qb_0, $qb_1 RETURN BEFORE");
        let result = execute(&db, query).await;
        assert!(result.is_err(), "{result:?}");
        Ok(())
    });
}

#[test]
fn the_database_rejects_a_data_clause_on_delete() {
    run(async {
        let db = seeded().await?;
        let result = match db.query("DELETE person SET age = 1").await {
            Ok(response) => response.check().map(drop),
            Err(error) => Err(error),
        };
        assert!(result.is_err(), "{result:?}");
        assert_eq!(count(&db, "person").await?, 3);
        Ok(())
    });
}

#[test]
fn no_built_delete_starts_with_delete_from() {
    let built = [
        Delete::new("person").build().unwrap(),
        Delete::new("from").build().unwrap(),
        Delete::new(person(1)).only().build().unwrap(),
        Delete::new(Expr::param("from")).build().unwrap(),
    ];
    for query in built {
        assert!(query.sql().starts_with("DELETE "), "{}", query.sql());
        assert!(!query.sql().starts_with("DELETE FROM"), "{}", query.sql());
    }
}

#[test]
fn an_empty_target_list_and_an_empty_index_list_fail_naming_the_clause() {
    let targets = Delete::new(Vec::<Target>::new()).build().unwrap_err();
    assert_eq!(
        targets.to_string(),
        "empty list in `delete`, which needs at least one item"
    );

    let index = Delete::new("person")
        .with_index(Vec::<String>::new())
        .build()
        .unwrap_err();
    assert_eq!(
        index.to_string(),
        "empty list in `with index`, which needs at least one item"
    );
}

#[test]
fn a_cloned_delete_builds_equal_queries_and_debug_hides_values() {
    let delete = Delete::new(person(1))
        .condition(Expr::field("password").eq("hunter2"))
        .returning(Return::Before);
    assert_eq!(
        delete.clone().build().unwrap(),
        delete.clone().build().unwrap()
    );

    let debug = format!("{delete:?}");
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(!debug.contains("hunter2"), "{debug}");
}

#[test]
fn delete_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Delete>();
}

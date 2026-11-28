use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{RecordId, RecordIdKeyRange, SurrealValue, Value};
use surrealdb_extra::query::{Delete, Expr, Query, Returning, Select, Selection, Target};

use crate::embedded_db::{assert_variables, count, fetch, fresh, ids_of, run, select_value};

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
        .returning(Returning::Before)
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
            .returning(Returning::Before)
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
            .returning(Returning::Before)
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
            .returning(Returning::Diff)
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
        let query = Delete::new(person(99))
            .returning(Returning::Before)
            .build()?;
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
            (Returning::None, "DELETE $qb_0 RETURN NONE"),
            (Returning::Null, "DELETE $qb_0 RETURN NULL"),
            (Returning::Diff, "DELETE $qb_0 RETURN DIFF"),
            (Returning::After, "DELETE $qb_0 RETURN AFTER"),
            (Returning::Before, "DELETE $qb_0 RETURN BEFORE"),
            (
                Returning::value(Expr::field("id")),
                "DELETE $qb_0 RETURN VALUE id",
            ),
            (
                Returning::fields([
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
        let after = Delete::new(person(1)).returning(Returning::After).build()?;
        assert_eq!(rows(execute(&db, after).await?), vec![Value::None]);

        let default = Delete::new(RecordId::new("user", 1)).build()?;
        assert_eq!(rows(execute(&db, default).await?), Vec::<Value>::new());

        let before = Delete::new(person(2))
            .returning(Returning::Before)
            .build()?;
        assert_eq!(rows(execute(&db, before).await?).len(), 1);

        let value = Delete::new(person(3))
            .returning(Returning::value(Expr::field("id")))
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
            .returning(Returning::Before)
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
        .returning(Returning::Before);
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

#[test]
fn a_delete_where_with_a_subquery_two_deep_removes_only_the_comments_of_banned_authors() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE person:1 SET banned = true;
             CREATE person:2 SET banned = false;
             CREATE person:3 SET banned = true;
             CREATE post:1 SET author = person:1;
             CREATE post:2 SET author = person:2;
             CREATE post:3 SET author = person:3;
             CREATE post:4 SET author = person:1;
             CREATE comment:1 SET post = post:1;
             CREATE comment:2 SET post = post:2;
             CREATE comment:3 SET post = post:3;
             CREATE comment:4 SET post = post:4;
             CREATE comment:5 SET post = post:2;",
        )
        .await?
        .check()?;
        let banned = Select::value(Expr::field("id"))
            .from("person")
            .condition(Expr::field("banned").eq(true));
        let posts = Select::value(Expr::field("id"))
            .from("post")
            .condition(Expr::field("author").is_in(banned));
        let query = Delete::new("comment")
            .condition(Expr::field("post").is_in(posts))
            .returning(Returning::Before)
            .build()?;
        assert_eq!(
            query.sql(),
            "DELETE `comment` WHERE `post` IN (SELECT VALUE id FROM `post` \
             WHERE author IN (SELECT VALUE id FROM person WHERE banned = $qb_0)) \
             RETURN BEFORE"
        );
        assert_eq!(query.variables().len(), 1);
        assert_eq!(query.variables().get("qb_0"), Some(&true.into_value()));

        let comment = |key: i64| RecordId::new("comment", key);
        let deleted: Vec<Value> = fetch(&db, query).await?;
        let mut deleted = ids_of(deleted);
        deleted.sort();
        assert_eq!(
            deleted,
            vec![
                comment(1).into_value(),
                comment(3).into_value(),
                comment(4).into_value()
            ]
        );
        let remaining: Vec<RecordId> =
            select_value(&db, "SELECT VALUE id FROM comment ORDER BY id").await?;
        assert_eq!(remaining, vec![comment(2), comment(5)]);
        let posts: Vec<RecordId> =
            select_value(&db, "SELECT VALUE id FROM post ORDER BY id").await?;
        assert_eq!(posts.len(), 4);
        let people: Vec<RecordId> =
            select_value(&db, "SELECT VALUE id FROM person ORDER BY id").await?;
        assert_eq!(people, vec![person(1), person(2), person(3)]);
        Ok(())
    });
}

#[test]
fn a_delete_over_a_record_id_range_keeps_the_records_outside_it() {
    run(async {
        let db = fresh().await?;
        db.query("FOR $key IN 1..=6 { CREATE type::record('person', $key) SET n = $key };")
            .await?
            .check()?;
        let range = RecordId::new("person", RecordIdKeyRange::from(2..5));
        let query = Delete::new(range.clone())
            .returning(Returning::Before)
            .build()?;
        assert_eq!(query.sql(), "DELETE $qb_0 RETURN BEFORE");
        assert_eq!(query.variables().len(), 1);
        assert_eq!(query.variables().get("qb_0"), Some(&range.into_value()));

        let deleted: Vec<Value> = fetch(&db, query).await?;
        let mut deleted = ids_of(deleted);
        deleted.sort();
        assert_eq!(
            deleted,
            vec![
                person(2).into_value(),
                person(3).into_value(),
                person(4).into_value()
            ]
        );
        let remaining: Vec<RecordId> =
            select_value(&db, "SELECT VALUE id FROM person ORDER BY id").await?;
        assert_eq!(remaining, vec![person(1), person(5), person(6)]);
        Ok(())
    });
}

#[test]
fn a_delete_over_an_inclusive_record_id_range_with_a_condition_keeps_the_others() {
    run(async {
        let db = fresh().await?;
        db.query("FOR $key IN 1..=6 { CREATE type::record('person', $key) SET n = $key };")
            .await?
            .check()?;
        let range = RecordId::new("person", RecordIdKeyRange::from(2..=5));
        let query = Delete::new(range.clone())
            .condition(Expr::field("n").ne(3_i64))
            .build()?;
        assert_eq!(query.sql(), "DELETE $qb_0 WHERE n != $qb_1");
        assert_eq!(query.variables().len(), 2);
        assert_eq!(query.variables().get("qb_0"), Some(&range.into_value()));
        assert_eq!(query.variables().get("qb_1"), Some(&3_i64.into_value()));

        let returned: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(returned, Vec::<Value>::new());
        let remaining: Vec<RecordId> =
            select_value(&db, "SELECT VALUE id FROM person ORDER BY id").await?;
        assert_eq!(remaining, vec![person(1), person(3), person(6)]);
        Ok(())
    });
}

/// `person:1` likes `post:1` and `post:2`; `person:2` likes `post:2`.
const LIKES_SEED: &str = "
    CREATE person:1, person:2, post:1, post:2;
    RELATE person:1->likes->post:1;
    RELATE person:1->likes->post:2;
    RELATE person:2->likes->post:2;";

fn post(id: i64) -> RecordId {
    RecordId::new("post", id)
}

fn likes_pairs(rows: Vec<Value>) -> Vec<(Value, Value)> {
    let mut pairs: Vec<(Value, Value)> = rows
        .into_iter()
        .map(|row| match row {
            Value::Object(object) => (
                object.get("in").cloned().unwrap_or(Value::None),
                object.get("out").cloned().unwrap_or(Value::None),
            ),
            other => (other, Value::None),
        })
        .collect();
    pairs.sort_by_key(|pair| format!("{pair:?}"));
    pairs
}

#[test]
fn an_edge_path_target_with_a_where_on_out_deletes_only_the_matching_edge() {
    run(async {
        let db = fresh().await?;
        db.query(LIKES_SEED).await?.check()?;
        let query = Delete::new(Expr::value(person(1)).outgoing("likes"))
            .condition(Expr::field("out").eq(post(1)))
            .returning(Returning::Before)
            .build()?;
        assert_eq!(
            query.sql(),
            "DELETE $qb_0->likes WHERE `out` = $qb_1 RETURN BEFORE"
        );
        assert_variables(&query, &[person(1).into_value(), post(1).into_value()]);

        let deleted: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            likes_pairs(deleted),
            vec![(person(1).into_value(), post(1).into_value())]
        );
        let remaining: Vec<Value> = select_value(&db, "SELECT in, out FROM likes").await?;
        assert_eq!(
            likes_pairs(remaining),
            vec![
                (person(1).into_value(), post(2).into_value()),
                (person(2).into_value(), post(2).into_value()),
            ]
        );
        Ok(())
    });
}

#[test]
fn an_edge_table_target_with_a_where_on_in_and_out_deletes_only_the_matching_edge() {
    run(async {
        let db = fresh().await?;
        db.query(LIKES_SEED).await?.check()?;
        let query = Delete::new("likes")
            .condition(
                Expr::field("in")
                    .eq(person(1))
                    .and(Expr::field("out").eq(post(2))),
            )
            .returning(Returning::Before)
            .build()?;
        assert_eq!(
            query.sql(),
            "DELETE likes WHERE `in` = $qb_0 AND `out` = $qb_1 RETURN BEFORE"
        );
        assert_variables(&query, &[person(1).into_value(), post(2).into_value()]);

        let deleted: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            likes_pairs(deleted),
            vec![(person(1).into_value(), post(2).into_value())]
        );
        let remaining: Vec<Value> = select_value(&db, "SELECT in, out FROM likes").await?;
        assert_eq!(
            likes_pairs(remaining),
            vec![
                (person(1).into_value(), post(1).into_value()),
                (person(2).into_value(), post(2).into_value()),
            ]
        );
        Ok(())
    });
}

#[test]
fn return_null_diff_and_fields_on_a_delete_give_null_a_removal_patch_and_none_fields() {
    run(async {
        let db = seeded().await?;
        let null = Delete::new(person(1)).returning(Returning::Null).build()?;
        assert_eq!(null.sql(), "DELETE $qb_0 RETURN NULL");
        assert_variables(&null, &[person(1).into_value()]);
        assert_eq!(rows(execute(&db, null).await?), vec![Value::Null]);

        let diff = Delete::new(person(2)).returning(Returning::Diff).build()?;
        assert_eq!(diff.sql(), "DELETE $qb_0 RETURN DIFF");
        assert_variables(&diff, &[person(2).into_value()]);
        let patches = rows(execute(&db, diff).await?);
        let expected: Value = db
            .query("RETURN [[{ op: 'replace', path: '', value: NONE }]]")
            .await?
            .take(0)?;
        assert_eq!(Value::Array(patches.into_iter().collect()), expected);

        // SurrealDB 4.0.1 reads the fields from the deleted record, so each
        // one is `NONE`, as for `RETURN AFTER`.
        let fields = Delete::new(person(3))
            .returning(Returning::fields([
                Selection::field("name"),
                Selection::field("age").alias("years"),
            ]))
            .build()?;
        assert_eq!(fields.sql(), "DELETE $qb_0 RETURN name, age AS years");
        assert_variables(&fields, &[person(3).into_value()]);
        let returned = rows(execute(&db, fields).await?);
        let expected: Vec<Value> = db
            .query("RETURN [{ name: NONE, years: NONE }]")
            .await?
            .take(0)?;
        assert_eq!(returned, expected);
        assert_eq!(count(&db, "person").await?, 0);
        Ok(())
    });
}

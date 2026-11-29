use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb_extra::query::{
    Expr, Field, QueryError, Returning, Select, Selection, Target, Upsert,
};
use surrealdb_extra::types::{Array, RecordId, SurrealValue, Value, object};

use crate::embedded_db::{
    TestError, assert_variables, count, fetch, fresh, record, run, select_value,
};

fn person(key: i64) -> RecordId {
    RecordId::new("person", key)
}

/// A fresh database holding `person:1` with `n = 1`, `name = "p1"` and
/// `tags = ["a"]`.
async fn seeded() -> Result<Surreal<Db>, TestError> {
    let db = fresh().await?;
    db.query("CREATE person:1 SET n = 1, name = 'p1', tags = ['a']")
        .await?
        .check()?;
    Ok(db)
}

#[test]
fn the_section_6_example_renders_its_exact_sql_and_creates_then_updates_the_record() {
    run(async {
        let db = fresh().await?;
        let upsert = Upsert::new(RecordId::new("person", "tobie"))
            .set("name", "Tobie")
            .set_add("visits", 1)
            .returning(Returning::After)
            .timeout(Duration::from_secs(2));
        let query = upsert.clone().build()?;
        assert_eq!(
            query.sql(),
            "UPSERT $qb_0 SET name = $qb_1, visits += $qb_2 RETURN AFTER TIMEOUT 2s"
        );
        assert_variables(
            &query,
            &[
                RecordId::new("person", "tobie").into_value(),
                "Tobie".into_value(),
                1_i64.into_value(),
            ],
        );
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 1);
        let tobie = "SELECT * OMIT id FROM ONLY person:tobie";
        let created: Value = select_value(&db, tobie).await?;
        assert_eq!(
            created,
            object! { name: "Tobie", visits: 1_i64 }.into_value()
        );
        let _: Vec<Value> = fetch(&db, upsert.build()?).await?;
        let updated: Value = select_value(&db, tobie).await?;
        assert_eq!(
            updated,
            object! { name: "Tobie", visits: 2_i64 }.into_value()
        );
        Ok(())
    });
}

#[test]
fn a_where_that_matches_nothing_creates_one_record() {
    run(async {
        let db = fresh().await?;
        let query = Upsert::new("person")
            .set("a", 1)
            .condition(Expr::field("a").eq(5))
            .build()?;
        assert_eq!(query.sql(), "UPSERT person SET a = $qb_0 WHERE a = $qb_1");
        let _: Vec<Value> = fetch(&db, query).await?;
        let values: Vec<i64> = select_value(&db, "SELECT VALUE a FROM person").await?;
        assert_eq!(values, vec![1]);
        Ok(())
    });
}

#[test]
fn a_where_on_a_record_id_creates_a_missing_record_and_leaves_an_existing_one() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:1 SET a = 2").await?.check()?;
        let upsert = |key| {
            Upsert::new(person(key))
                .set("a", 1)
                .condition(Expr::field("a").eq(5))
                .build()
        };
        let changed: Vec<Value> = fetch(&db, upsert(1)?).await?;
        assert!(changed.is_empty(), "{changed:?}");
        assert_eq!(record(&db, person(1)).await?, object! { a: 2 }.into_value());
        let _: Vec<Value> = fetch(&db, upsert(2)?).await?;
        assert_eq!(record(&db, person(2)).await?, object! { a: 1 }.into_value());
        Ok(())
    });
}

#[test]
fn a_where_that_matches_updates_only_the_matching_records() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:1 SET a = 5; CREATE person:2 SET a = 6")
            .await?
            .check()?;
        let query = Upsert::new("person")
            .set("b", 1)
            .condition(Expr::field("a").eq(5))
            .returning(Returning::value(Expr::field("id")))
            .build()?;
        let changed: Vec<RecordId> = fetch(&db, query).await?;
        assert_eq!(changed, vec![person(1)]);
        let count = count(&db, "person").await?;
        assert_eq!(count, 2);
        Ok(())
    });
}

#[test]
fn only_returns_one_record() {
    run(async {
        let db = fresh().await?;
        let query = Upsert::new(person(1))
            .only()
            .set("name", "One")
            .returning(Returning::value(Expr::field("name")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPSERT ONLY $qb_0 SET name = $qb_1 RETURN VALUE name"
        );
        let name: String = fetch(&db, query).await?;
        assert_eq!(name, "One");
        Ok(())
    });
}

#[test]
fn several_targets_upsert_each_one() {
    run(async {
        let db = seeded().await?;
        let query = Upsert::new([
            Target::from(person(1)),
            Target::from("user-archive"),
            Target::from(person(3)),
        ])
        .set("marked", true)
        .returning(Returning::value(Expr::field("marked")))
        .build()?;
        assert_eq!(
            query.sql(),
            "UPSERT $qb_0, `user-archive`, $qb_1 SET marked = $qb_2 RETURN VALUE marked"
        );
        let marked: Vec<bool> = fetch(&db, query).await?;
        assert_eq!(marked, vec![true, true, true]);
        let people: Vec<RecordId> =
            select_value(&db, "SELECT VALUE id FROM person WHERE marked ORDER BY id").await?;
        assert_eq!(people, vec![person(1), person(3)]);
        let archived: i64 =
            select_value(&db, "count(SELECT * FROM `user-archive` WHERE marked)").await?;
        assert_eq!(archived, 1);
        Ok(())
    });
}

#[test]
fn with_index_and_with_noindex_run() {
    run(async {
        let db = seeded().await?;
        db.query("DEFINE INDEX idx_n ON person FIELDS n")
            .await?
            .check()?;
        let query = Upsert::new("person")
            .with_index(["idx_n"])
            .set("big", true)
            .condition(Expr::field("n").eq(1))
            .returning(Returning::value(Expr::field("id")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPSERT person WITH INDEX idx_n SET big = $qb_0 WHERE n = $qb_1 RETURN VALUE id"
        );
        let changed: Vec<RecordId> = fetch(&db, query).await?;
        assert_eq!(changed, vec![person(1)]);

        let query = Upsert::new("person")
            .with_noindex()
            .set("small", true)
            .condition(Expr::field("n").eq(1))
            .returning(Returning::value(Expr::field("id")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPSERT person WITH NOINDEX SET small = $qb_0 WHERE n = $qb_1 RETURN VALUE id"
        );
        let changed: Vec<RecordId> = fetch(&db, query).await?;
        assert_eq!(changed, vec![person(1)]);
        Ok(())
    });
}

#[test]
fn set_with_all_four_operators_runs_on_an_existing_and_a_new_record() {
    run(async {
        let db = seeded().await?;
        let upsert = |key| {
            Upsert::new(person(key))
                .set("name", "Tobie")
                .set_add("tags", "b")
                .set_subtract("n", 1)
                .set_add_unique("tags", "a")
                .set("nickname", Expr::none())
        };
        let query = upsert(1).build()?;
        assert_eq!(
            query.sql(),
            "UPSERT $qb_0 SET name = $qb_1, tags += $qb_2, n -= $qb_3, tags +?= $qb_4, \
             nickname = NONE"
        );
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { n: 0_i64, name: "Tobie", tags: ["a", "b"] }.into_value()
        );
        let _: Vec<Value> = fetch(&db, upsert(2).build()?).await?;
        assert_eq!(
            record(&db, person(2)).await?,
            object! { n: -1_i64, name: "Tobie", tags: ["b", "a"] }.into_value()
        );
        Ok(())
    });
}

#[test]
fn unset_over_two_calls_runs() {
    run(async {
        let db = seeded().await?;
        let query = Upsert::new(person(1))
            .unset(["tags"])
            .unset(["name"])
            .build()?;
        assert_eq!(query.sql(), "UPSERT $qb_0 UNSET tags, name");
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { n: 1_i64 }.into_value()
        );
        Ok(())
    });
}

#[test]
fn content_replaces_an_existing_record_and_creates_a_new_one() {
    run(async {
        let db = seeded().await?;
        for key in [1, 2] {
            let query = Upsert::new(person(key))
                .content(object! { name: "Tobie" })
                .build()?;
            assert_eq!(query.sql(), "UPSERT $qb_0 CONTENT $qb_1");
            let _: Vec<Value> = fetch(&db, query).await?;
            assert_eq!(
                record(&db, person(key)).await?,
                object! { name: "Tobie" }.into_value()
            );
        }
        Ok(())
    });
}

#[test]
fn merge_keeps_the_other_fields_and_creates_a_new_record() {
    run(async {
        let db = seeded().await?;
        let merge = |key| Upsert::new(person(key)).merge(object! { name: "Tobie" });
        let query = merge(1).build()?;
        assert_eq!(query.sql(), "UPSERT $qb_0 MERGE $qb_1");
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { n: 1_i64, name: "Tobie", tags: ["a"] }.into_value()
        );
        let _: Vec<Value> = fetch(&db, merge(2).build()?).await?;
        assert_eq!(
            record(&db, person(2)).await?,
            object! { name: "Tobie" }.into_value()
        );
        Ok(())
    });
}

#[test]
fn patch_applies_the_operations() {
    run(async {
        let db = seeded().await?;
        let mut operations = Array::new();
        operations.push(object! { op: "replace", path: "/name", value: "Tobie" }.into_value());
        operations.push(object! { op: "remove", path: "/tags" }.into_value());
        let query = Upsert::new(person(1)).patch(operations).build()?;
        assert_eq!(query.sql(), "UPSERT $qb_0 PATCH $qb_1");
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { n: 1_i64, name: "Tobie" }.into_value()
        );
        Ok(())
    });
}

#[test]
fn replace_replaces_an_existing_record_and_creates_a_new_one() {
    run(async {
        let db = seeded().await?;
        for key in [1, 2] {
            let query = Upsert::new(person(key))
                .replace(object! { name: "Tobie" })
                .build()?;
            assert_eq!(query.sql(), "UPSERT $qb_0 REPLACE $qb_1");
            let _: Vec<Value> = fetch(&db, query).await?;
            assert_eq!(
                record(&db, person(key)).await?,
                object! { name: "Tobie" }.into_value()
            );
        }
        Ok(())
    });
}

#[test]
fn each_return_form_runs() {
    run(async {
        let db = seeded().await?;
        let upsert = |returning| Upsert::new(person(1)).set_add("n", 1).returning(returning);
        let query = upsert(Returning::None).build()?;
        assert_eq!(query.sql(), "UPSERT $qb_0 SET n += $qb_1 RETURN NONE");
        let none: Vec<Value> = fetch(&db, query).await?;
        assert!(none.is_empty());
        let null: Vec<Value> = fetch(&db, upsert(Returning::Null).build()?).await?;
        assert_eq!(null, vec![Value::Null]);
        let diff: Vec<Value> = fetch(&db, upsert(Returning::Diff).build()?).await?;
        assert_eq!(diff.len(), 1);
        let before: Vec<Value> = fetch(&db, upsert(Returning::Before).build()?).await?;
        assert_eq!(
            before,
            vec![object! { id: person(1), n: 4_i64, name: "p1", tags: ["a"] }.into_value()]
        );
        let after: Vec<Value> = fetch(&db, upsert(Returning::After).build()?).await?;
        assert_eq!(
            after,
            vec![object! { id: person(1), n: 6_i64, name: "p1", tags: ["a"] }.into_value()]
        );
        let value: Vec<i64> =
            fetch(&db, upsert(Returning::value(Expr::field("n"))).build()?).await?;
        assert_eq!(value, vec![7]);
        let query = upsert(Returning::fields([
            Selection::field("n").alias("count"),
            Selection::field("name"),
        ]))
        .build()?;
        assert_eq!(
            query.sql(),
            "UPSERT $qb_0 SET n += $qb_1 RETURN n AS `count`, name"
        );
        let fields: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            fields,
            vec![object! { count: 8_i64, name: "p1" }.into_value()]
        );
        let before_new: Vec<Value> = fetch(
            &db,
            Upsert::new(person(2))
                .set("n", 1)
                .returning(Returning::Before)
                .build()?,
        )
        .await?;
        assert_eq!(before_new, vec![Value::None]);
        Ok(())
    });
}

#[test]
fn timeout_and_explain_run() {
    run(async {
        let db = fresh().await?;
        let cases = [
            (
                Upsert::new("person")
                    .set("seen", true)
                    .timeout(Duration::from_secs(5)),
                "UPSERT person SET seen = $qb_0 TIMEOUT 5s",
            ),
            (
                Upsert::new("person").set("seen", true).explain(),
                "UPSERT person SET seen = $qb_0 EXPLAIN",
            ),
            (
                Upsert::new("person").set("seen", true).explain_full(),
                "UPSERT person SET seen = $qb_0 EXPLAIN FULL",
            ),
        ];
        for (upsert, expected) in cases {
            let query = upsert.build()?;
            assert_eq!(query.sql(), expected);
            let result: Value = fetch(&db, query).await?;
            assert!(!result.is_none(), "{expected}");
        }
        Ok(())
    });
}

#[test]
fn calls_in_a_shuffled_order_render_in_grammar_order_and_run() {
    run(async {
        let db = seeded().await?;
        db.query("DEFINE INDEX idx_n ON person FIELDS n")
            .await?
            .check()?;
        let query = Upsert::new("person")
            .timeout(Duration::from_secs(1))
            .returning(Returning::value(Expr::field("id")))
            .condition(Expr::field("n").eq(1))
            .with_index(["idx_n"])
            .only()
            .set("name", "Tobie")
            .build()?;
        assert_eq!(
            query.sql(),
            "UPSERT ONLY person WITH INDEX idx_n SET name = $qb_0 WHERE n = $qb_1 \
             RETURN VALUE id TIMEOUT 1s"
        );
        let changed: RecordId = fetch(&db, query).await?;
        assert_eq!(changed, person(1));
        Ok(())
    });
}

#[test]
fn an_upsert_nested_as_a_value_numbers_on_and_runs() {
    run(async {
        let db = fresh().await?;
        let nested = Upsert::new(person(2))
            .set("name", "Two")
            .returning(Returning::value(Expr::field("name")));
        let query = Upsert::new(person(1))
            .set("copied", nested)
            .returning(Returning::value(Expr::field("copied")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPSERT $qb_0 SET copied = (UPSERT $qb_1 SET name = $qb_2 RETURN VALUE name) \
             RETURN VALUE copied"
        );
        assert_variables(
            &query,
            &[
                person(1).into_value(),
                person(2).into_value(),
                "Two".into_value(),
            ],
        );
        let copied: Vec<Vec<String>> = fetch(&db, query).await?;
        assert_eq!(copied, vec![vec!["Two".to_string()]]);
        assert_eq!(
            record(&db, person(2)).await?,
            object! { name: "Two" }.into_value()
        );
        Ok(())
    });
}

#[test]
fn an_upsert_nested_as_a_target_numbers_on_and_runs() {
    run(async {
        let db = fresh().await?;
        let nested = Upsert::new(person(2)).set("name", "Two");
        let query = Upsert::new(Target::from(nested))
            .set("seen", true)
            .build()?;
        assert_eq!(
            query.sql(),
            "UPSERT (UPSERT $qb_0 SET name = $qb_1) SET seen = $qb_2"
        );
        assert_variables(
            &query,
            &[
                person(2).into_value(),
                "Two".into_value(),
                true.into_value(),
            ],
        );
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(2)).await?,
            object! { name: "Two", seen: true }.into_value()
        );
        let query = Select::all()
            .from(Upsert::new(person(3)).set("n", 3))
            .build()?;
        assert_eq!(query.sql(), "SELECT * FROM (UPSERT $qb_0 SET n = $qb_1)");
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 1);
        Ok(())
    });
}

#[test]
fn empty_targets_index_names_and_unset_fields_fail_naming_the_clause() {
    let error = Upsert::new(Vec::<&str>::new()).build().unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyList {
                clause: "upsert",
                ..
            }
        ),
        "{error}"
    );
    let error = Upsert::new("person")
        .with_index(Vec::<String>::new())
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyList {
                clause: "with index",
                ..
            }
        ),
        "{error}"
    );
    let error = Upsert::new("person")
        .unset(Vec::<&str>::new())
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyList {
                clause: "unset",
                ..
            }
        ),
        "{error}"
    );
}

#[test]
fn a_clone_builds_the_same_query() {
    let upsert = Upsert::new(person(1))
        .set("name", "Tobie")
        .condition(Expr::field("age").gt(18))
        .returning(Returning::After);
    assert_eq!(upsert.clone().build().unwrap(), upsert.build().unwrap());
}

#[test]
fn debug_shows_redacted_for_bound_values() {
    let upsert = Upsert::new(RecordId::new("person", "secret_id")).set("password", "secret_value");
    let printed = format!("{upsert:?}");
    assert!(printed.contains("<redacted>"), "{printed}");
    assert!(!printed.contains("secret"), "{printed}");
}

#[test]
fn upsert_is_send_and_sync_in_each_data_state() {
    fn assert_send_sync<T: Send + Sync>(_: &T) {}
    assert_send_sync(&Upsert::new("p"));
    assert_send_sync(&Upsert::new("p").set("a", 1));
    assert_send_sync(&Upsert::new("p").unset(["a"]));
    assert_send_sync(&Upsert::new("p").merge(object! { a: 1_i64 }));
}

#[test]
fn each_document_method_takes_an_expression() {
    run(async {
        let db = seeded().await?;
        let merge = Upsert::new(person(1)).merge(Expr::object([("n", Expr::field("n") + 10)]));
        let query = merge.clone().build()?;
        assert_eq!(query.sql(), "UPSERT $qb_0 MERGE { n: n + $qb_1 }");
        assert_variables(&query, &[person(1).into_value(), 10_i64.into_value()]);
        db.query(query.sql())
            .bind(query.variables().clone())
            .await?
            .check()?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { n: 11_i64, name: "p1", tags: ["a"] }.into_value()
        );

        let content = Upsert::new(person(2)).content(Expr::object([("n", Expr::value(2) * 3)]));
        let query = content.build()?;
        assert_eq!(query.sql(), "UPSERT $qb_0 CONTENT { n: $qb_1 * $qb_2 }");
        db.query(query.sql())
            .bind(query.variables().clone())
            .await?
            .check()?;
        assert_eq!(
            record(&db, person(2)).await?,
            object! { n: 6_i64 }.into_value()
        );

        let replace =
            Upsert::new(person(1)).replace(Expr::object([("name", Expr::field("name") + "!")]));
        let query = replace.build()?;
        assert_eq!(query.sql(), "UPSERT $qb_0 REPLACE { name: name + $qb_1 }");
        db.query(query.sql())
            .bind(query.variables().clone())
            .await?
            .check()?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "p1!" }.into_value()
        );

        let operation = Expr::object([
            ("op", Expr::value("add")),
            ("path", Expr::value("/seen")),
            ("value", Expr::field("name")),
        ]);
        let patch = Upsert::new(person(1)).patch(Expr::array([operation]));
        let query = patch.build()?;
        assert_eq!(
            query.sql(),
            "UPSERT $qb_0 PATCH [{ op: $qb_1, path: $qb_2, value: name }]"
        );
        db.query(query.sql())
            .bind(query.variables().clone())
            .await?
            .check()?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "p1!", seen: "p1!" }.into_value()
        );
        Ok(())
    });
}

#[test]
fn content_with_a_field_replaces_the_record_with_that_field() {
    run(async {
        let db = seeded().await?;
        db.query("UPDATE person:1 SET sub = { n: 5, x: 'y' }")
            .await?
            .check()?;
        let query = Upsert::new(person(1)).content(Field::new("sub")).build()?;
        assert_eq!(query.sql(), "UPSERT $qb_0 CONTENT sub");
        db.query(query.sql())
            .bind(query.variables().clone())
            .await?
            .check()?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { n: 5_i64, x: "y" }.into_value()
        );
        Ok(())
    });
}

use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb_extra::query::{
    BuildOptions, Expr, Field, Group, Insert, InsertInto, QueryError, Returning, Select, Selection,
    TableRef,
};
use surrealdb_extra::types::{Array, Datetime, RecordId, SurrealValue, Table, Value, object};

use crate::embedded_db::{
    TestError, assert_variables, count, fetch, fetch_with, fresh, ids_of, record, run, select_value,
};

fn person(key: i64) -> RecordId {
    RecordId::new("person", key)
}

/// A fresh database holding `person:1` with `name = "old"` and `visits = 1`.
async fn seeded() -> Result<Surreal<Db>, TestError> {
    let db = fresh().await?;
    db.query("CREATE person:1 SET name = 'old', visits = 1")
        .await?
        .check()?;
    Ok(db)
}

#[test]
fn insert_into_needs_no_type_annotation() {
    let into: InsertInto = Insert::into("person");
    let _ = Insert::relation_into(TableRef::param("table"));
    let _ = Insert::without_into();
    let _ = Insert::relation_without_into();
    assert!(format!("{into:?}").starts_with("InsertInto"));
}

#[test]
fn the_first_section_6_example_inserts_then_updates_through_input() {
    run(async {
        let rows = vec![
            object! { id: 1, name: "Tobie" },
            object! { id: 2, name: "Jaime" },
        ];
        let insert = Insert::into("person")
            .value(rows.clone())
            .on_duplicate_set_add("visits", 1)
            .on_duplicate_set("name", Expr::param("input").part("name"))
            .returning(Returning::After);
        let query = insert.clone().build()?;
        assert_eq!(
            query.sql(),
            "INSERT INTO person $qb_0 ON DUPLICATE KEY UPDATE visits += $qb_1, \
             name = $input.name RETURN AFTER"
        );
        assert_variables(&query, &[rows.into_value(), 1.into_value()]);

        let db = fresh().await?;
        let inserted: Vec<Value> = fetch(&db, insert.clone().build()?).await?;
        assert_eq!(
            ids_of(inserted),
            vec![person(1).into_value(), person(2).into_value()]
        );
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "Tobie" }.into_value()
        );

        let db = seeded().await?;
        let _: Vec<Value> = fetch(&db, insert.build()?).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "Tobie", visits: 2 }.into_value()
        );
        assert_eq!(
            record(&db, person(2)).await?,
            object! { name: "Jaime" }.into_value()
        );
        Ok(())
    });
}

#[test]
fn on_duplicate_with_all_four_operators_updates_the_existing_record() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:1 SET name = 'old', visits = 5, score = 10, tags = ['a', 'b']")
            .await?
            .check()?;
        let query = Insert::into("person")
            .value(object! { id: 1, name: "new" })
            .on_duplicate_set("name", Expr::param("input").part("name"))
            .on_duplicate_set_add("visits", 1)
            .on_duplicate_set_subtract("score", 3)
            .on_duplicate_set_add_unique("tags", "b")
            .build()?;
        assert_eq!(
            query.sql(),
            "INSERT INTO person $qb_0 ON DUPLICATE KEY UPDATE name = $input.name, \
             visits += $qb_1, score -= $qb_2, tags +?= $qb_3"
        );
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(ids_of(rows), vec![person(1).into_value()]);
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "new", visits: 6, score: 7, tags: vec!["a", "b"] }.into_value()
        );

        let query = Insert::into("person")
            .value(object! { id: 1 })
            .on_duplicate_set_add_unique("tags", "c")
            .on_duplicate_set_subtract("tags", "a")
            .build()?;
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "new", visits: 6, score: 7, tags: vec!["b", "c"] }.into_value()
        );
        Ok(())
    });
}

#[test]
fn the_second_section_6_example_skips_the_existing_id() {
    run(async {
        let insert = Insert::into("person")
            .fields(["id", "name"])
            .values([Expr::value(1), Expr::value("Tobie")])
            .values([Expr::value(2), Expr::value("Jaime")])
            .ignore();
        let query = insert.clone().build()?;
        assert_eq!(
            query.sql(),
            "INSERT IGNORE INTO person (id, name) VALUES ($qb_0, $qb_1), ($qb_2, $qb_3)"
        );
        assert_variables(
            &query,
            &[
                1.into_value(),
                "Tobie".into_value(),
                2.into_value(),
                "Jaime".into_value(),
            ],
        );
        let db = seeded().await?;
        let inserted: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(ids_of(inserted), vec![person(2).into_value()]);
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "old", visits: 1 }.into_value()
        );
        Ok(())
    });
}

#[test]
fn an_existing_id_fails_without_ignore_or_on_duplicate() {
    run(async {
        let db = seeded().await?;
        let query = Insert::into("person")
            .fields(["id", "name"])
            .values([Expr::value(1), Expr::value("Tobie")])
            .build()?;
        let error = fetch::<Vec<Value>>(&db, query).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Database record `person:1` already exists"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn the_later_of_ignore_and_on_duplicate_wins_on_the_database() {
    run(async {
        let insert = Insert::into("person").value(object! { id: 1, name: "new" });

        let ignored = insert.clone().on_duplicate_set("name", "dup").ignore();
        let query = ignored.build()?;
        assert_eq!(query.sql(), "INSERT IGNORE INTO person $qb_0");
        let db = seeded().await?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert!(rows.is_empty());
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "old", visits: 1 }.into_value()
        );

        let updated = insert.ignore().on_duplicate_set("name", "dup");
        let query = updated.build()?;
        assert_eq!(
            query.sql(),
            "INSERT INTO person $qb_0 ON DUPLICATE KEY UPDATE name = $qb_1"
        );
        let db = seeded().await?;
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "dup", visits: 1 }.into_value()
        );
        Ok(())
    });
}

#[test]
fn the_relation_example_inserts_an_edge() {
    run(async {
        let at = Datetime::from_timestamp(1_700_000_000, 0).unwrap();
        let edge = object! { "in": person(1), "out": RecordId::new("post", 1), "at": at };
        let query = Insert::relation_into("likes").value(edge.clone()).build()?;
        assert_eq!(query.sql(), "INSERT RELATION INTO likes $qb_0");
        assert_variables(&query, &[edge.clone().into_value()]);
        let db = fresh().await?;
        let _: Vec<Value> = fetch(&db, query).await?;
        let edges: Vec<Value> = select_value(&db, "SELECT in, out, at FROM likes").await?;
        assert_eq!(edges, vec![edge.into_value()]);
        Ok(())
    });
}

#[test]
fn relation_with_ignore_skips_an_existing_edge_with_and_without_into() {
    run(async {
        let edge = object! {
            id: RecordId::new("likes", 1),
            "in": person(2),
            "out": RecordId::new("post", 1),
        };
        for (insert, expected) in [
            (
                Insert::relation_into("likes").value(edge.clone()).ignore(),
                "INSERT RELATION IGNORE INTO likes $qb_0",
            ),
            (
                Insert::relation_without_into().value(edge.clone()).ignore(),
                "INSERT RELATION IGNORE $qb_0",
            ),
        ] {
            let query = insert.build()?;
            assert_eq!(query.sql(), expected);
            let db = fresh().await?;
            db.query("INSERT RELATION INTO likes { id: likes:1, in: person:1, out: post:1 }")
                .await?
                .check()?;
            let rows: Vec<Value> = fetch(&db, query).await?;
            assert!(rows.is_empty());
            let from: RecordId = select_value(&db, "SELECT VALUE in FROM ONLY likes:1").await?;
            assert_eq!(from, person(1));
        }

        let query = Insert::relation_without_into().value(edge).build()?;
        assert_eq!(query.sql(), "INSERT RELATION $qb_0");
        let db = fresh().await?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(ids_of(rows), vec![RecordId::new("likes", 1).into_value()]);
        Ok(())
    });
}

#[test]
fn without_into_rows_go_to_the_table_of_their_id() {
    run(async {
        let rows = vec![
            object! { id: person(1) },
            object! { id: RecordId::new("post", 1) },
        ];
        let query = Insert::without_into().value(rows).build()?;
        assert_eq!(query.sql(), "INSERT $qb_0");
        let db = fresh().await?;
        let inserted: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            ids_of(inserted),
            vec![
                person(1).into_value(),
                RecordId::new("post", 1).into_value()
            ]
        );
        assert_eq!(count(&db, "person").await?, 1);
        assert_eq!(count(&db, "post").await?, 1);

        let query = Insert::without_into()
            .fields(["id", "name"])
            .values([Expr::value(person(1)), Expr::value("a")])
            .build()?;
        assert_eq!(query.sql(), "INSERT (id, name) VALUES ($qb_0, $qb_1)");
        let db = fresh().await?;
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "a" }.into_value()
        );
        Ok(())
    });
}

#[test]
fn without_into_a_row_without_a_record_id_fails_at_run_time() {
    run(async {
        let query = Insert::without_into()
            .value(vec![object! { id: 1 }])
            .build()?;
        let db = fresh().await?;
        let error = fetch::<Vec<Value>>(&db, query).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Cannot execute INSERT statement where property 'id' is: 1"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn into_a_parameter_takes_a_string_or_a_type_table() {
    run(async {
        let query = Insert::into(TableRef::param("table"))
            .value(object! { id: 1 })
            .build()?;
        assert_eq!(query.sql(), "INSERT INTO $table $qb_0");
        let db = fresh().await?;
        let rows = fetch_with(&db, query, vec![("table", "person".into_value())]).await?;
        assert_eq!(ids_of(rows), vec![person(1).into_value()]);

        let query = Insert::into(TableRef::param("t"))
            .value(object! { id: 1 })
            .on_duplicate_set_add("visits", 1)
            .build()?;
        assert_eq!(
            query.sql(),
            "INSERT INTO $t $qb_0 ON DUPLICATE KEY UPDATE visits += $qb_1"
        );
        let db = seeded().await?;
        let rows = fetch_with(&db, query, vec![("t", Table::from("person").into_value())]).await?;
        assert_eq!(ids_of(rows), vec![person(1).into_value()]);
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "old", visits: 2 }.into_value()
        );
        Ok(())
    });
}

#[test]
fn the_value_form_takes_an_object_an_array_a_parameter_and_a_subquery() {
    run(async {
        let db = fresh().await?;
        let query = Insert::into("person").value(object! { id: 1 }).build()?;
        assert_eq!(query.sql(), "INSERT INTO person $qb_0");
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(ids_of(rows), vec![person(1).into_value()]);

        let query = Insert::into("person")
            .value(vec![object! { id: 2 }, object! { id: 3 }])
            .build()?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            ids_of(rows),
            vec![person(2).into_value(), person(3).into_value()]
        );

        let query = Insert::into("person")
            .value(Expr::param("people"))
            .build()?;
        assert_eq!(query.sql(), "INSERT INTO person $people");
        let people = vec![object! { id: 4 }].into_value();
        let rows = fetch_with(&db, query, vec![("people", people)]).await?;
        assert_eq!(ids_of(rows), vec![person(4).into_value()]);

        let query = Insert::into("archive")
            .value(
                Select::all()
                    .from("person")
                    .condition(Expr::field("id").gt(person(2))),
            )
            .build()?;
        assert_eq!(
            query.sql(),
            "INSERT INTO archive (SELECT * FROM person WHERE id > $qb_0)"
        );
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            ids_of(rows),
            vec![
                RecordId::new("archive", 3).into_value(),
                RecordId::new("archive", 4).into_value()
            ]
        );
        Ok(())
    });
}

#[test]
fn none_builds_and_fails_at_run_time_and_an_empty_array_inserts_nothing() {
    run(async {
        let db = fresh().await?;
        let query = Insert::into("person").value(Expr::none()).build()?;
        assert_eq!(query.sql(), "INSERT INTO person NONE");
        let error = fetch::<Vec<Value>>(&db, query).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Cannot execute INSERT statement using value: NONE"),
            "{error}"
        );

        db.query("DEFINE TABLE person").await?.check()?;
        let query = Insert::into("person").value(Array::new()).build()?;
        assert_eq!(query.sql(), "INSERT INTO person $qb_0");
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert!(rows.is_empty());
        assert_eq!(count(&db, "person").await?, 0);
        Ok(())
    });
}

#[test]
fn each_return_form_and_timeout_render_and_run() {
    run(async {
        let document = || object! { id: 1, a: 2 };
        let cases = [
            (Returning::None, "RETURN NONE", Vec::<Value>::new()),
            (Returning::Before, "RETURN BEFORE", vec![Value::None]),
            (
                Returning::After,
                "RETURN AFTER",
                vec![object! { id: person(1), a: 2 }.into_value()],
            ),
            (
                Returning::value(Expr::field("a")),
                "RETURN VALUE a",
                vec![2.into_value()],
            ),
            (
                Returning::fields([Selection::field("a")]),
                "RETURN a",
                vec![object! { a: 2 }.into_value()],
            ),
        ];
        for (returning, text, expected) in cases {
            let query = Insert::into("person")
                .value(document())
                .returning(returning)
                .build()?;
            assert_eq!(query.sql(), format!("INSERT INTO person $qb_0 {text}"));
            let db = fresh().await?;
            let rows: Vec<Value> = fetch(&db, query).await?;
            assert_eq!(rows, expected, "{text}");
        }

        let query = Insert::into("person")
            .value(document())
            .returning(Returning::Diff)
            .build()?;
        let db = fresh().await?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 1);

        let query = Insert::into("person")
            .fields(["id"])
            .values([1])
            .on_duplicate_set("n", 1)
            .returning(Returning::After)
            .timeout(Duration::from_secs(5))
            .build()?;
        assert_eq!(
            query.sql(),
            "INSERT INTO person (id) VALUES ($qb_0) ON DUPLICATE KEY UPDATE n = $qb_1 \
             RETURN AFTER TIMEOUT 5s"
        );
        let db = fresh().await?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(ids_of(rows), vec![person(1).into_value()]);
        Ok(())
    });
}

#[test]
fn inlined_values_run() {
    run(async {
        let query = Insert::into("person")
            .fields(["id", "name"])
            .values([Expr::value(1), Expr::value("it's")])
            .build_with(BuildOptions::new().inline_trusted_values())?;
        assert_eq!(
            query.sql(),
            "INSERT INTO person (id, name) VALUES (1, \"it's\")"
        );
        assert!(query.variables().is_empty());
        let db = fresh().await?;
        let _: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            record(&db, person(1)).await?,
            object! { name: "it's" }.into_value()
        );
        Ok(())
    });
}

#[test]
fn a_nested_insert_renders_in_parentheses_numbered_on_and_runs() {
    run(async {
        let insert = Insert::into("person").value(object! { id: 1, n: 5 });
        let query = Select::all()
            .from(insert)
            .condition(Expr::field("n").gt(1))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT * FROM (INSERT INTO person $qb_0) WHERE n > $qb_1"
        );
        assert_variables(
            &query,
            &[object! { id: 1, n: 5 }.into_value(), 1.into_value()],
        );
        let db = fresh().await?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(ids_of(rows), vec![person(1).into_value()]);
        assert_eq!(count(&db, "person").await?, 1);
        Ok(())
    });
}

#[test]
fn each_error_names_its_input() {
    let error = Insert::into("t")
        .fields(["a", "b"])
        .values([1, 2])
        .values([1, 2, 3])
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::RowLength {
                expected: 2,
                found: 3,
                row: 1,
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(error.to_string(), "expected 2 values in row 1, found 3");

    let error = Insert::into("t")
        .fields(Vec::<Field>::new())
        .values([1])
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyList {
                clause: "fields",
                ..
            }
        ),
        "{error}"
    );

    let error = Insert::into("t")
        .fields(["a"])
        .values(Vec::<Expr>::new())
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyList {
                clause: "values",
                ..
            }
        ),
        "{error}"
    );

    for table in [TableRef::from(""), TableRef::param("")] {
        let error = Insert::into(table).value(1).build().unwrap_err();
        assert!(
            matches!(
                error,
                QueryError::EmptyName {
                    clause: "insert",
                    ..
                }
            ),
            "{error}"
        );
    }

    let error = Insert::into("t")
        .value(1)
        .on_duplicate_set("", 1)
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyName {
                clause: "on duplicate key update",
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "empty field path in `on duplicate key update`"
    );
}

#[test]
fn every_builder_state_clones_and_prints_without_values() {
    let into = Insert::into("person");
    let fields = into.clone().fields(["name"]);
    let rows = fields.clone().values(["secret"]);
    let value = into.clone().value("secret");
    for printed in [
        format!("{into:?}"),
        format!("{fields:?}"),
        format!("{:?}", rows.clone()),
        format!("{:?}", value.clone()),
    ] {
        assert!(!printed.contains("secret"), "{printed}");
    }
    assert_eq!(
        rows.build().unwrap().sql(),
        "INSERT INTO person (name) VALUES ($qb_0)"
    );
    assert_eq!(value.build().unwrap().sql(), "INSERT INTO person $qb_0");
}

#[test]
fn a_grouped_subquery_source_adds_each_row_through_input_on_duplicate() {
    run(async {
        let totals = Select::fields([
            Selection::expr(Expr::field("day")).alias("id"),
            Selection::expr(Expr::function("math::sum", [Expr::field("amount")])).alias("total"),
        ])
        .from("sale")
        .group(Group::by(["day"]));
        let query = Insert::into("daily_total")
            .value(totals)
            .on_duplicate_set_add("total", Expr::param("input").part("total"))
            .returning(Returning::After)
            .build()?;
        assert_eq!(
            query.sql(),
            "INSERT INTO daily_total (SELECT day AS id, math::sum(amount) AS total FROM sale \
             GROUP BY day) ON DUPLICATE KEY UPDATE total += $input.total RETURN AFTER"
        );
        assert_variables(&query, &[]);
        let db = fresh().await?;
        db.query(
            "CREATE sale:1 SET day = 'd1', amount = 2; CREATE sale:2 SET day = 'd1', amount = 3; \
             CREATE sale:3 SET day = 'd2', amount = 4; CREATE daily_total:d1 SET total = 100;",
        )
        .await?
        .check()?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        let day = |key: &str| RecordId::new("daily_total", key);
        assert_eq!(
            rows,
            vec![
                object! { id: day("d1"), total: 105 }.into_value(),
                object! { id: day("d2"), total: 4 }.into_value(),
            ]
        );
        assert_eq!(count(&db, "daily_total").await?, 2);
        Ok(())
    });
}

#[test]
fn relation_in_the_fields_and_values_form_inserts_each_edge() {
    run(async {
        let post = RecordId::new("post", 1);
        let query = Insert::relation_into("likes")
            .fields(["in", "out", "at"])
            .values([
                Expr::value(person(1)),
                Expr::value(post.clone()),
                Expr::value(1),
            ])
            .values([
                Expr::value(person(2)),
                Expr::value(post.clone()),
                Expr::value(2),
            ])
            .build()?;
        assert_eq!(
            query.sql(),
            "INSERT RELATION INTO likes (`in`, `out`, `at`) VALUES ($qb_0, $qb_1, $qb_2), \
             ($qb_3, $qb_4, $qb_5)"
        );
        assert_variables(
            &query,
            &[
                person(1).into_value(),
                post.clone().into_value(),
                1.into_value(),
                person(2).into_value(),
                post.clone().into_value(),
                2.into_value(),
            ],
        );
        let db = fresh().await?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 2);
        let edges: Vec<Value> =
            select_value(&db, "SELECT in, out, at FROM likes ORDER BY in").await?;
        assert_eq!(
            edges,
            vec![
                object! { "in": person(1), "out": post.clone(), "at": 1 }.into_value(),
                object! { "in": person(2), "out": post, "at": 2 }.into_value(),
            ]
        );
        Ok(())
    });
}

#[test]
fn relation_with_on_duplicate_increments_the_existing_edge() {
    run(async {
        let edge = object! {
            id: RecordId::new("likes", 1),
            "in": person(1),
            "out": RecordId::new("post", 1),
        };
        let query = Insert::relation_into("likes")
            .value(edge.clone())
            .on_duplicate_set_add("count", 1)
            .returning(Returning::value(Expr::field("count")))
            .build()?;
        assert_eq!(
            query.sql(),
            "INSERT RELATION INTO likes $qb_0 ON DUPLICATE KEY UPDATE `count` += $qb_1 \
             RETURN VALUE `count`"
        );
        assert_variables(&query, &[edge.into_value(), 1.into_value()]);
        let db = fresh().await?;
        db.query("INSERT RELATION INTO likes { id: likes:1, in: person:1, out: post:1, count: 1 }")
            .await?
            .check()?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows, vec![2.into_value()]);
        assert_eq!(count(&db, "likes").await?, 1);
        let ends: Vec<Value> = select_value(&db, "SELECT in, out FROM likes").await?;
        assert_eq!(
            ends,
            vec![object! { "in": person(1), "out": RecordId::new("post", 1) }.into_value()]
        );
        Ok(())
    });
}

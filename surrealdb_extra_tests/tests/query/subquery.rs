use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Create, Delete, Expr, Order, Query, QueryError, Return, Select, Selection, Update,
};

use crate::embedded_db::{TestResult, run};

/// Persons `a`, `b`, `c` (ages 10, 20, 30; `test` 1, 2, 3) and `test`
/// records holding 1 and 3.
async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("t").use_db("t").await?;
    db.query(
        "DEFINE TABLE person; DEFINE TABLE test; DEFINE TABLE log;
         CREATE person:1 SET name = 'a', age = 10, test = 1;
         CREATE person:2 SET name = 'b', age = 20, test = 2;
         CREATE person:3 SET name = 'c', age = 30, test = 3;
         CREATE test:1 SET test = 1;
         CREATE test:3 SET test = 3;",
    )
    .await?
    .check()?;
    Ok(db)
}

async fn fetch<T: SurrealValue>(db: &Surreal<Db>, query: Query) -> Result<T, TestError> {
    let (sql, variables) = query.into_parts();
    let value: Value = db.query(sql).bind(variables).await?.check()?.take(0)?;
    Ok(T::from_value(value)?)
}

type TestError = Box<dyn std::error::Error + Send + Sync>;

fn person(id: i64) -> RecordId {
    RecordId::new("person", id)
}

fn assert_variables(query: &Query, expected: &[Value]) {
    assert_eq!(query.variables().len(), expected.len(), "{}", query.sql());
    for (number, value) in expected.iter().enumerate() {
        assert_eq!(
            query.variables().get(&format!("qb_{number}")),
            Some(value),
            "qb_{number} in {}",
            query.sql()
        );
    }
}

fn int(value: i64) -> Value {
    value.into_value()
}

fn ids_of(rows: Vec<Value>) -> Vec<Value> {
    rows.into_iter()
        .map(|row| match row {
            Value::Object(object) => object.get("id").cloned().unwrap_or(Value::None),
            other => other,
        })
        .collect()
}

#[test]
fn the_section_six_in_example_renders_exactly_and_runs() {
    run(async {
        let db = seeded().await?;
        let query = Select::all()
            .from("person")
            .condition(Expr::field("test").is_in(Select::value(Expr::field("test")).from("test")))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT * FROM person WHERE test IN (SELECT VALUE test FROM test)"
        );
        assert!(query.variables().is_empty());
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            ids_of(rows),
            vec![person(1).into_value(), person(3).into_value()]
        );
        Ok(())
    });
}

#[test]
fn the_section_six_function_argument_example_renders_exactly_and_runs() {
    run(async {
        let db = seeded().await?;
        let query = Select::fields([Selection::expr(Expr::function(
            "count",
            [Select::value(Expr::field("test")).from("test")],
        ))
        .alias("n")])
        .from_only(person(1))
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT count((SELECT VALUE test FROM test)) AS n FROM ONLY $qb_0"
        );
        assert_variables(&query, &[person(1).into_value()]);
        let row: Value = fetch(&db, query).await?;
        let Value::Object(row) = row else {
            panic!("expected one object, got {row:?}");
        };
        assert_eq!(row.get("n"), Some(&int(2)));
        Ok(())
    });
}

#[test]
fn not_in_and_the_inside_operators_take_a_subquery() {
    run(async {
        let db = seeded().await?;
        let tests = || Select::value(Expr::field("test")).from("test");
        let cases: [(Expr, &str, Vec<&str>); 4] = [
            (
                Expr::field("test").not_in(tests()),
                "test NOT IN (SELECT VALUE test FROM test)",
                vec!["b"],
            ),
            (
                Expr::value(vec![1_i64]).all_inside(tests()),
                "$qb_0 ALLINSIDE (SELECT VALUE test FROM test)",
                vec!["a", "b", "c"],
            ),
            (
                Expr::value(vec![2_i64]).any_inside(tests()),
                "$qb_0 ANYINSIDE (SELECT VALUE test FROM test)",
                vec![],
            ),
            (
                Expr::value(vec![2_i64]).none_inside(tests()),
                "$qb_0 NONEINSIDE (SELECT VALUE test FROM test)",
                vec!["a", "b", "c"],
            ),
        ];
        for (condition, text, expected) in cases {
            let query = Select::value(Expr::field("name"))
                .from("person")
                .condition(condition)
                .build()?;
            assert_eq!(
                query.sql(),
                format!("SELECT VALUE name FROM person WHERE {text}")
            );
            let names: Vec<String> = fetch(&db, query).await?;
            assert_eq!(names, expected, "{text}");
        }
        Ok(())
    });
}

#[test]
fn a_subquery_as_a_condition_operand_numbers_on_from_the_outer_values() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Expr::field("name"))
            .from("person")
            .condition(
                Expr::field("age").gt(5).and(
                    Expr::field("test").is_in(
                        Select::value(Expr::field("test"))
                            .from("test")
                            .condition(Expr::field("test").gt(2)),
                    ),
                ),
            )
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM person WHERE age > $qb_0 AND \
             test IN (SELECT VALUE test FROM test WHERE test > $qb_1)"
        );
        assert_variables(&query, &[int(5), int(2)]);
        let names: Vec<String> = fetch(&db, query).await?;
        assert_eq!(names, vec!["c"]);
        Ok(())
    });
}

#[test]
fn a_subquery_as_a_function_argument_runs() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Expr::function(
            "array::len",
            [Select::value(Expr::field("id"))
                .from("person")
                .condition(Expr::field("age").gte(20))],
        ))
        .from_only(person(1))
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE array::len((SELECT VALUE id FROM person WHERE age >= $qb_0)) \
             FROM ONLY $qb_1"
        );
        assert_variables(&query, &[int(20), person(1).into_value()]);
        let length: i64 = fetch(&db, query).await?;
        assert_eq!(length, 2);
        Ok(())
    });
}

#[test]
fn a_subquery_as_a_selection_runs_for_each_row() {
    run(async {
        let db = seeded().await?;
        let query = Select::fields([
            Selection::field("name"),
            Selection::expr(
                Select::value(Expr::field("test"))
                    .from("test")
                    .condition(Expr::field("test").gte(2)),
            )
            .alias("tests"),
        ])
        .from([person(1), person(2)])
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name, (SELECT VALUE test FROM test WHERE test >= $qb_0) AS tests \
             FROM $qb_1, $qb_2"
        );
        assert_variables(
            &query,
            &[int(2), person(1).into_value(), person(2).into_value()],
        );
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 2);
        for row in rows {
            let Value::Object(row) = row else {
                panic!("expected an object, got {row:?}");
            };
            assert_eq!(row.get("tests"), Some(&vec![3_i64].into_value()));
        }
        Ok(())
    });
}

#[test]
fn a_subquery_as_a_create_set_value_stores_its_result() {
    run(async {
        let db = seeded().await?;
        let query = Create::new("log")
            .set(
                "names",
                Select::value(Expr::field("name"))
                    .from("person")
                    .condition(Expr::field("age").gt(15)),
            )
            .set("kind", "older")
            .returning(Return::value(Expr::field("names")))
            .build()?;
        assert_eq!(
            query.sql(),
            "CREATE log SET names = (SELECT VALUE name FROM person WHERE age > $qb_0), \
             kind = $qb_1 RETURN VALUE names"
        );
        assert_variables(&query, &[int(15), "older".into_value()]);
        let names: Vec<Vec<String>> = fetch(&db, query).await?;
        assert_eq!(names, vec![vec!["b".to_string(), "c".to_string()]]);
        Ok(())
    });
}

#[test]
fn a_subquery_as_an_update_set_value_stores_its_result() {
    run(async {
        let db = seeded().await?;
        let query = Update::new(person(1))
            .set(
                "older",
                Select::value(Expr::field("name"))
                    .from("person")
                    .condition(Expr::field("age").gt(15)),
            )
            .returning(Return::value(Expr::field("older")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE $qb_0 SET older = (SELECT VALUE name FROM person WHERE age > $qb_1) \
             RETURN VALUE older"
        );
        assert_variables(&query, &[person(1).into_value(), int(15)]);
        let older: Vec<Vec<String>> = fetch(&db, query).await?;
        assert_eq!(older, vec![vec!["b".to_string(), "c".to_string()]]);
        Ok(())
    });
}

#[test]
fn a_subquery_as_a_target_of_each_statement_runs() {
    run(async {
        let db = seeded().await?;
        let adults = || {
            Select::value(Expr::field("id"))
                .from("person")
                .condition(Expr::field("age").gte(20))
        };

        let query = Select::value(Expr::field("name"))
            .from(adults())
            .condition(Expr::field("test").ne(3))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM (SELECT VALUE id FROM person WHERE age >= $qb_0) \
             WHERE test != $qb_1"
        );
        assert_variables(&query, &[int(20), int(3)]);
        let names: Vec<String> = fetch(&db, query).await?;
        assert_eq!(names, vec!["b"]);

        let query = Update::new(adults())
            .set("adult", true)
            .returning(Return::value(Expr::field("name")))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE (SELECT VALUE id FROM person WHERE age >= $qb_0) SET adult = $qb_1 \
             RETURN VALUE name"
        );
        assert_variables(&query, &[int(20), true.into_value()]);
        let names: Vec<String> = fetch(&db, query).await?;
        assert_eq!(names, vec!["b", "c"]);

        let query = Delete::new(adults()).build()?;
        assert_eq!(
            query.sql(),
            "DELETE (SELECT VALUE id FROM person WHERE age >= $qb_0)"
        );
        assert_variables(&query, &[int(20)]);
        let _: Value = fetch(&db, query).await?;
        let remaining: Vec<RecordId> = db.query("SELECT VALUE id FROM person").await?.take(0)?;
        assert_eq!(remaining, vec![person(1)]);
        Ok(())
    });
}

#[test]
fn create_update_and_delete_nest_as_values() {
    run(async {
        let db = seeded().await?;
        let query = Update::new(person(1))
            .set(
                "log",
                Expr::subquery(
                    Create::new("log")
                        .only()
                        .set(
                            "author",
                            Select::value(Expr::field("name")).from_only(person(2)),
                        )
                        .returning(Return::value(Expr::field("author"))),
                ),
            )
            .set(
                "renamed",
                Expr::subquery(
                    Update::new(person(3))
                        .set("name", "z")
                        .returning(Return::value(Expr::field("name"))),
                ),
            )
            .set(
                "removed",
                Expr::function(
                    "array::len",
                    [Expr::subquery(
                        Delete::new("test")
                            .condition(Expr::field("test").eq(1))
                            .returning(Return::Before),
                    )],
                ),
            )
            .returning(Return::fields([
                Selection::field("log"),
                Selection::field("renamed"),
                Selection::field("removed"),
            ]))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE $qb_0 SET \
             log = (CREATE ONLY log SET author = (SELECT VALUE name FROM ONLY $qb_1) \
             RETURN VALUE author), \
             renamed = (UPDATE $qb_2 SET name = $qb_3 RETURN VALUE name), \
             removed = array::len((DELETE test WHERE test = $qb_4 RETURN BEFORE)) \
             RETURN log, renamed, removed"
        );
        assert_variables(
            &query,
            &[
                person(1).into_value(),
                person(2).into_value(),
                person(3).into_value(),
                "z".into_value(),
                int(1),
            ],
        );
        let rows: Vec<Value> = fetch(&db, query).await?;
        let [Value::Object(row)] = rows.as_slice() else {
            panic!("expected one object, got {rows:?}");
        };
        assert_eq!(row.get("log"), Some(&"b".into_value()));
        assert_eq!(row.get("renamed"), Some(&vec!["z"].into_value()));
        assert_eq!(row.get("removed"), Some(&int(1)));
        let tests: Vec<i64> = db.query("SELECT VALUE test FROM test").await?.take(0)?;
        assert_eq!(tests, vec![3]);
        Ok(())
    });
}

#[test]
fn subqueries_three_levels_deep_in_several_clauses_share_one_numbering() {
    run(async {
        let db = seeded().await?;
        let counted = Select::value(Expr::field("id"))
            .from(
                Select::all()
                    .from("test")
                    .condition(Expr::field("test").gt(0)),
            )
            .condition(Expr::field("test").lt(10));
        let tests = Select::value(Expr::field("test")).from("test").condition(
            Expr::field("id").is_in(
                Select::value(Expr::field("id"))
                    .from("test")
                    .condition(Expr::field("test").ne(2)),
            ),
        );
        let query = Select::fields([
            Selection::field("name"),
            Selection::expr(Expr::value(100) + Expr::function("count", [counted])).alias("n"),
        ])
        .from(
            Select::all()
                .from("person")
                .condition(Expr::field("age").gt(5)),
        )
        .condition(Expr::field("test").is_in(tests))
        .order(Order::by("name"))
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name, $qb_0 + count((SELECT VALUE id FROM \
             (SELECT * FROM test WHERE test > $qb_1) WHERE test < $qb_2)) AS n \
             FROM (SELECT * FROM person WHERE age > $qb_3) \
             WHERE test IN (SELECT VALUE test FROM test WHERE id IN \
             (SELECT VALUE id FROM test WHERE test != $qb_4)) ORDER BY name"
        );
        assert_variables(&query, &[int(100), int(0), int(10), int(5), int(2)]);
        let rows: Vec<Value> = fetch(&db, query).await?;
        let summary: Vec<(Option<Value>, Option<Value>)> = rows
            .into_iter()
            .map(|row| match row {
                Value::Object(object) => (object.get("name").cloned(), object.get("n").cloned()),
                other => (Some(other), None),
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (Some("a".into_value()), Some(int(102))),
                (Some("c".into_value()), Some(int(102))),
            ]
        );
        Ok(())
    });
}

#[test]
fn a_build_error_inside_a_subquery_is_the_outer_build_error() {
    let inner = Select::fields([Selection::field("a").alias("")]).from("test");
    let error = Select::all()
        .from("person")
        .condition(Expr::field("test").is_in(inner))
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyAlias {
                clause: "fields",
                ..
            }
        ),
        "{error:?}"
    );

    let error = Update::new(person(1))
        .set(
            "log",
            Create::new("log").set("x", Select::all().from(Vec::<&str>::new())),
        )
        .build()
        .unwrap_err();
    assert!(
        matches!(error, QueryError::EmptyList { clause: "from", .. }),
        "{error:?}"
    );

    let error = Delete::new(Select::value(Expr::field("a..b")).from("test"))
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyName {
                kind: "field path",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn expr_subquery_accepts_the_four_builders() -> TestResult {
    let select = Expr::subquery(Select::value(Expr::field("a")).from("t"));
    let create = Expr::subquery(Create::new("t"));
    let update = Expr::subquery(Update::new("t").set("a", Expr::inline(1)));
    let delete = Expr::subquery(Delete::new("t"));
    let query = Select::value(Expr::function("f", [select, create, update, delete]))
        .from("t")
        .build()?;
    assert_eq!(
        query.sql(),
        "SELECT VALUE f((SELECT VALUE a FROM t), (CREATE t), (UPDATE t SET a = 1), (DELETE t)) \
         FROM t"
    );
    Ok(())
}

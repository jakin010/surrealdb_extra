use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{RecordId, SurrealValue, Table, Value};
use surrealdb_extra::query::{
    Batch, Block, Create, Expr, Field, GraphStep, If, Order, Query, QueryError, Select, Selection,
};

use crate::embedded_db::{TestError, fetch, fresh, run, select_value};

/// One record `p:1` with fields of each kind, a full-text index on its
/// `text`, and `person:1->likes:1->person:2`.
async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "DEFINE ANALYZER simple TOKENIZERS blank FILTERS lowercase;
         DEFINE INDEX p_text ON p FIELDS text FULLTEXT ANALYZER simple BM25;
         CREATE p:1 SET n = 5, tags = ['a', 'b'], text = 'hello world', obj = { x: 1 },
             flag = true, nul = NULL;
         CREATE person:1, person:2;
         RELATE person:1->likes:1->person:2;",
    )
    .await?
    .check()?;
    Ok(db)
}

async fn execute(db: &Surreal<Db>, query: Query) -> Result<Value, surrealdb::Error> {
    let (sql, variables) = query.into_parts();
    db.query(sql).bind(variables).await?.check()?.take(0)
}

/// Runs `SELECT VALUE <expr> FROM p` on the seeded record, checks the text,
/// and returns the one value.
async fn value_of(db: &Surreal<Db>, expr: Expr, text: &str) -> Result<Value, TestError> {
    let query = Select::value(expr).from("p").build()?;
    assert_eq!(query.sql(), format!("SELECT VALUE {text} FROM p"));
    let mut values: Vec<Value> = fetch(db, query).await?;
    assert_eq!(values.len(), 1, "{text}");
    Ok(values.remove(0))
}

fn int(value: i64) -> Value {
    value.into_value()
}

fn text(value: &str) -> Value {
    value.into_value()
}

fn person(id: i64) -> RecordId {
    RecordId::new("person", id)
}

fn object_field(row: &Value, name: &str) -> Value {
    match row {
        Value::Object(object) => object.get(name).cloned().unwrap_or(Value::None),
        other => panic!("expected an object, got {other:?}"),
    }
}

// AC-4

#[test]
fn values_number_in_text_order_and_run() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Expr::value(10) - Expr::value(4) - Expr::value(1))
            .from("p")
            .condition(
                Expr::field("n")
                    .gt(Expr::value(2))
                    .and(Expr::field("flag").eq(true)),
            )
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE $qb_0 - $qb_1 - $qb_2 FROM p WHERE n > $qb_3 AND flag = $qb_4"
        );
        let expected = [int(10), int(4), int(1), int(2), true.into_value()];
        assert_eq!(query.variables().len(), expected.len());
        for (number, value) in expected.iter().enumerate() {
            assert_eq!(query.variables().get(&format!("qb_{number}")), Some(value));
        }
        let values: Vec<i64> = fetch(&db, query).await?;
        assert_eq!(values, vec![5]);
        Ok(())
    });
}

#[test]
fn inlined_values_are_text_and_read_back_the_same() {
    run(async {
        let db = seeded().await?;
        let tricky = "it's a \"quoted\" \\ path\nnext line";
        let cases: [(Value, &str); 7] = [
            (int(18), "18"),
            (1.5_f64.into_value(), "1.5f"),
            (true.into_value(), "true"),
            (text("plain"), "'plain'"),
            (text("it's"), "\"it's\""),
            (
                text(tricky),
                "\"it's a \\\"quoted\\\" \\\\ path\\nnext line\"",
            ),
            (vec![1_i64, 2].into_value(), "[1, 2]"),
        ];
        for (value, rendered) in cases {
            let query = Select::value(Expr::inline(value.clone()))
                .from("p")
                .build()?;
            assert!(query.variables().is_empty(), "{}", query.sql());
            assert_eq!(query.sql(), format!("SELECT VALUE {rendered} FROM p"));
            let values: Vec<Value> = fetch(&db, query).await?;
            assert_eq!(values, vec![value], "{rendered}");
        }
        Ok(())
    });
}

#[test]
fn an_inlined_table_is_a_table_not_a_field() {
    run(async {
        let db = seeded().await?;
        let table = Table::from("person");
        let query = Select::value(Expr::inline(table.clone()))
            .from("p")
            .build()?;
        assert!(query.variables().is_empty(), "{}", query.sql());
        assert_eq!(query.sql(), "SELECT VALUE type::table('person') FROM p");
        let values: Vec<Value> = fetch(&db, query).await?;
        assert!(!values.is_empty());
        assert!(
            values
                .iter()
                .all(|value| *value == table.clone().into_value())
        );
        Ok(())
    });
}

#[test]
fn none_and_null_from_each_source_render_as_keywords_and_run() {
    run(async {
        let db = seeded().await?;
        let cases: [(Expr, &str); 8] = [
            (Expr::none(), "NONE"),
            (Expr::null(), "NULL"),
            (Expr::value(Value::None), "NONE"),
            (Expr::value(Value::Null), "NULL"),
            (Expr::value(None::<i64>), "NONE"),
            (Expr::inline(Value::None), "NONE"),
            (Expr::inline(Value::Null), "NULL"),
            (Expr::inline(None::<String>), "NONE"),
        ];
        for (expr, keyword) in cases {
            let value = value_of(&db, expr, keyword).await?;
            let expected = if keyword == "NONE" {
                Value::None
            } else {
                Value::Null
            };
            assert_eq!(value, expected, "{keyword}");
        }

        let query = Create::new("q")
            .set("absent", None::<i64>)
            .set("empty", Value::Null)
            .build()?;
        assert_eq!(query.sql(), "CREATE q SET absent = NONE, empty = NULL");
        assert!(query.variables().is_empty());
        execute(&db, query).await?;
        let query = Select::value(Expr::field("id"))
            .from("q")
            .condition(
                Expr::field("absent")
                    .is_none()
                    .and(Expr::field("empty").is_null()),
            )
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE id FROM q WHERE absent IS NONE AND empty IS NULL"
        );
        let ids: Vec<RecordId> = fetch(&db, query).await?;
        assert_eq!(ids.len(), 1);
        let query = Select::value(Expr::field("id"))
            .from("q")
            .condition(Expr::field("empty").is_none())
            .build()?;
        let ids: Vec<RecordId> = fetch(&db, query).await?;
        assert!(ids.is_empty(), "a NULL field doesn't match IS NONE");
        Ok(())
    });
}

#[test]
fn limit_start_and_timeout_are_text_and_run() {
    run(async {
        let db = seeded().await?;
        db.query("CREATE p:2 SET n = 6; CREATE p:3 SET n = 7;")
            .await?
            .check()?;
        let query = Select::value(Expr::field("n"))
            .from("p")
            .order(Order::by("n"))
            .limit(2)
            .start(1)
            .timeout(Duration::from_secs(1))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE n FROM p ORDER BY n LIMIT 2 START 1 TIMEOUT 1s"
        );
        assert!(query.variables().is_empty());
        let values: Vec<i64> = fetch(&db, query).await?;
        assert_eq!(values, vec![6, 7]);
        Ok(())
    });
}

// AC-5

#[test]
fn a_keyword_field_runs_in_backticks_and_fails_to_parse_bare() {
    run(async {
        let db = seeded().await?;
        db.query("CREATE p:2 SET `value` = 'v'").await?.check()?;
        let query = Select::fields([Selection::field("value")])
            .from("p")
            .condition(Expr::field("value").is_not_none())
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT `value` FROM p WHERE `value` IS NOT NONE"
        );
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(object_field(&rows[0], "value"), text("v"));

        let bare = db.query("SELECT value FROM p").await;
        let failed = match bare {
            Err(_) => true,
            Ok(mut response) => response.take::<Value>(0).is_err(),
        };
        assert!(failed, "bare `value` should not parse");
        Ok(())
    });
}

#[test]
fn special_names_render_in_backticks_and_find_the_same_field() {
    run(async {
        let db = seeded().await?;
        let names: [(&str, &str); 9] = [
            ("NaN", "`NaN`"),
            ("Infinity", "`Infinity`"),
            ("select", "`select`"),
            ("a b", "`a b`"),
            ("a-b", "`a-b`"),
            ("a`b", "`a\\`b`"),
            ("a\\b", "`a\\\\b`"),
            ("ñame", "`ñame`"),
            ("1st", "`1st`"),
        ];
        let mut create = Create::new("names").set(names[0].0, 0_i64);
        for (number, (name, _)) in names.iter().enumerate().skip(1) {
            create = create.set(*name, number as i64);
        }
        let query = create.build()?;
        let assignments: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(number, (_, rendered))| format!("{rendered} = $qb_{number}"))
            .collect();
        assert_eq!(
            query.sql(),
            format!("CREATE names SET {}", assignments.join(", "))
        );
        execute(&db, query).await?;

        for (number, (name, rendered)) in names.iter().enumerate() {
            let query = Select::value(Expr::field(*name)).from("names").build()?;
            assert_eq!(query.sql(), format!("SELECT VALUE {rendered} FROM names"));
            let values: Vec<i64> = fetch(&db, query).await?;
            assert_eq!(values, vec![number as i64], "{name}");
        }
        Ok(())
    });
}

#[test]
fn a_table_with_a_colon_is_a_table_not_a_record() {
    run(async {
        let db = seeded().await?;
        let query = Create::new("person:tobie").set("n", 1_i64).build()?;
        assert_eq!(query.sql(), "CREATE `person:tobie` SET n = $qb_0");
        execute(&db, query).await?;
        let query = Select::value(Expr::function("record::tb", [Expr::field("id")]))
            .from("person:tobie")
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE record::tb(id) FROM `person:tobie`"
        );
        let tables: Vec<String> = fetch(&db, query).await?;
        assert_eq!(tables, vec!["person:tobie"]);
        Ok(())
    });
}

#[test]
fn a_bracket_name_is_one_field_and_a_dotted_part_is_one_part() {
    run(async {
        let db = seeded().await?;
        let query = Create::new("odd")
            .set("tags", vec![1_i64, 2])
            .set(Field::new("tags[0]"), 9_i64)
            .set(Field::from_parts(["a.b", "c"]), 3_i64)
            .build()?;
        assert_eq!(
            query.sql(),
            "CREATE odd SET tags = $qb_0, `tags[0]` = $qb_1, `a.b`.c = $qb_2"
        );
        execute(&db, query).await?;

        let query = Select::fields([
            Selection::field(Field::new("tags[0]")).alias("named"),
            Selection::field(Field::new("tags").index(0)).alias("first"),
            Selection::field(Field::from_parts(["a.b", "c"])).alias("dotted"),
        ])
        .from("odd")
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT `tags[0]` AS named, tags[0] AS first, `a.b`.c AS dotted FROM odd"
        );
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(object_field(&rows[0], "named"), int(9));
        assert_eq!(object_field(&rows[0], "first"), int(1));
        assert_eq!(object_field(&rows[0], "dotted"), int(3));
        Ok(())
    });
}

#[test]
fn a_keyword_parameter_name_stays_bare_and_binds() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Expr::param("limit") + Expr::param("value"))
            .from("p")
            .build()?;
        assert_eq!(query.sql(), "SELECT VALUE $limit + $value FROM p");
        let (sql, variables) = query.into_parts();
        let values: Vec<i64> = db
            .query(sql)
            .bind(variables)
            .bind(("limit", 3_i64))
            .bind(("value", 4_i64))
            .await?
            .check()?
            .take(0)?;
        assert_eq!(values, vec![7]);
        Ok(())
    });
}

/// The keyword list of the writer, read from its source so the test follows
/// any change to it.
fn keywords() -> Vec<&'static str> {
    let source = include_str!("../../../surrealdb_extra/src/query/sql_writer.rs");
    let start = source
        .find("const KEYWORDS: &[&str] = &[")
        .expect("the writer's source has the keyword list");
    let list = &source[start..];
    let end = list.find("];").expect("the keyword list ends");
    list[..end]
        .lines()
        .skip(1)
        .filter_map(|line| line.trim().strip_prefix('"')?.strip_suffix("\","))
        .collect()
}

#[test]
fn every_listed_keyword_runs_as_a_field_in_upper_and_lower_case() {
    run(async {
        let db = seeded().await?;
        let keywords = keywords();
        assert!(keywords.len() > 250, "found {} keywords", keywords.len());
        let names: Vec<String> = keywords
            .iter()
            .flat_map(|keyword| [keyword.to_string(), keyword.to_lowercase()])
            .collect();

        let mut create = Create::new("kw").set(names[0].as_str(), 0_i64);
        for (number, name) in names.iter().enumerate().skip(1) {
            create = create.set(name.as_str(), number as i64);
        }
        let query = create.build()?;
        for name in &names {
            assert!(
                query.sql().contains(&format!(" `{name}` = ")),
                "{name} is not backticked"
            );
        }
        execute(&db, query).await?;

        let query = Select::fields(names.iter().map(|name| Selection::field(name.as_str())))
            .from("kw")
            .build()?;
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 1);
        for (number, name) in names.iter().enumerate() {
            assert_eq!(object_field(&rows[0], name), int(number as i64), "{name}");
        }
        Ok(())
    });
}

// AC-7

#[test]
fn each_constructor_renders_and_runs() {
    run(async {
        let db = seeded().await?;
        let cases: Vec<(Expr, &str, Value)> = vec![
            (Expr::field("n"), "n", int(5)),
            (Expr::value(7), "$qb_0", int(7)),
            (Expr::inline(7), "7", int(7)),
            (Expr::param("this").part("n"), "$this.n", int(5)),
            (Expr::none(), "NONE", Value::None),
            (Expr::null(), "NULL", Value::Null),
            (
                Expr::function("string::len", [Expr::field("text")]),
                "string::len(text)",
                int(11),
            ),
            (
                Expr::subquery(Select::value(Expr::field("n")).from("p")),
                "(SELECT VALUE n FROM p)",
                vec![5_i64].into_value(),
            ),
            (Expr::field("obj").part("x"), "obj.x", int(1)),
        ];
        for (expr, rendered, expected) in cases {
            assert_eq!(value_of(&db, expr, rendered).await?, expected, "{rendered}");
        }
        Ok(())
    });
}

#[test]
fn each_operator_method_renders_and_runs() {
    run(async {
        let db = seeded().await?;
        let n = || Expr::field("n");
        let tags = || Expr::field("tags");
        let cases: Vec<(Expr, &str, bool)> = vec![
            (n().eq(Expr::inline(5)), "n = 5", true),
            (n().ne(Expr::inline(5)), "n != 5", false),
            (n().lt(Expr::inline(6)), "n < 6", true),
            (n().lte(Expr::inline(5)), "n <= 5", true),
            (n().gt(Expr::inline(5)), "n > 5", false),
            (n().gte(Expr::inline(5)), "n >= 5", true),
            (n().is_in(Expr::inline(vec![5_i64, 6])), "n IN [5, 6]", true),
            (
                n().not_in(Expr::inline(vec![5_i64, 6])),
                "n NOT IN [5, 6]",
                false,
            ),
            (
                tags().all_inside(Expr::inline(vec!["a", "b", "c"])),
                "tags ALLINSIDE ['a', 'b', 'c']",
                true,
            ),
            (
                tags().any_inside(Expr::inline(vec!["b", "z"])),
                "tags ANYINSIDE ['b', 'z']",
                true,
            ),
            (
                tags().none_inside(Expr::inline(vec!["a", "z"])),
                "tags NONEINSIDE ['a', 'z']",
                false,
            ),
            (
                tags().contains(Expr::inline("a")),
                "tags CONTAINS 'a'",
                true,
            ),
            (
                tags().contains_not(Expr::inline("a")),
                "tags CONTAINSNOT 'a'",
                false,
            ),
            (
                tags().contains_all(Expr::inline(vec!["a", "b"])),
                "tags CONTAINSALL ['a', 'b']",
                true,
            ),
            (
                tags().contains_any(Expr::inline(vec!["z", "b"])),
                "tags CONTAINSANY ['z', 'b']",
                true,
            ),
            (
                tags().contains_none(Expr::inline(vec!["z"])),
                "tags CONTAINSNONE ['z']",
                true,
            ),
            (
                Expr::field("flag").and(n().gt(Expr::inline(9))),
                "flag AND n > 9",
                false,
            ),
            (
                n().gt(Expr::inline(9)).or(Expr::field("flag")),
                "n > 9 OR flag",
                true,
            ),
            (Expr::field("missing").is_none(), "missing IS NONE", true),
            (Expr::field("nul").is_null(), "nul IS NULL", true),
            (Expr::field("nul").is_not_none(), "nul IS NOT NONE", true),
            (n().is_not_null(), "n IS NOT NULL", true),
        ];
        for (expr, rendered, expected) in cases {
            assert_eq!(
                value_of(&db, expr, rendered).await?,
                expected.into_value(),
                "{rendered}"
            );
        }

        for (query_text, expected) in [("hello", 1), ("absent", 0)] {
            let query = Select::value(Expr::field("id"))
                .from("p")
                .condition(Expr::field("text").matches(query_text))
                .build()?;
            assert_eq!(query.sql(), "SELECT VALUE id FROM p WHERE text @@ $qb_0");
            let ids: Vec<RecordId> = fetch(&db, query).await?;
            assert_eq!(ids.len(), expected, "@@ {query_text}");
        }
        Ok(())
    });
}

#[test]
fn each_rust_operator_renders_and_runs() {
    run(async {
        let db = seeded().await?;
        let n = || Expr::field("n");
        let cases: Vec<(Expr, &str, Value)> = vec![
            (n() + Expr::inline(1), "n + 1", int(6)),
            (n() - Expr::inline(1), "n - 1", int(4)),
            (n() * Expr::inline(2), "n * 2", int(10)),
            (n() / Expr::inline(5), "n / 5", int(1)),
            (!Expr::field("flag"), "!flag", false.into_value()),
            (
                !Expr::field("flag").and(n().gt(Expr::inline(1))),
                "!(flag AND n > 1)",
                false.into_value(),
            ),
        ];
        for (expr, rendered, expected) in cases {
            assert_eq!(value_of(&db, expr, rendered).await?, expected, "{rendered}");
        }
        Ok(())
    });
}

#[test]
fn each_path_part_renders_and_runs() {
    run(async {
        let db = seeded().await?;
        let likes = RecordId::new("likes", 1).into_value();
        let cases: Vec<(Expr, &str, Value)> = vec![
            (
                Expr::field("tags").all(),
                "tags.*",
                vec!["a", "b"].into_value(),
            ),
            (Expr::field("tags").index(1), "tags[1]", text("b")),
            (
                Expr::param("this").part("obj").part("x"),
                "$this.obj.x",
                int(1),
            ),
            (
                Expr::value(person(1)).outgoing("likes"),
                "$qb_0->likes",
                vec![likes.clone()].into_value(),
            ),
            (
                Expr::value(person(2)).incoming("likes"),
                "$qb_0<-likes",
                vec![likes.clone()].into_value(),
            ),
            (
                Expr::value(person(1)).both("likes"),
                "$qb_0<->likes",
                vec![likes].into_value(),
            ),
            (
                Expr::value(person(1)).outgoing("likes").outgoing("person"),
                "$qb_0->likes->person",
                vec![person(2)].into_value(),
            ),
        ];
        for (expr, rendered, expected) in cases {
            assert_eq!(value_of(&db, expr, rendered).await?, expected, "{rendered}");
        }
        Ok(())
    });
}

// AC-8

const Y: i64 = 3;
const Z: i64 = 2;

/// Eight records `r:0`..`r:7` with booleans `a`, `b`, `c` from the bits of
/// `k`, and numbers `x = k`, `y = Y`, `z = Z`.
async fn truth_table() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("t").use_db("t").await?;
    db.query(
        "FOR $k IN 0..8 {
             CREATE type::record('r', $k) SET k = $k,
                 a = $k % 2 = 1, b = math::floor($k / 2) % 2 = 1, c = math::floor($k / 4) % 2 = 1,
                 x = $k, y = 3, z = 2;
         };",
    )
    .await?
    .check()?;
    Ok(db)
}

async fn matching_rows(
    db: &Surreal<Db>, condition: Expr, text: &str,
) -> Result<Vec<i64>, TestError> {
    let query = Select::value(Expr::field("k"))
        .from("r")
        .condition(condition)
        .order(Order::by("k"))
        .build()?;
    assert_eq!(
        query.sql(),
        format!("SELECT VALUE k FROM r WHERE {text} ORDER BY k")
    );
    fetch(db, query).await
}

fn rows_where(test: impl Fn(bool, bool, bool, i64) -> bool) -> Vec<i64> {
    (0..8_i64)
        .filter(|&k| test(k % 2 == 1, (k / 2) % 2 == 1, (k / 4) % 2 == 1, k))
        .collect()
}

#[test]
fn mixed_precedence_renders_the_needed_parentheses_and_returns_the_rows_the_tree_means() {
    run(async {
        let db = truth_table().await?;
        let a = || Expr::field("a");
        let b = || Expr::field("b");
        let c = || Expr::field("c");
        let x = || Expr::field("x");
        let y = || Expr::field("y");
        let z = || Expr::field("z");
        type Case = (Expr, &'static str, fn(bool, bool, bool, i64) -> bool);
        let cases: Vec<Case> = vec![
            (a().or(b()).and(c()), "(a OR b) AND c", |a, b, c, _| {
                (a || b) && c
            }),
            (a().or(b().and(c())), "a OR b AND c", |a, b, c, _| {
                a || (b && c)
            }),
            (!a().and(b()), "!(a AND b)", |a, b, _, _| !(a && b)),
            ((!a()).and(b()), "!a AND b", |a, b, _, _| !a && b),
            (
                (x() + y()).gt(z() * Expr::inline(4)),
                "x + y > z * 4",
                |_, _, _, k| k + Y > Z * 4,
            ),
            (
                (x() - (y() - z())).gte(Expr::inline(5)),
                "x - (y - z) >= 5",
                |_, _, _, k| k - (Y - Z) >= 5,
            ),
            (
                (x() * (y() / z())).eq(Expr::inline(5)),
                "x * (y / z) = 5",
                |_, _, _, k| k * (Y / Z) == 5,
            ),
            (
                (x() + (y() - z())).eq(Expr::inline(5)),
                "x + (y - z) = 5",
                |_, _, _, k| k + (Y - Z) == 5,
            ),
            (a().eq(b()).eq(c()), "(a = b) = c", |a, b, c, _| {
                (a == b) == c
            }),
            (x().lt(y()).eq(c()), "(x < y) = c", |_, _, c, k| {
                (k < Y) == c
            }),
        ];
        for (condition, text, test) in cases {
            assert_eq!(
                matching_rows(&db, condition, text).await?,
                rows_where(test),
                "{text}"
            );
        }
        Ok(())
    });
}

/// `@@` needs a full-text index on a field as its left operand, so a
/// comparison on the left can't return rows: the parenthesized text parses
/// and fails only for the index, while the bare text doesn't parse.
#[test]
fn a_comparison_matched_with_at_at_renders_in_parentheses_and_parses() {
    run(async {
        let db = truth_table().await?;
        let query = Select::value(Expr::field("k"))
            .from("r")
            .condition(Expr::field("x").lt(Expr::field("y")).matches("true"))
            .build()?;
        assert_eq!(query.sql(), "SELECT VALUE k FROM r WHERE (x < y) @@ $qb_0");
        let error = execute(&db, query).await.unwrap_err().to_string();
        assert!(error.contains("no suitable index"), "{error}");

        let bare = db
            .query("SELECT VALUE k FROM r WHERE x < y @@ 'true'")
            .await
            .and_then(surrealdb::IndexedResults::check);
        let error = bare.map(|_| ()).unwrap_err().to_string();
        assert!(!error.contains("no suitable index"), "{error}");
        Ok(())
    });
}

/// Runs `SELECT VALUE <expr> FROM p` on the seeded record and returns the
/// rendered text with the one value, or the database's error.
async fn evaluate(db: &Surreal<Db>, expr: Expr) -> Result<(String, Value), TestError> {
    let query = Select::value(expr).from("p").build()?;
    let sql = query.sql().to_owned();
    let mut values: Vec<Value> = fetch(db, query).await?;
    assert_eq!(values.len(), 1, "{sql}");
    Ok((sql, values.remove(0)))
}

/// Rust computes each expression, and the database must agree: integer
/// division truncates, so grouping changes the result, and an overflow
/// fails on both sides.
#[test]
fn integer_arithmetic_returns_what_rust_computes_for_the_same_grouping() {
    run(async {
        let db = seeded().await?;
        let i = |n: i64| Expr::inline(n);
        let cases: Vec<(Expr, &str, Option<i64>)> = vec![
            (i(3) * i(7) / i(2), "3 * 7 / 2", Some(3 * 7 / 2)),
            (i(3) * (i(7) / i(2)), "3 * (7 / 2)", Some(3 * (7 / 2))),
            (i(7) / i(2) * i(3), "7 / 2 * 3", Some(7 / 2 * 3)),
            (i(7) / (i(2) * i(3)), "7 / (2 * 3)", Some(7 / (2 * 3))),
            (i(10) - i(4) - i(3), "10 - 4 - 3", Some(10 - 4 - 3)),
            (i(10) - (i(4) - i(3)), "10 - (4 - 3)", Some(10 - (4 - 3))),
            (i(10) + (i(4) - i(3)), "10 + (4 - 3)", Some(10 + (4 - 3))),
            ((i(2) + i(3)) * i(4), "(2 + 3) * 4", Some((2 + 3) * 4)),
            (i(2) + i(3) * i(4), "2 + 3 * 4", Some(2 + 3 * 4)),
            (i(-7) / i(2), "-7 / 2", Some(-7 / 2)),
            (i(3) * (i(-7) / i(2)), "3 * (-7 / 2)", Some(3 * (-7 / 2))),
            (
                i(i64::MAX) + i(1) - i(1),
                "9223372036854775807 + 1 - 1",
                i64::MAX.checked_add(1).and_then(|n| n.checked_sub(1)),
            ),
            (
                i(i64::MAX) + (i(1) - i(1)),
                "9223372036854775807 + (1 - 1)",
                i64::MAX.checked_add(1 - 1),
            ),
        ];
        for (expr, rendered, rust) in cases {
            let result = evaluate(&db, expr).await;
            match rust {
                Some(expected) => {
                    let (sql, value) = result?;
                    assert_eq!(sql, format!("SELECT VALUE {rendered} FROM p"));
                    assert_eq!(value, int(expected), "{rendered}");
                }
                None => assert!(result.is_err(), "{rendered} should overflow"),
            }
        }
        Ok(())
    });
}

/// Floats round at each step, so `0.1 + 0.2 - 0.3` and `0.1 + (0.2 - 0.3)`
/// differ in Rust; the database must return the same two values.
#[test]
fn float_arithmetic_returns_what_rust_computes_for_the_same_grouping() {
    run(async {
        let db = seeded().await?;
        let f = |n: f64| Expr::inline(n);
        let cases: Vec<(Expr, f64)> = vec![
            (f(3.0) * f(7.0) / f(2.0), 3.0 * 7.0 / 2.0),
            (f(3.0) * (f(7.0) / f(2.0)), 3.0 * (7.0 / 2.0)),
            (f(0.1) + f(0.2) - f(0.3), 0.1 + 0.2 - 0.3),
            (f(0.1) + (f(0.2) - f(0.3)), 0.1 + (0.2 - 0.3)),
            (f(1.0) - f(0.9) - f(0.1), 1.0 - 0.9 - 0.1),
            (f(1.0) - (f(0.9) - f(0.1)), 1.0 - (0.9 - 0.1)),
        ];
        for (expr, expected) in cases {
            let (sql, value) = evaluate(&db, expr).await?;
            assert_eq!(value, expected.into_value(), "{sql}");
        }
        Ok(())
    });
}

// F-002/R-35, R-40, E-18, E-19, E-27

fn object_keys(value: &Value) -> Vec<String> {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<String> = object.keys().cloned().collect();
            keys.sort();
            keys
        }
        other => panic!("expected an object, got {other:?}"),
    }
}

#[test]
fn call_compares_against_a_function_without_arguments_in_a_select() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE code:old SET expires_at = time::now() - 1h;
             CREATE code:new SET expires_at = time::now() + 1h;",
        )
        .await?
        .check()?;
        let query = Select::value(Expr::field("id"))
            .from("code")
            .condition(Expr::field("expires_at").gt(Expr::call("time::now")))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE id FROM code WHERE expires_at > time::now()"
        );
        let ids: Vec<RecordId> = fetch(&db, query).await?;
        assert_eq!(ids, vec![RecordId::new("code", "new")]);
        Ok(())
    });
}

#[test]
fn call_with_an_invalid_name_fails_with_invalid_function_name() {
    let error = Expr::call("time::now()").build().unwrap_err();
    assert!(
        matches!(&error, QueryError::InvalidFunctionName { name, .. } if name == "time::now()"),
        "{error:?}"
    );
}

#[test]
fn the_object_example_renders_exactly_and_runs_with_its_parameter_set() {
    run(async {
        let db = fresh().await?;
        let query = Expr::object([
            (
                "code_hash",
                Expr::function("crypto::sha256", [Expr::param("code")]),
            ),
            (
                "expires_at",
                Expr::call("time::now") + Expr::inline(Duration::from_secs(600)),
            ),
        ])
        .build()?;
        assert_eq!(
            query.sql(),
            "{ code_hash: crypto::sha256($code), expires_at: time::now() + 10m }"
        );
        assert!(query.variables().is_empty());
        let (sql, _) = query.into_parts();
        let row: Value = db
            .query(sql)
            .bind(("code", "123456"))
            .await?
            .check()?
            .take(0)?;
        let expected: Value = select_value(&db, "RETURN crypto::sha256('123456')").await?;
        assert_eq!(object_field(&row, "code_hash"), expected);
        assert!(
            matches!(object_field(&row, "expires_at"), Value::Datetime(_)),
            "{row:?}"
        );
        Ok(())
    });
}

#[test]
fn object_keys_render_bare_or_quoted_and_come_back_unchanged() {
    run(async {
        let db = fresh().await?;
        let keys = [
            "value", "select", "NONE", "true", "a-b", "", "it's", r"back\slash", "NaN", "Infinity",
            "nan", "1a", "a b",
        ];
        let query = Expr::object(keys.map(|key| (key, Expr::value(key.to_string())))).build()?;
        assert_eq!(
            query.sql(),
            r"{ value: $qb_0, select: $qb_1, NONE: $qb_2, true: $qb_3, 'a-b': $qb_4, '': $qb_5, 'it\'s': $qb_6, 'back\\slash': $qb_7, 'NaN': $qb_8, 'Infinity': $qb_9, nan: $qb_10, '1a': $qb_11, 'a b': $qb_12 }"
        );
        let row: Value = fetch(&db, query).await?;
        let mut expected: Vec<String> = keys.iter().map(ToString::to_string).collect();
        expected.sort();
        assert_eq!(object_keys(&row), expected);
        for key in keys {
            assert_eq!(object_field(&row, key), text(key), "{key}");
        }
        Ok(())
    });
}

#[test]
fn empty_and_nested_objects_and_arrays_render_and_run() {
    run(async {
        let db = fresh().await?;
        let empty_object = Expr::object(Vec::<(&str, Expr)>::new()).build()?;
        assert_eq!(empty_object.sql(), "{}");
        let value: Value = fetch(&db, empty_object).await?;
        assert_eq!(value, select_value::<Value>(&db, "RETURN {}").await?);

        let empty_array = Expr::array(Vec::<Expr>::new()).build()?;
        assert_eq!(empty_array.sql(), "[]");
        let value: Value = fetch(&db, empty_array).await?;
        assert_eq!(value, select_value::<Value>(&db, "RETURN []").await?);

        let pair = Expr::array([1, 2]).build()?;
        assert_eq!(pair.sql(), "[$qb_0, $qb_1]");
        let value: Vec<i64> = fetch(&db, pair).await?;
        assert_eq!(value, vec![1, 2]);

        let nested = Expr::object([
            (
                "a",
                Expr::object([("b", Expr::array([Expr::value(1), Expr::object([("c", 2)])]))]),
            ),
            ("d", Expr::array(Vec::<Expr>::new())),
            ("e", Expr::object(Vec::<(&str, Expr)>::new())),
        ])
        .build()?;
        assert_eq!(
            nested.sql(),
            "{ a: { b: [$qb_0, { c: $qb_1 }] }, d: [], e: {} }"
        );
        let value: Value = fetch(&db, nested).await?;
        let expected: Value =
            select_value(&db, "RETURN { a: { b: [1, { c: 2 }] }, d: [], e: {} }").await?;
        assert_eq!(value, expected);
        Ok(())
    });
}

#[test]
fn an_object_and_an_array_work_inside_a_select() {
    run(async {
        let db = seeded().await?;
        let value = value_of(
            &db,
            Expr::object([
                ("n", Expr::field("n")),
                ("list", Expr::array([Expr::field("n"), Expr::inline(1)])),
            ]),
            "{ n: n, list: [n, 1] }",
        )
        .await?;
        let expected: Value = select_value(&db, "RETURN { n: 5, list: [5, 1] }").await?;
        assert_eq!(value, expected);
        let first = value_of(
            &db,
            Expr::object([("a", Expr::field("tags"))])
                .part("a")
                .index(0),
            "{ a: tags }.a[0]",
        )
        .await?;
        assert_eq!(first, text("a"));
        Ok(())
    });
}

#[test]
fn the_same_key_twice_fails_with_duplicate_key_naming_it() {
    let error = Expr::object([("name", 1), ("age", 2), ("name", 3)])
        .build()
        .unwrap_err();
    assert!(
        matches!(&error, QueryError::DuplicateKey { key, .. } if key == "name"),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "duplicate key `name` in object");
    let nested = Select::value(Expr::array([Expr::object([("a-b", 1), ("a-b", 2)])]))
        .from("p")
        .build()
        .unwrap_err();
    assert!(
        matches!(&nested, QueryError::DuplicateKey { key, .. } if key == "a-b"),
        "{nested:?}"
    );
}

#[test]
fn an_object_as_a_block_or_top_level_statement_renders_bare_and_returns_the_object() {
    run(async {
        let db = fresh().await?;
        let expected: Value = select_value(&db, "RETURN { a: 1 }").await?;
        let object = || Expr::object([("a", Expr::inline(1))]);

        let block = If::when(Expr::inline(true))
            .then(Block::new().statement(object()))
            .build()?;
        assert_eq!(block.sql(), "IF true { { a: 1 } }");
        let value: Value = fetch(&db, block).await?;
        assert_eq!(value, expected);

        let top_level = Batch::new().statement(object()).build()?;
        assert_eq!(top_level.sql(), "{ a: 1 };");
        let value: Value = fetch(&db, top_level).await?;
        assert_eq!(value, expected);
        Ok(())
    });
}

// F-002/R-41, AC-15

/// An operand of the `??`/`?:` oracle, with SurrealDB's meaning of nullish
/// and truthy.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Operand {
    None,
    Null,
    Int(i64),
    Bool(bool),
    Text(&'static str),
}

impl Operand {
    const ALL: [Self; 9] = [
        Self::None,
        Self::Null,
        Self::Int(0),
        Self::Int(3),
        Self::Int(-2),
        Self::Bool(false),
        Self::Bool(true),
        Self::Text(""),
        Self::Text("x"),
    ];

    fn expr(self) -> Expr {
        match self {
            Self::None => Expr::none(),
            Self::Null => Expr::null(),
            Self::Int(n) => Expr::inline(n),
            Self::Bool(b) => Expr::inline(b),
            Self::Text(s) => Expr::inline(s),
        }
    }

    fn sql(self) -> String {
        match self {
            Self::None => "NONE".to_owned(),
            Self::Null => "NULL".to_owned(),
            Self::Int(n) => n.to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Text(s) => format!("'{s}'"),
        }
    }

    fn value(self) -> Value {
        match self {
            Self::None => Value::None,
            Self::Null => Value::Null,
            Self::Int(n) => n.into_value(),
            Self::Bool(b) => b.into_value(),
            Self::Text(s) => s.into_value(),
        }
    }

    fn is_nullish(self) -> bool {
        matches!(self, Self::None | Self::Null)
    }

    fn is_truthy(self) -> bool {
        match self {
            Self::None | Self::Null => false,
            Self::Int(n) => n != 0,
            Self::Bool(b) => b,
            Self::Text(s) => !s.is_empty(),
        }
    }

    fn nullish_or(self, other: Self) -> Self {
        if self.is_nullish() { other } else { self }
    }

    fn truthy_or(self, other: Self) -> Self {
        if self.is_truthy() { self } else { other }
    }

    fn or(self, other: Self) -> Self {
        self.truthy_or(other)
    }

    fn and(self, other: Self) -> Self {
        if self.is_truthy() { other } else { self }
    }
}

/// One shape of the oracle: how to build it, its text with `{a}`, `{b}`
/// and `{c}` for the operands, and what Rust computes.
struct Shape {
    build: fn(Expr, Expr, Expr) -> Expr,
    text: &'static str,
    compute: fn(Operand, Operand, Operand) -> Value,
}

fn shapes() -> Vec<Shape> {
    use Operand as O;
    vec![
        Shape {
            build: |a, b, c| a.or(b).nullish_or(c),
            text: "{a} OR {b} ?? {c}",
            compute: |a, b, c| O::value(a.or(b).nullish_or(c)),
        },
        Shape {
            build: |a, b, c| a.or(b.nullish_or(c)),
            text: "{a} OR ({b} ?? {c})",
            compute: |a, b, c| O::value(a.or(b.nullish_or(c))),
        },
        Shape {
            build: |a, b, c| a.nullish_or(b).or(c),
            text: "({a} ?? {b}) OR {c}",
            compute: |a, b, c| O::value(a.nullish_or(b).or(c)),
        },
        Shape {
            build: |a, b, c| a.nullish_or(b.or(c)),
            text: "{a} ?? {b} OR {c}",
            compute: |a, b, c| O::value(a.nullish_or(b.or(c))),
        },
        Shape {
            build: |a, b, c| a.truthy_or(b).and(c),
            text: "({a} ?: {b}) AND {c}",
            compute: |a, b, c| O::value(a.truthy_or(b).and(c)),
        },
        Shape {
            build: |a, b, c| a.and(b).truthy_or(c),
            text: "{a} AND {b} ?: {c}",
            compute: |a, b, c| O::value(a.and(b).truthy_or(c)),
        },
        Shape {
            build: |a, b, c| a.nullish_or(b).nullish_or(c),
            text: "{a} ?? {b} ?? {c}",
            compute: |a, b, c| O::value(a.nullish_or(b).nullish_or(c)),
        },
        Shape {
            build: |a, b, c| a.truthy_or(b.truthy_or(c)),
            text: "{a} ?: {b} ?: {c}",
            compute: |a, b, c| O::value(a.truthy_or(b.truthy_or(c))),
        },
        Shape {
            build: |a, b, c| a.nullish_or(b).truthy_or(c),
            text: "({a} ?? {b}) ?: {c}",
            compute: |a, b, c| O::value(a.nullish_or(b).truthy_or(c)),
        },
        Shape {
            build: |a, b, c| a.nullish_or(b.truthy_or(c)),
            text: "{a} ?? ({b} ?: {c})",
            compute: |a, b, c| O::value(a.nullish_or(b.truthy_or(c))),
        },
        Shape {
            build: |a, b, c| a.truthy_or(b).nullish_or(c),
            text: "({a} ?: {b}) ?? {c}",
            compute: |a, b, c| O::value(a.truthy_or(b).nullish_or(c)),
        },
        Shape {
            build: |a, b, c| a.truthy_or(b.nullish_or(c)),
            text: "{a} ?: ({b} ?? {c})",
            compute: |a, b, c| O::value(a.truthy_or(b.nullish_or(c))),
        },
        Shape {
            build: |a, b, c| a.nullish_or(b).eq(c),
            text: "({a} ?? {b}) = {c}",
            compute: |a, b, c| (a.nullish_or(b) == c).into_value(),
        },
        Shape {
            build: |a, b, c| a.nullish_or(b.eq(c)),
            text: "{a} ?? {b} = {c}",
            compute: |a, b, c| O::value(a.nullish_or(O::Bool(b == c))),
        },
        Shape {
            build: |a, b, _| !a.nullish_or(b),
            text: "!({a} ?? {b})",
            compute: |a, b, _| (!a.nullish_or(b).is_truthy()).into_value(),
        },
        Shape {
            build: |a, b, _| (!a).nullish_or(b),
            text: "!{a} ?? {b}",
            compute: |a, _, _| (!a.is_truthy()).into_value(),
        },
    ]
}

/// Rust computes each shape for every triple of operands, and embedded
/// SurrealDB must agree on the value; the text must be the shape's.
#[test]
fn nullish_or_and_truthy_or_return_what_rust_computes_for_the_same_grouping() {
    run(async {
        let db = fresh().await?;
        let shapes = shapes();
        for a in Operand::ALL {
            for b in Operand::ALL {
                for c in Operand::ALL {
                    let exprs = shapes
                        .iter()
                        .map(|shape| (shape.build)(a.expr(), b.expr(), c.expr()));
                    let texts: Vec<String> = shapes
                        .iter()
                        .map(|shape| {
                            shape
                                .text
                                .replace("{a}", &a.sql())
                                .replace("{b}", &b.sql())
                                .replace("{c}", &c.sql())
                        })
                        .collect();
                    let expected: Vec<Value> = shapes
                        .iter()
                        .map(|shape| (shape.compute)(a, b, c))
                        .collect();
                    let query = Expr::array(exprs).build()?;
                    assert_eq!(query.sql(), format!("[{}]", texts.join(", ")));
                    let values: Vec<Value> = fetch(&db, query).await?;
                    for ((text, value), expected) in texts.iter().zip(&values).zip(&expected) {
                        assert_eq!(value, expected, "{text}");
                    }
                    assert_eq!(values.len(), expected.len());
                }
            }
        }
        Ok(())
    });
}

/// Rust computes `(a ?? b) + c` and `a + b ?? c` on numbers and the
/// database must agree.
#[test]
fn nullish_or_under_plus_returns_what_rust_computes() {
    run(async {
        let db = fresh().await?;
        let operands = [None, Some(0_i64), Some(4)];
        for a in operands {
            for b in [0_i64, 5] {
                let expr = Expr::inline(a).nullish_or(Expr::inline(b)) + Expr::inline(10_i64);
                let query = expr.build()?;
                let sql = query.sql().to_owned();
                let value: Value = fetch(&db, query).await?;
                let a_text = a.map_or("NONE".to_owned(), |n| n.to_string());
                assert_eq!(sql, format!("({a_text} ?? {b}) + 10"));
                assert_eq!(value, int(a.unwrap_or(b) + 10), "{sql}");
            }
            if let Some(a) = a {
                let expr = (Expr::inline(a) + Expr::inline(1_i64)).nullish_or(Expr::inline(7_i64));
                let query = expr.build()?;
                assert_eq!(query.sql(), format!("{a} + 1 ?? 7"));
                let value: Value = fetch(&db, query).await?;
                assert_eq!(value, int(a + 1));
            }
        }
        Ok(())
    });
}

/// The spec's example renders exactly and runs: the field's value when it
/// is set, the fallback when it is absent.
#[test]
fn the_nullish_or_example_renders_exactly_and_runs() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE k:1 SET recovery_key_secret = 'kept'; CREATE k:2;")
            .await?
            .check()?;
        let expr = Expr::field("recovery_key_secret").nullish_or(1_i64);
        assert_eq!(expr.clone().build()?.sql(), "recovery_key_secret ?? $qb_0");
        let query = Select::value(expr)
            .from("k")
            .order(Order::by("id"))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE recovery_key_secret ?? $qb_0 FROM k ORDER BY id"
        );
        let values: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(values, vec![text("kept"), int(1)]);
        Ok(())
    });
}

/// A `??` expression as a path base is grouped, and the path reads the
/// chosen value.
#[test]
fn a_nullish_or_path_base_is_grouped_and_reads_the_chosen_value() {
    run(async {
        let db = seeded().await?;
        let value = value_of(
            &db,
            Expr::none().nullish_or(Expr::field("obj")).part("x"),
            "(NONE ?? obj).x",
        )
        .await?;
        assert_eq!(value, int(1));
        let value = value_of(
            &db,
            Expr::field("obj").truthy_or(Expr::none()).part("x"),
            "(obj ?: NONE).x",
        )
        .await?;
        assert_eq!(value, int(1));
        Ok(())
    });
}

// AC-15: filtered graph steps

/// `person:a` likes `person:b` (`w = 1`), follows `person:c` (`w = 2`),
/// archives `person:d` through `user-archive`, and manages `profile:b`
/// (`role = 'owner'`, username `bob`) and `profile:c` (`role = 'staff'`).
async fn graph_seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "CREATE person:a, person:b, person:c, person:d;
         CREATE profile:b SET username = 'bob';
         CREATE profile:c SET username = 'carl';
         RELATE person:a->likes->person:b SET w = 1;
         RELATE person:a->follows->person:c SET w = 2;
         RELATE person:a->`user-archive`->person:d;
         RELATE person:a->manages->profile:b SET role = 'owner';
         RELATE person:a->manages->profile:c SET role = 'staff';",
    )
    .await?
    .check()?;
    Ok(db)
}

/// Runs `SELECT VALUE <path> FROM <from>`, checks the path's text, and
/// returns the records the path reaches, sorted.
async fn reached(
    db: &Surreal<Db>, path: Expr, text: &str, from: RecordId,
) -> Result<Vec<RecordId>, TestError> {
    assert_eq!(path.clone().build()?.sql(), text);
    let query = Select::value(path).from(from).build()?;
    let mut rows: Vec<Vec<RecordId>> = fetch(db, query).await?;
    assert_eq!(rows.len(), 1, "{text}");
    let mut records = rows.remove(0);
    records.sort_by_key(|record| format!("{record:?}"));
    Ok(records)
}

fn graph_person(key: &str) -> RecordId {
    RecordId::new("person", key)
}

#[test]
fn the_filtered_graph_step_example_renders_exactly_and_returns_only_the_matching_records() {
    run(async {
        let db = graph_seeded().await?;
        let usernames = Field::graph()
            .outgoing(GraphStep::from("manages").condition(Expr::field("role").eq("owner")))
            .outgoing("profile")
            .part("username");
        let built = Expr::field(usernames.clone()).build()?;
        assert_eq!(
            built.sql(),
            "->(manages WHERE role = $qb_0)->profile.username"
        );
        assert_eq!(built.variables().len(), 1);
        let query = Select::value(usernames).from(graph_person("a")).build()?;
        let rows: Vec<Vec<String>> = fetch(&db, query).await?;
        assert_eq!(rows, vec![vec![String::from("bob")]]);
        Ok(())
    });
}

#[test]
fn each_graph_step_shape_renders_and_runs() {
    run(async {
        let db = graph_seeded().await?;
        let this = || Expr::param("this");
        let (a, b, c, d) = (
            graph_person("a"),
            graph_person("b"),
            graph_person("c"),
            graph_person("d"),
        );
        let cases: Vec<(Expr, &str, RecordId, Vec<RecordId>)> = vec![
            (
                this().outgoing("likes").outgoing("person"),
                "$this->likes->person",
                a.clone(),
                vec![b.clone()],
            ),
            (
                this().outgoing(GraphStep::any()).outgoing("person"),
                "$this->?->person",
                a.clone(),
                vec![b.clone(), c.clone(), d.clone()],
            ),
            (
                this().incoming("likes").incoming("person"),
                "$this<-likes<-person",
                b.clone(),
                vec![a.clone()],
            ),
            (
                this().both("likes").both("person"),
                "$this<->likes<->person",
                b.clone(),
                vec![a.clone(), b.clone()],
            ),
            (
                this()
                    .outgoing(GraphStep::tables(["likes", "follows"]))
                    .outgoing("person"),
                "$this->(likes, follows)->person",
                a.clone(),
                vec![b.clone(), c.clone()],
            ),
            (
                this()
                    .outgoing(GraphStep::any().condition(Expr::field("w").eq(2)))
                    .outgoing("person"),
                "$this->(? WHERE w = $qb_0)->person",
                a.clone(),
                vec![c.clone()],
            ),
            (
                this()
                    .outgoing(GraphStep::from("likes").alias("liked"))
                    .outgoing("person"),
                "$this->(likes AS liked)->person",
                a.clone(),
                vec![b.clone()],
            ),
            (
                this().outgoing("user-archive").outgoing("person"),
                "$this->`user-archive`->person",
                a.clone(),
                vec![d.clone()],
            ),
            (
                this()
                    .outgoing(GraphStep::from("user-archive").condition(Expr::inline(true)))
                    .outgoing("person"),
                "$this->(`user-archive` WHERE true)->person",
                a.clone(),
                vec![d],
            ),
            (
                this()
                    .incoming(GraphStep::from("likes").condition(Expr::field("w").eq(1)))
                    .incoming("person"),
                "$this<-(likes WHERE w = $qb_0)<-person",
                b.clone(),
                vec![a.clone()],
            ),
            (
                this()
                    .incoming(GraphStep::from("likes").condition(Expr::field("w").eq(2)))
                    .incoming("person"),
                "$this<-(likes WHERE w = $qb_0)<-person",
                b,
                vec![],
            ),
            (
                Expr::value(a.clone())
                    .outgoing(
                        GraphStep::tables(["likes", "follows"]).condition(Expr::field("w").gt(1)),
                    )
                    .outgoing("person"),
                "$qb_0->(likes, follows WHERE w > $qb_1)->person",
                a,
                vec![c],
            ),
        ];
        for (path, text, from, expected) in cases {
            assert_eq!(reached(&db, path, text, from).await?, expected, "{text}");
        }
        Ok(())
    });
}

#[test]
fn a_graph_step_with_every_clause_runs_and_limits_the_edges() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE person:l;
             FOR $i IN 1..=10 { RELATE person:l->likes->(type::record('person', $i)) SET n = $i; };",
        )
        .await?
        .check()?;
        for step in [
            GraphStep::from("likes")
                .condition(Expr::field("n").gt(1))
                .limit(5)
                .start(2)
                .alias("liked"),
            GraphStep::from("likes")
                .alias("liked")
                .start(2)
                .condition(Expr::field("n").gt(1))
                .limit(5),
        ] {
            let query = Select::fields([Field::graph().outgoing(step)])
                .from(graph_person("l"))
                .build()?;
            assert!(
                query
                    .sql()
                    .starts_with("SELECT ->(likes WHERE n > $qb_0 LIMIT 5 START 2 AS liked) FROM "),
                "{}",
                query.sql()
            );
            let rows: Vec<Value> = fetch(&db, query).await?;
            assert_eq!(rows.len(), 1);
            match object_field(&rows[0], "liked") {
                Value::Array(edges) => assert_eq!(edges.len(), 5),
                other => panic!("expected the liked edges, got {other:?}"),
            }
        }
        let query = Select::value(Field::graph().outgoing(GraphStep::from("likes").start(8)))
            .from(graph_person("l"))
            .build()?;
        let rows: Vec<Vec<RecordId>> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].len(), 2, "the edges after the first 8");
        Ok(())
    });
}

#[test]
fn an_alias_only_step_names_the_result_field() {
    run(async {
        let db = graph_seeded().await?;
        let query =
            Select::fields([Field::graph().outgoing(GraphStep::from("likes").alias("liked"))])
                .from(graph_person("a"))
                .build()?;
        assert!(
            query.sql().starts_with("SELECT ->(likes AS liked) FROM "),
            "{}",
            query.sql()
        );
        let rows: Vec<Value> = fetch(&db, query).await?;
        match object_field(&rows[0], "liked") {
            Value::Array(edges) => assert_eq!(edges.len(), 1),
            other => panic!("expected the liked edges, got {other:?}"),
        }
        Ok(())
    });
}

#[test]
fn an_empty_graph_step_list_or_table_name_fails_the_build() {
    let error = Select::fields([Field::graph().outgoing(GraphStep::tables(Vec::<&str>::new()))])
        .from("person")
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyList {
                clause: "graph step",
                ..
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "empty list in `graph step`, which needs at least one item"
    );
    for path in [
        Field::graph().outgoing(""),
        Field::graph().incoming(GraphStep::from("").limit(1)),
        Field::graph().both(GraphStep::tables(["likes", ""])),
    ] {
        let error = Select::fields([path]).from("person").build().unwrap_err();
        assert!(
            matches!(
                error,
                QueryError::EmptyName {
                    kind: "graph table",
                    clause: "fields",
                    ..
                }
            ),
            "{error:?}"
        );
    }
    let error = Expr::param("p")
        .outgoing(GraphStep::tables(Vec::<String>::new()))
        .build()
        .unwrap_err();
    assert!(
        matches!(
            error,
            QueryError::EmptyList {
                clause: "graph step",
                ..
            }
        ),
        "{error:?}"
    );
}

/// Builds the expression as a statement of its own, runs it on a fresh
/// database after `setup`, and returns its value.
async fn run_alone(setup: &str, expr: Expr, text: &str) -> Result<Value, TestError> {
    let db = fresh().await?;
    if !setup.is_empty() {
        db.query(setup).await?.check()?;
    }
    let query = expr.build()?;
    assert_eq!(query.sql(), text);
    Ok(execute(&db, query).await?)
}

fn nested_lists() -> Expr {
    Expr::array([
        Expr::object([("b", Expr::array([1, 2]))]),
        Expr::object([("b", Expr::array([3, 4]))]),
    ])
}

#[test]
fn a_group_indexes_the_whole_path_where_the_bare_path_indexes_each_element() {
    run(async {
        let bare = nested_lists().part("b").index(0);
        let value = run_alone(
            "",
            bare,
            "[{ b: [$qb_0, $qb_1] }, { b: [$qb_2, $qb_3] }].b[0]",
        )
        .await?;
        assert_eq!(value, vec![1_i64, 3].into_value());
        let grouped = Expr::group(nested_lists().part("b")).index(0);
        let value = run_alone(
            "",
            grouped,
            "([{ b: [$qb_0, $qb_1] }, { b: [$qb_2, $qb_3] }].b)[0]",
        )
        .await?;
        assert_eq!(value, vec![1_i64, 2].into_value());
        Ok(())
    });
}

#[test]
fn a_method_after_a_path_over_an_array_applies_to_each_element_unless_grouped() {
    run(async {
        let setup = "";
        let bare = Expr::param("a").part("b").call_method("len");
        let grouped = Expr::group(Expr::param("a").part("b")).call_method("len");
        let db = fresh().await?;
        let query = Batch::new()
            .statement(surrealdb_extra::query::Let::new("a", nested_lists()))
            .statement(Expr::array([bare, grouped]))
            .build()?;
        assert_eq!(
            query.sql(),
            "LET $a = [{ b: [$qb_0, $qb_1] }, { b: [$qb_2, $qb_3] }]; [$a.b.len(), ($a.b).len()];"
        );
        let _ = setup;
        let (sql, variables) = query.into_parts();
        let value: Value = db.query(sql).bind(variables).await?.check()?.take(1)?;
        assert_eq!(
            value,
            vec![vec![2_i64, 2].into_value(), 2_i64.into_value()].into_value()
        );
        Ok(())
    });
}

const GRAPH: &str = "CREATE person:a SET n = 1; CREATE person:b SET n = 2; \
    CREATE person:c SET n = 3; CREATE person:d SET n = 4; \
    RELATE person:a->likes:1->person:b; RELATE person:a->likes:2->person:c; \
    RELATE person:b->likes:3->person:d; RELATE person:c->likes:4->person:a;";

fn from_a() -> Expr {
    Expr::inline(RecordId::new("person", "a"))
        .outgoing("likes")
        .outgoing("person")
}

#[test]
fn grouping_a_graph_path_changes_the_result_only_where_the_docs_say() {
    run(async {
        // An index right after the graph path: the same either way.
        let bare = run_alone(GRAPH, from_a().index(0), "person:a->likes->person[0]").await?;
        let grouped = run_alone(
            GRAPH,
            Expr::group(from_a()).index(0),
            "(person:a->likes->person)[0]",
        )
        .await?;
        assert_eq!(bare, grouped);
        assert_eq!(bare, RecordId::new("person", "b").into_value());

        // A field, then an index: per element unless grouped.
        let bare = run_alone(
            GRAPH,
            from_a().part("n").index(0),
            "person:a->likes->person.n[0]",
        )
        .await?;
        let grouped = run_alone(
            GRAPH,
            Expr::group(from_a().part("n")).index(0),
            "(person:a->likes->person.n)[0]",
        )
        .await?;
        assert_eq!(bare, vec![Value::None, Value::None].into_value());
        assert_eq!(grouped, int(2));

        // Another graph step after the grouped path: one array per element.
        let bare = run_alone(
            GRAPH,
            from_a().outgoing("likes").outgoing("person"),
            "person:a->likes->person->likes->person",
        )
        .await?;
        let grouped = run_alone(
            GRAPH,
            Expr::group(from_a()).outgoing("likes").outgoing("person"),
            "(person:a->likes->person)->likes->person",
        )
        .await?;
        let Value::Array(bare) = bare else {
            return Err(format!("{bare:?}").into());
        };
        let Value::Array(grouped) = grouped else {
            return Err(format!("{grouped:?}").into());
        };
        assert!(
            bare.iter().all(|item| matches!(item, Value::RecordId(_))),
            "{bare:?}"
        );
        assert!(
            grouped.iter().all(|item| matches!(item, Value::Array(_))),
            "{grouped:?}"
        );
        Ok(())
    });
}

#[test]
fn a_group_as_a_relate_end_renders_bare_and_runs() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:a, person:b").await?.check()?;
        let query = surrealdb_extra::query::Relate::new(
            Expr::group(Expr::inline(RecordId::new("person", "a"))),
            "likes",
            Expr::group(Expr::param("to")),
        )
        .build()?;
        assert_eq!(query.sql(), "RELATE (person:a)->likes->($to)");
        let (sql, variables) = query.into_parts();
        db.query(sql)
            .bind(variables)
            .bind(("to", RecordId::new("person", "b")))
            .await?
            .check()?;
        let ends: Vec<Value> = select_value(&db, "SELECT VALUE [in, out] FROM likes").await?;
        assert_eq!(
            ends,
            vec![vec![RecordId::new("person", "a"), RecordId::new("person", "b")].into_value()]
        );
        Ok(())
    });
}

#[test]
fn method_calls_render_and_run() {
    run(async {
        let cases = [
            (
                Expr::value("abc").call_method("uppercase"),
                "$qb_0.`uppercase`()",
                text("ABC"),
            ),
            (
                Expr::value(vec![1_i64, 2, 3, 4])
                    .method("slice", [1, 2])
                    .call_method("len"),
                "$qb_0.slice($qb_1, $qb_2).len()",
                int(1),
            ),
            (
                Expr::value("a,b").method("split", [","]).call_method("len"),
                "$qb_0.`split`($qb_1).len()",
                int(2),
            ),
            (
                Expr::object([("a", Expr::object([("b", 2)]))])
                    .call_method("values")
                    .index(0)
                    .part("b"),
                "{ a: { b: $qb_0 } }.`values`()[0].b",
                int(2),
            ),
            (
                (Expr::value(1) + 2).call_method("to_string"),
                "($qb_0 + $qb_1).to_string()",
                text("3"),
            ),
            (
                (!Expr::value(true)).call_method("to_string"),
                "(!$qb_0).to_string()",
                text("false"),
            ),
            (Expr::inline(-5).call_method("abs"), "(-5).abs()", int(5)),
            (
                Expr::inline(f64::NEG_INFINITY).call_method("to_string"),
                "(-Infinity).to_string()",
                text("-Infinity"),
            ),
            (
                Expr::group(Expr::value(vec![3_i64, 1, 2]))
                    .call_method("sort")
                    .call_method("first"),
                "($qb_0).sort().first()",
                int(1),
            ),
            (
                Expr::inline(RecordId::new("person", 1)).call_method("id"),
                "person:1.id()",
                int(1),
            ),
            (
                Expr::subquery(Select::value(Expr::value(1)).from_only(Expr::inline(1)))
                    .call_method("to_string"),
                "(SELECT VALUE $qb_0 FROM ONLY 1).to_string()",
                text("1"),
            ),
        ];
        for (expr, sql, expected) in cases {
            assert_eq!(run_alone("", expr, sql).await?, expected, "{sql}");
        }
        Ok(())
    });
}

#[test]
fn a_range_receiver_is_grouped() {
    run(async {
        let range = surrealdb::types::Range::from(1_i64..3);
        let query = Expr::inline(range).call_method("len").build()?;
        assert_eq!(query.sql(), "(1..3).len()");
        let db = fresh().await?;
        let error = execute(&db, query).await.unwrap_err().to_string();
        assert!(
            error.contains("no such method found for the range type"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn keyword_nan_and_odd_method_names_render_in_backticks_and_parse() {
    run(async {
        let db = fresh().await?;
        for (name, sql) in [
            ("select", "$qb_0.`select`()"),
            ("NaN", "$qb_0.`NaN`()"),
            ("Infinity", "$qb_0.`Infinity`()"),
            ("odd-name", "$qb_0.`odd-name`()"),
        ] {
            let query = Expr::value(vec![1_i64]).call_method(name).build()?;
            assert_eq!(query.sql(), sql);
            let error = execute(&db, query).await.unwrap_err().to_string();
            assert!(error.contains("no such method found"), "{name}: {error}");
        }
        assert_eq!(
            run_alone(
                "",
                Expr::value(vec![1_i64, 2]).call_method("len"),
                "$qb_0.len()"
            )
            .await?,
            int(2)
        );
        Ok(())
    });
}

#[test]
fn an_inlined_negative_value_as_a_receiver_is_grouped_under_inline_trusted_values() {
    run(async {
        let query = Expr::value(-5)
            .call_method("abs")
            .build_with(surrealdb_extra::query::BuildOptions::new().inline_trusted_values())?;
        assert_eq!(query.sql(), "(-5).abs()");
        let db = fresh().await?;
        assert_eq!(execute(&db, query).await?, int(5));
        Ok(())
    });
}

#[test]
fn an_empty_method_name_fails_naming_the_clause() {
    let error = Select::value(Expr::field("a").call_method(""))
        .from("p")
        .build()
        .unwrap_err();
    assert!(
        matches!(
            &error,
            QueryError::EmptyName { kind: "method name", input, clause: "value", .. } if input.is_empty()
        ),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "empty method name in `value`");
}

#[test]
fn grouping_a_graph_path_gives_the_same_result_where_the_docs_say_and_a_method_after_a_field_maps_per_element()
 {
    run(async {
        // A field after a grouped graph path: the same either way.
        let bare = run_alone(GRAPH, from_a().part("n"), "person:a->likes->person.n").await?;
        let grouped = run_alone(
            GRAPH,
            Expr::group(from_a()).part("n"),
            "(person:a->likes->person).n",
        )
        .await?;
        assert_eq!(bare, grouped);
        assert_eq!(bare, vec![2_i64, 3].into_value());
        // `.*`: the same either way.
        let bare = run_alone(GRAPH, from_a().all(), "person:a->likes->person.*").await?;
        let grouped = run_alone(
            GRAPH,
            Expr::group(from_a()).all(),
            "(person:a->likes->person).*",
        )
        .await?;
        assert_eq!(bare, grouped);
        // A graph path, a field, then a method: per element unless grouped.
        let bare = run_alone(
            GRAPH,
            from_a().part("n").call_method("to_string"),
            "person:a->likes->person.n.to_string()",
        )
        .await?;
        let grouped = run_alone(
            GRAPH,
            Expr::group(from_a().part("n")).call_method("to_string"),
            "(person:a->likes->person.n).to_string()",
        )
        .await?;
        assert_eq!(bare, vec!["2", "3"].into_value());
        assert_eq!(grouped, text("[2, 3]"));
        Ok(())
    });
}

#[test]
fn a_method_on_an_open_record_id_range_is_grouped_and_runs() {
    run(async {
        let range = RecordId::new("person", surrealdb::types::RecordIdKeyRange::from(1_i64..));
        let value = run_alone(
            "",
            Expr::inline(range).call_method("to_string"),
            "(person:1..).to_string()",
        )
        .await?;
        assert_eq!(value, text("person:1.."));
        Ok(())
    });
}

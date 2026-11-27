use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{Datetime, RecordId, RecordIdKeyRange, Value};
use surrealdb_extra::query::{Expr, Field, Group, Order, Query, Select, Selection};

use crate::embedded_db::run;

/// 25 adults tagged `vip` (`p01`..`p25`, spending 2..26), a minor tagged
/// `vip`, an adult without the tag, and an empty table `user-archive`.
async fn seeded() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = Surreal::new::<Mem>(()).await?;
    db.use_ns("t").use_db("t").await?;
    db.query(
        "DEFINE INDEX idx_age ON person FIELDS age;
         DEFINE TABLE `user-archive`;
         FOR $i IN 1..=25 {
             CREATE type::record('person', $i) SET
                 name = string::concat('p', IF $i < 10 { '0' } ELSE { '' }, <string> $i),
                 age = 18 + $i,
                 tags = ['vip'],
                 emails = ['a@x', 'b@x'],
                 orders = { total: $i + 1 },
                 friends = [person:1],
                 password = 'secret';
         };
         CREATE person:100 SET name = 'minor', age = 10, tags = ['vip'], orders = { total: 99 }, password = 'secret';
         CREATE person:101 SET name = 'plain', age = 50, tags = [], orders = { total: 99 }, password = 'secret';",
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

fn object(fields: &[(&str, Value)]) -> Value {
    let mut object = surrealdb::types::Object::new();
    for (name, value) in fields {
        object.insert((*name).to_string(), value.clone());
    }
    Value::Object(object)
}

fn text(value: &str) -> Value {
    Value::from_t(value.to_string())
}

fn int(value: i64) -> Value {
    Value::from_t(value)
}

fn person(id: i64) -> RecordId {
    RecordId::new("person", id)
}

#[test]
fn the_section_six_example_minus_what_the_database_rejects_returns_its_rows() {
    run(async {
        let db = seeded().await?;
        // Dropped: SPLIT (4.0 rejects it with GROUP, and on an unselected
        // field), VERSION (the memory engine keeps no versions), FOR UPDATE
        // (rejected with GROUP BY) and EXPLAIN FULL (it returns the plan, not
        // the rows).
        let query = Select::fields([
            Selection::field("name").alias("full_name"),
            Selection::expr(Expr::function("math::sum", [Expr::field("orders.total")]))
                .alias("spent"),
        ])
        .from(["person", "user-archive"])
        .omit(["password"])
        .with_index(["idx_age"])
        .condition(
            Expr::field("age")
                .gte(18)
                .and(Expr::field("tags").contains("vip")),
        )
        .group(Group::by(["full_name"]))
        .order(Order::by("spent").numeric().desc())
        .order(Order::by("full_name").collate().asc())
        .limit(10)
        .start(20)
        .fetch(["friends"])
        .timeout(Duration::from_secs(5))
        .tempfiles()
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name AS full_name, math::sum(orders.total) AS spent OMIT `password` \
             FROM person, `user-archive` WITH INDEX idx_age \
             WHERE age >= $qb_0 AND tags CONTAINS $qb_1 GROUP BY full_name \
             ORDER BY spent NUMERIC DESC, full_name COLLATE ASC LIMIT 10 START 20 \
             FETCH friends TIMEOUT 5s TEMPFILES"
        );
        let expected: Vec<Value> = (1..=5)
            .rev()
            .map(|i| {
                object(&[
                    ("full_name", text(&format!("p{i:02}"))),
                    ("spent", int(i + 1)),
                ])
            })
            .collect();
        assert_eq!(rows(execute(&db, query).await?), expected);
        Ok(())
    });
}

#[test]
fn split_with_group_builds_and_the_database_rejects_it() {
    run(async {
        let db = seeded().await?;
        let query = Select::fields([Selection::field("name").alias("full_name")])
            .from("person")
            .split(["emails"])
            .group(Group::by(["full_name"]))
            .build()?;
        let error = execute(&db, query)
            .await
            .expect_err("4.0 rejects SPLIT with GROUP");
        assert!(error.to_string().contains("SPLIT"), "{error}");
        Ok(())
    });
}

#[test]
fn select_value_returns_the_values() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Field::new("name"))
            .from([person(3), person(1)])
            .build()?;
        assert_eq!(query.sql(), "SELECT VALUE name FROM $qb_0, $qb_1");
        assert_eq!(
            rows(execute(&db, query).await?),
            vec![text("p03"), text("p01")]
        );
        Ok(())
    });
}

#[test]
fn select_all_returns_every_field() {
    run(async {
        let db = seeded().await?;
        let query = Select::all()
            .from(person(100))
            .omit(["orders", "tags"])
            .build()?;
        assert_eq!(query.sql(), "SELECT * OMIT orders, tags FROM $qb_0");
        assert_eq!(
            rows(execute(&db, query).await?),
            vec![object(&[
                ("age", int(10)),
                ("id", Value::from_t(person(100))),
                ("name", text("minor")),
                ("password", text("secret")),
            ])]
        );
        Ok(())
    });
}

#[test]
fn from_only_returns_one_row_not_a_list() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Field::new("name"))
            .from_only(person(2))
            .build()?;
        assert_eq!(query.sql(), "SELECT VALUE name FROM ONLY $qb_0");
        assert_eq!(execute(&db, query).await?, text("p02"));
        Ok(())
    });
}

#[test]
fn from_only_with_two_targets_builds_and_fails_at_run_time() {
    run(async {
        let db = seeded().await?;
        let query = Select::all().from_only([person(1), person(2)]).build()?;
        assert_eq!(query.sql(), "SELECT * FROM ONLY $qb_0, $qb_1");
        let error = execute(&db, query)
            .await
            .expect_err("ONLY with two rows fails");
        assert!(
            error
                .to_string()
                .contains("Expected a single result output when using the ONLY keyword"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn with_noindex_and_a_condition_return_the_matching_rows() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Field::new("name"))
            .from("person")
            .with_noindex()
            .condition(Expr::field("age").lt(20))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM person WITH NOINDEX WHERE age < $qb_0"
        );
        let mut names = rows(execute(&db, query).await?);
        names.sort();
        assert_eq!(names, vec![text("minor"), text("p01")]);
        Ok(())
    });
}

#[test]
fn group_all_counts_every_row() {
    run(async {
        let db = seeded().await?;
        let query = Select::fields([Selection::expr(Expr::function("count", Vec::<Expr>::new()))])
            .from("person")
            .group(Group::all())
            .build()?;
        assert_eq!(query.sql(), "SELECT count() FROM person GROUP ALL");
        assert_eq!(
            rows(execute(&db, query).await?),
            vec![object(&[("count", int(27))])]
        );
        Ok(())
    });
}

#[test]
fn order_random_returns_every_row() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Field::new("id"))
            .from("person")
            .order_random()
            .build()?;
        assert_eq!(query.sql(), "SELECT VALUE id FROM person ORDER BY RAND()");
        assert_eq!(rows(execute(&db, query).await?).len(), 27);
        Ok(())
    });
}

#[test]
fn explain_returns_the_plan_instead_of_the_rows() {
    run(async {
        let db = seeded().await?;
        let query = Select::all().from("person").explain().build()?;
        assert_eq!(query.sql(), "SELECT * FROM person EXPLAIN");
        let plan = execute(&db, query).await?;
        let Value::Object(plan) = plan else {
            panic!("expected a plan object, got {plan:?}");
        };
        assert!(plan.get("operator").is_some(), "{plan:?}");
        Ok(())
    });
}

#[test]
fn a_range_target_returns_the_records_in_the_range() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Field::new("name"))
            .from(RecordId::new("person", RecordIdKeyRange::from(2..5)))
            .build()?;
        assert_eq!(query.sql(), "SELECT VALUE name FROM $qb_0");
        assert_eq!(
            rows(execute(&db, query).await?),
            vec![text("p02"), text("p03"), text("p04")]
        );
        Ok(())
    });
}

#[test]
fn limit_start_and_timeout_written_as_text_run() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Field::new("name"))
            .from("person")
            .condition(Expr::field("age").gte(18))
            .order(Order::by("name").asc())
            .limit(2)
            .start(20)
            .timeout(Duration::from_secs(5))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM person WHERE age >= $qb_0 ORDER BY name ASC \
             LIMIT 2 START 20 TIMEOUT 5s"
        );
        assert_eq!(
            rows(execute(&db, query).await?),
            vec![text("p21"), text("p22")]
        );

        let none = Select::all().from("person").limit(0).build()?;
        assert_eq!(none.sql(), "SELECT * FROM person LIMIT 0");
        assert!(rows(execute(&db, none).await?).is_empty());
        Ok(())
    });
}

#[test]
fn split_and_fetch_run() {
    run(async {
        let db = seeded().await?;
        let query = Select::fields(["name", "emails", "friends"])
            .from(person(2))
            .split(["emails"])
            .fetch(["friends"])
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name, emails, friends FROM $qb_0 SPLIT emails FETCH friends"
        );
        let result = rows(execute(&db, query).await?);
        assert_eq!(result.len(), 2);
        let Value::Object(first) = &result[0] else {
            panic!("expected an object, got {:?}", result[0]);
        };
        assert_eq!(first.get("emails"), Some(&text("a@x")));
        let Some(Value::Array(friends)) = first.get("friends") else {
            panic!("expected fetched friends in {first:?}");
        };
        let Some(Value::Object(friend)) = friends.first() else {
            panic!("expected a fetched record in {friends:?}");
        };
        assert_eq!(friend.get("name"), Some(&text("p01")));
        Ok(())
    });
}

#[test]
fn for_update_runs_and_is_rejected_with_split() {
    run(async {
        let db = seeded().await?;
        let query = Select::value(Field::new("name"))
            .from(person(2))
            .for_update()
            .build()?;
        assert_eq!(query.sql(), "SELECT VALUE name FROM $qb_0 FOR UPDATE");
        assert_eq!(rows(execute(&db, query).await?), vec![text("p02")]);

        let split = Select::fields(["emails"])
            .from(person(2))
            .split(["emails"])
            .for_update()
            .build()?;
        let error = execute(&db, split)
            .await
            .expect_err("4.0 rejects FOR UPDATE with SPLIT");
        assert!(
            error
                .to_string()
                .contains("FOR UPDATE cannot be combined with GROUP BY or SPLIT"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn version_is_bound_and_fails_on_the_memory_engine() {
    run(async {
        let db = seeded().await?;
        let datetime: Datetime = "2026-01-01T00:00:00Z".parse()?;
        let query = Select::all().from("person").version(datetime).build()?;
        assert_eq!(query.sql(), "SELECT * FROM person VERSION $qb_0");
        let error = execute(&db, query)
            .await
            .expect_err("the memory engine keeps no versions");
        assert!(
            error
                .to_string()
                .contains("does not support versioned queries"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn a_nested_select_runs_as_a_condition_and_as_a_target() {
    run(async {
        let db = seeded().await?;
        let friends_of_p03 = Select::value(Field::new("friends"))
            .from_only(person(3))
            .condition(Expr::field("age").gte(18));
        let query = Select::value(Field::new("name"))
            .from(
                Select::all()
                    .from("person")
                    .condition(Expr::field("age").lt(21)),
            )
            .condition(Expr::field("id").is_in(friends_of_p03))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM (SELECT * FROM person WHERE age < $qb_0) \
             WHERE id IN (SELECT VALUE friends FROM ONLY $qb_1 WHERE age >= $qb_2)"
        );
        assert_eq!(rows(execute(&db, query).await?), vec![text("p01")]);
        Ok(())
    });
}

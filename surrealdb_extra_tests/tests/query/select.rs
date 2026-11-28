use std::time::Duration;

use surrealdb::Surreal;
use surrealdb::engine::local::{Db, Mem};
use surrealdb::types::{Datetime, RecordId, RecordIdKeyRange, Value};
use surrealdb_extra::query::{Expr, Field, Group, Order, Query, Select, Selection};
use surrealdb_extra::table::Table;

use crate::embedded_db::{TestError, assert_variables, fetch, fresh, run};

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

fn field_of(row: &Value, name: &str) -> Value {
    match row {
        Value::Object(object) => object.get(name).cloned().unwrap_or(Value::None),
        other => panic!("expected an object, got {other:?}"),
    }
}

fn sorted(value: Value) -> Vec<Value> {
    let mut values = rows(value);
    values.sort();
    values
}

/// `alice` likes `bob` and `carol`, `bob` likes `carol`, `carol` likes no one.
async fn liking() -> Result<Surreal<Db>, TestError> {
    let db = fresh().await?;
    db.query(
        "CREATE person:alice SET name = 'alice';
         CREATE person:bob SET name = 'bob';
         CREATE person:carol SET name = 'carol';
         RELATE person:alice->likes->person:bob;
         RELATE person:alice->likes->person:carol;
         RELATE person:bob->likes->person:carol;",
    )
    .await?
    .check()?;
    Ok(db)
}

/// Adults `ann` (friend `ben`), `ben` (friends `ann`, `cat`), `dan` (no
/// friends) and `eve` (friend `dan`), and the minor `cat` (friend `ann`).
async fn friends() -> Result<Surreal<Db>, TestError> {
    let db = fresh().await?;
    db.query(
        "CREATE person:ann SET name = 'ann', age = 30, friends = [person:ben];
         CREATE person:ben SET name = 'ben', age = 25, friends = [person:ann, person:cat];
         CREATE person:cat SET name = 'cat', age = 17, friends = [person:ann];
         CREATE person:dan SET name = 'dan', age = 40, friends = [];
         CREATE person:eve SET name = 'eve', age = 22, friends = [person:dan];",
    )
    .await?
    .check()?;
    Ok(db)
}

fn named(key: &str) -> RecordId {
    RecordId::new("person", key)
}

fn link(key: &str) -> Value {
    Value::from_t(named(key))
}

#[test]
fn a_graph_path_selects_and_filters_each_rows_liked_people() {
    run(async {
        let db = liking().await?;
        let query = Select::fields([
            Selection::field("name"),
            Selection::field(
                Field::graph()
                    .outgoing("likes")
                    .outgoing("person")
                    .part("name"),
            )
            .alias("liked"),
        ])
        .from("person")
        .condition(Expr::function("count", [Expr::field(Field::graph().outgoing("likes"))]).gt(0))
        .order(Order::by("name").asc())
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name, ->likes->person.name AS liked FROM person \
             WHERE count(->likes) > $qb_0 ORDER BY name ASC"
        );
        assert_variables(&query, &[int(0)]);
        let result: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(result.len(), 2, "{result:?}");
        assert_eq!(field_of(&result[0], "name"), text("alice"));
        assert_eq!(
            sorted(field_of(&result[0], "liked")),
            vec![text("bob"), text("carol")]
        );
        assert_eq!(field_of(&result[1], "name"), text("bob"));
        assert_eq!(sorted(field_of(&result[1], "liked")), vec![text("carol")]);
        Ok(())
    });
}

#[test]
fn an_incoming_graph_path_in_the_condition_finds_who_a_person_likes() {
    run(async {
        let db = liking().await?;
        let query = Select::value(Field::new("name"))
            .from("person")
            .condition(
                Expr::field(Field::graph().incoming("likes").incoming("person"))
                    .contains(named("alice")),
            )
            .order(Order::by("name").asc())
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM person WHERE <-likes<-person CONTAINS $qb_0 \
             ORDER BY name ASC"
        );
        assert_variables(&query, &[link("alice")]);
        let names: Vec<String> = fetch(&db, query).await?;
        assert_eq!(names, vec!["bob".to_string(), "carol".to_string()]);
        Ok(())
    });
}

#[test]
fn fetch_on_a_filtered_sorted_paged_list_returns_the_friends_as_full_records() {
    run(async {
        let db = friends().await?;
        let query = Select::fields(["name", "friends"])
            .from("person")
            .condition(Expr::field("age").gte(18))
            .order(Order::by("name").asc())
            .limit(3)
            .fetch(["friends"])
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name, friends FROM person WHERE age >= $qb_0 ORDER BY name ASC \
             LIMIT 3 FETCH friends"
        );
        assert_variables(&query, &[int(18)]);
        let ann = object(&[
            ("age", int(30)),
            ("friends", Value::from_t(vec![named("ben")])),
            ("id", link("ann")),
            ("name", text("ann")),
        ]);
        let ben = object(&[
            ("age", int(25)),
            ("friends", Value::from_t(vec![named("ann"), named("cat")])),
            ("id", link("ben")),
            ("name", text("ben")),
        ]);
        let cat = object(&[
            ("age", int(17)),
            ("friends", Value::from_t(vec![named("ann")])),
            ("id", link("cat")),
            ("name", text("cat")),
        ]);
        let result: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            result,
            vec![
                object(&[("friends", Value::from_t(vec![ben])), ("name", text("ann"))]),
                object(&[
                    ("friends", Value::from_t(vec![ann, cat])),
                    ("name", text("ben")),
                ]),
                object(&[
                    ("friends", Value::from_t(Vec::<Value>::new())),
                    ("name", text("dan")),
                ]),
            ]
        );
        Ok(())
    });
}

#[test]
fn a_field_read_through_a_record_link_returns_the_linked_records_values() {
    run(async {
        let db = friends().await?;
        let query = Select::fields([
            Selection::field("name"),
            Selection::field("friends.name").alias("friend_names"),
        ])
        .from([named("ben"), named("eve")])
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name, friends.name AS friend_names FROM $qb_0, $qb_1"
        );
        assert_variables(&query, &[link("ben"), link("eve")]);
        let result: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            result,
            vec![
                object(&[
                    (
                        "friend_names",
                        Value::from_t(vec![text("ann"), text("cat")])
                    ),
                    ("name", text("ben")),
                ]),
                object(&[
                    ("friend_names", Value::from_t(vec![text("dan")])),
                    ("name", text("eve")),
                ]),
            ]
        );
        Ok(())
    });
}

#[test]
fn a_correlated_subquery_on_parent_returns_each_rows_own_orders() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE person:1 SET name = 'a';
             CREATE person:2 SET name = 'b';
             CREATE person:3 SET name = 'c';
             CREATE order:1 SET customer = person:1, total = 10;
             CREATE order:2 SET customer = person:1, total = 5;
             CREATE order:3 SET customer = person:2, total = 7;",
        )
        .await?
        .check()?;
        let orders = Select::value(Field::new("total"))
            .from("order")
            .condition(Expr::field("customer").eq(Expr::param("parent").part("id")))
            .order(Order::by("total").asc());
        let query = Select::fields([
            Selection::field("name"),
            Selection::expr(orders).alias("orders"),
        ])
        .from("person")
        .order(Order::by("name").asc())
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name, (SELECT VALUE total FROM `order` WHERE customer = $parent.id \
             ORDER BY total ASC) AS orders FROM person ORDER BY name ASC"
        );
        assert!(query.variables().is_empty());
        let result: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            result,
            vec![
                object(&[
                    ("name", text("a")),
                    ("orders", Value::from_t(vec![int(5), int(10)])),
                ]),
                object(&[("name", text("b")), ("orders", Value::from_t(vec![int(7)]))]),
                object(&[
                    ("name", text("c")),
                    ("orders", Value::from_t(Vec::<Value>::new())),
                ]),
            ]
        );
        Ok(())
    });
}

#[test]
fn group_by_two_fields_counts_and_takes_the_maximum_ordered_by_the_count() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE sale SET country = 'uk', city = 'leeds', amount = 4;
             CREATE sale SET country = 'uk', city = 'london', amount = 3;
             CREATE sale SET country = 'uk', city = 'london', amount = 9;
             CREATE sale SET country = 'uk', city = 'london', amount = 1;
             CREATE sale SET country = 'fr', city = 'paris', amount = 2;
             CREATE sale SET country = 'fr', city = 'paris', amount = 8;",
        )
        .await?
        .check()?;
        let query = Select::fields([
            Selection::field("country"),
            Selection::field("city"),
            Selection::expr(Expr::function("count", Vec::<Expr>::new())).alias("sales"),
            Selection::expr(Expr::function("math::max", [Expr::field("amount")])).alias("top"),
        ])
        .from("sale")
        .group(Group::by(["country", "city"]))
        .order(Order::by("sales").desc())
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT country, city, count() AS sales, math::max(amount) AS top FROM sale \
             GROUP BY country, city ORDER BY sales DESC"
        );
        assert!(query.variables().is_empty());
        let result: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            result,
            vec![
                object(&[
                    ("city", text("london")),
                    ("country", text("uk")),
                    ("sales", int(3)),
                    ("top", int(9)),
                ]),
                object(&[
                    ("city", text("paris")),
                    ("country", text("fr")),
                    ("sales", int(2)),
                    ("top", int(8)),
                ]),
                object(&[
                    ("city", text("leeds")),
                    ("country", text("uk")),
                    ("sales", int(1)),
                    ("top", int(4)),
                ]),
            ]
        );
        Ok(())
    });
}

#[test]
fn omit_of_a_nested_field_leaves_the_rest_of_the_object() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:1 SET name = 'a', address = { city: 'leeds', zip: 'LS1' };")
            .await?
            .check()?;
        let query = Select::all()
            .from(person(1))
            .omit(["address.zip"])
            .build()?;
        assert_eq!(query.sql(), "SELECT * OMIT address.zip FROM $qb_0");
        assert_variables(&query, &[Value::from_t(person(1))]);
        let result: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            result,
            vec![object(&[
                ("address", object(&[("city", text("leeds"))])),
                ("id", Value::from_t(person(1))),
                ("name", text("a")),
            ])]
        );
        Ok(())
    });
}

#[derive(Table)]
#[table(name = "person")]
struct Person;

#[test]
fn only_with_limit_one_renders_from_only_and_returns_one_object_not_an_array() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:1 SET name = 'a';").await?.check()?;
        let query = Person::select_all().only().limit(1).build()?;
        assert_eq!(query.sql(), "SELECT * FROM ONLY person LIMIT 1");
        assert!(query.variables().is_empty(), "{query:?}");
        let result: Value = fetch(&db, query).await?;
        assert_eq!(
            result,
            object(&[("id", Value::from_t(person(1))), ("name", text("a"))])
        );
        Ok(())
    });
}

#[test]
fn only_renders_in_grammar_order_whatever_the_call_order_and_once_when_repeated() {
    let expected = "SELECT * FROM ONLY person LIMIT 1";
    let only_first = Person::select_all().only().limit(1).build().unwrap();
    let only_last = Person::select_all().limit(1).only().build().unwrap();
    let repeated = Person::select_all().only().limit(1).only().build().unwrap();
    let after_from_only = Select::all()
        .from_only("person")
        .only()
        .limit(1)
        .build()
        .unwrap();
    for query in [only_first, only_last, repeated, after_from_only] {
        assert_eq!(query.sql(), expected);
    }
}

#[test]
fn only_over_several_rows_builds_and_the_database_rejects_it() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:1; CREATE person:2;")
            .await?
            .check()?;
        let query = Person::select_all().only().build()?;
        assert_eq!(query.sql(), "SELECT * FROM ONLY person");
        let error = fetch::<Value>(&db, query)
            .await
            .err()
            .ok_or("ONLY over two rows didn't fail")?
            .to_string();
        assert!(
            error.contains("Expected a single result output when using the ONLY keyword"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn a_graph_path_target_selects_the_reached_records_and_numbers_the_condition_after_it() {
    run(async {
        let db = liking().await?;
        let query = Select::value(Field::new("name"))
            .from(
                Expr::value(named("alice"))
                    .outgoing("likes")
                    .outgoing("person"),
            )
            .condition(Expr::field("name").ne("bob"))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM $qb_0->likes->person WHERE name != $qb_1"
        );
        assert_variables(&query, &[link("alice"), text("bob")]);
        let names: Vec<String> = fetch(&db, query).await?;
        assert_eq!(names, vec!["carol".to_string()]);

        let likers = Select::value(Field::new("name"))
            .from(
                Expr::value(named("carol"))
                    .incoming("likes")
                    .incoming("person"),
            )
            .order(Order::by("name").desc())
            .build()?;
        assert_eq!(
            likers.sql(),
            "SELECT VALUE name FROM $qb_0<-likes<-person ORDER BY name DESC"
        );
        assert_variables(&likers, &[link("carol")]);
        let names: Vec<String> = fetch(&db, likers).await?;
        assert_eq!(names, vec!["bob".to_string(), "alice".to_string()]);
        Ok(())
    });
}

/// Codes `v1`, `v2`, `v3`, `v9`, `v10` and names `adam`, `Bea`, `carl`,
/// `éli`, `fred`, so that plain text order differs from each modified order.
async fn items() -> Result<Surreal<Db>, TestError> {
    let db = fresh().await?;
    db.query(
        "CREATE item:1 SET code = 'v10', name = 'Bea';
         CREATE item:2 SET code = 'v9', name = 'adam';
         CREATE item:3 SET code = 'v2', name = 'éli';
         CREATE item:4 SET code = 'v1', name = 'carl';
         CREATE item:5 SET code = 'v3', name = 'fred';",
    )
    .await?
    .check()?;
    Ok(db)
}

async fn ordered(
    db: &Surreal<Db>, field: &str, order: Order, expected_sql: &str,
) -> Result<Vec<String>, TestError> {
    let query = Select::value(Field::new(field))
        .from("item")
        .order(order)
        .build()?;
    assert_eq!(query.sql(), expected_sql);
    assert!(query.variables().is_empty(), "{query:?}");
    fetch(db, query).await
}

#[test]
fn order_numeric_collate_and_a_function_each_sort_differently_from_plain_order() {
    run(async {
        let db = items().await?;
        let strings = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_string()).collect()
        };
        assert_eq!(
            ordered(
                &db,
                "code",
                Order::by("code").asc(),
                "SELECT VALUE code FROM item ORDER BY code ASC"
            )
            .await?,
            strings(&["v1", "v10", "v2", "v3", "v9"])
        );
        assert_eq!(
            ordered(
                &db,
                "code",
                Order::by("code").numeric().asc(),
                "SELECT VALUE code FROM item ORDER BY code NUMERIC ASC"
            )
            .await?,
            strings(&["v1", "v2", "v3", "v9", "v10"])
        );
        assert_eq!(
            ordered(
                &db,
                "code",
                Order::by("code").desc().numeric(),
                "SELECT VALUE code FROM item ORDER BY code NUMERIC DESC"
            )
            .await?,
            strings(&["v10", "v9", "v3", "v2", "v1"])
        );
        assert_eq!(
            ordered(
                &db,
                "name",
                Order::by("name").asc(),
                "SELECT VALUE name FROM item ORDER BY name ASC"
            )
            .await?,
            strings(&["Bea", "adam", "carl", "fred", "éli"])
        );
        assert_eq!(
            ordered(
                &db,
                "name",
                Order::by("name").collate().asc(),
                "SELECT VALUE name FROM item ORDER BY name COLLATE ASC"
            )
            .await?,
            strings(&["adam", "Bea", "carl", "éli", "fred"])
        );
        assert_eq!(
            ordered(
                &db,
                "name",
                Order::function("string::lowercase", [Expr::field("name")]).asc(),
                "SELECT VALUE name FROM item ORDER BY string::lowercase(name) ASC"
            )
            .await?,
            strings(&["adam", "Bea", "carl", "fred", "éli"])
        );
        Ok(())
    });
}

#[test]
fn split_over_a_filtered_table_splits_before_order_start_and_limit() {
    run(async {
        let db = seeded().await?;
        let query = Select::fields(["name", "emails"])
            .from("person")
            .condition(Expr::field("age").lt(22))
            .split(["emails"])
            .order(Order::by("emails").desc())
            .order(Order::by("name").asc())
            .limit(3)
            .start(1)
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT name, emails FROM person WHERE age < $qb_0 SPLIT emails \
             ORDER BY emails DESC, name ASC LIMIT 3 START 1"
        );
        assert_variables(&query, &[int(22)]);
        let result: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(
            result,
            vec![
                object(&[("emails", text("b@x")), ("name", text("p02"))]),
                object(&[("emails", text("b@x")), ("name", text("p03"))]),
                object(&[("emails", text("a@x")), ("name", text("p01"))]),
            ]
        );
        Ok(())
    });
}

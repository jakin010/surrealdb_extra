use std::str::FromStr;

use surrealdb::types::{
    Array, Bytes, Datetime, Decimal, Duration, Number, Object, RecordId, RecordIdKeyRange,
    SurrealValue, Table, Uuid, Value,
};
use surrealdb_extra::query::{
    Batch, Block, BuildOptions, Create, Expr, Let, Order, Query, QueryError, Raw, Select, Throw,
};

use crate::embedded_db::{TestError, fetch, fresh, run, select_value};

fn inline() -> BuildOptions {
    BuildOptions::new().inline_trusted_values()
}

fn adult() -> BuildOptions {
    BuildOptions::new().prefix("adult")
}

fn assert_reserved(built: Result<Query, QueryError>, name: &str, prefix: &str) {
    match built {
        Err(QueryError::ReservedPrefix {
            name: found_name,
            prefix: found_prefix,
            ..
        }) => assert_eq!((found_name.as_str(), found_prefix.as_str()), (name, prefix)),
        other => panic!("expected `{name}` to use the reserved `{prefix}`, got {other:?}"),
    }
}

/// One value of every kind a query can bind, each with a name.
fn values_of_every_kind() -> Result<Vec<(&'static str, Value)>, TestError> {
    let mut object = Object::new();
    object.insert("name", "Tobie");
    object.insert("odd key", 1_i64);
    object.insert("nested", vec![1.5_f64]);
    let mut object_with_table = Object::new();
    object_with_table.insert("table", Table::from("person"));
    object_with_table.insert("odd key", "it's");
    let mut object_with_number_words = Object::new();
    object_with_number_words.insert("NaN", 1_i64);
    object_with_number_words.insert("Infinity", 2_i64);
    let mut record_key_object = Object::new();
    record_key_object.insert("NaN", Table::from("person"));
    Ok(vec![
        ("true", true.into_value()),
        ("false", false.into_value()),
        ("int", 42_i64.into_value()),
        ("negative int", (-7_i64).into_value()),
        ("int max", i64::MAX.into_value()),
        ("float", 1.5_f64.into_value()),
        ("negative float", (-0.25_f64).into_value()),
        (
            "decimal",
            Value::Number(Number::Decimal(Decimal::from_str("12.345")?)),
        ),
        ("string", "Tobie".into_value()),
        ("odd string", "it's a \\ path\nnext \u{1F600}".into_value()),
        (
            "datetime",
            Datetime::from_str("2024-02-29T12:34:56.789Z")?.into_value(),
        ),
        ("duration", Duration::from_secs(90).into_value()),
        (
            "uuid",
            Uuid::from_str("0190e3b8-6c5a-7b7e-8f1f-2a3b4c5d6e7f")?.into_value(),
        ),
        ("record id", RecordId::new("person", "tobie").into_value()),
        (
            "odd record id",
            RecordId::new("person", "a-b c").into_value(),
        ),
        (
            "range record id",
            RecordId::new("person", RecordIdKeyRange::from(1..5)).into_value(),
        ),
        (
            "keyword table record id",
            RecordId::new("select", "x").into_value(),
        ),
        (
            "none table record id",
            RecordId::new("none", "x").into_value(),
        ),
        (
            "true table record id",
            RecordId::new("true", "x").into_value(),
        ),
        (
            "NaN table record id",
            RecordId::new("NaN", "x").into_value(),
        ),
        (
            "NaN key record id",
            RecordId::new("person", "NaN").into_value(),
        ),
        (
            "Infinity key record id",
            RecordId::new("person", "Infinity").into_value(),
        ),
        (
            "array key record id",
            RecordId::new(
                "t",
                Array::from(vec![
                    Table::from("person").into_value(),
                    RecordId::new("select", "x").into_value(),
                ]),
            )
            .into_value(),
        ),
        (
            "object key record id",
            RecordId::new("t", record_key_object).into_value(),
        ),
        ("array", vec![1_i64, 2, 3].into_value()),
        ("object", Value::Object(object)),
        (
            "object with NaN and Infinity keys",
            Value::Object(object_with_number_words),
        ),
        ("bytes", Bytes::from(vec![0_u8, 1, 255]).into_value()),
        ("none", Value::None),
        ("null", Value::Null),
        ("table", Table::from("person").into_value()),
        (
            "array of tables",
            Value::Array(vec![Table::from("person").into_value(), 1_i64.into_value()].into()),
        ),
        ("object with a table", Value::Object(object_with_table)),
    ])
}

#[test]
fn an_inlined_query_returns_the_same_rows_as_the_bound_one_for_every_value_kind() {
    run(async {
        let db = fresh().await?;
        for (kind, value) in values_of_every_kind()? {
            let create = Create::new(Table::from("item"))
                .set("kind", kind)
                .set("v", value)
                .build()?;
            let (sql, variables) = create.into_parts();
            db.query(sql).bind(variables).await?.check()?;
        }
        for (kind, value) in values_of_every_kind()? {
            let select = Select::value(Expr::field("kind"))
                .from("item")
                .condition(Expr::field("v").eq(value));
            let bound = select.clone().build()?;
            let inlined = select.build_with(inline())?;
            assert!(inlined.variables().is_empty(), "{kind}: {inlined:?}");
            assert!(!inlined.sql().contains('$'), "{kind}: {}", inlined.sql());
            let bound_rows: Vec<String> = fetch(&db, bound).await?;
            let inlined_rows: Vec<String> = fetch(&db, inlined.clone()).await?;
            assert_eq!(bound_rows, inlined_rows, "{kind}: {}", inlined.sql());
            assert!(
                inlined_rows.contains(&kind.to_string()),
                "{kind}: {inlined_rows:?} for {}",
                inlined.sql()
            );
        }
        Ok(())
    });
}

#[test]
fn an_inlined_table_renders_through_type_table_and_runs() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:tobie").await?.check()?;
        let query = Select::all()
            .from(Expr::value(Table::from("person")))
            .build_with(inline())?;
        assert_eq!(query.sql(), "SELECT * FROM type::table('person')");
        let rows: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(rows.len(), 1);

        let query = Expr::value(Table::from("it's")).build_with(inline())?;
        assert_eq!(query.sql(), "type::table(\"it's\")");
        Ok(())
    });
}

#[test]
fn tables_inside_an_inlined_array_or_object_render_through_type_table() {
    let mut object = Object::new();
    object.insert("a", Table::from("person"));
    object.insert("odd key", vec![Table::from("user")]);
    let query = Expr::value(Value::Object(object))
        .build_with(inline())
        .unwrap();
    assert_eq!(
        query.sql(),
        "{ a: type::table('person'), 'odd key': [type::table('user')] }"
    );
}

#[test]
fn the_inline_example_renders_the_value_into_the_text_and_runs() {
    run(async {
        let db = fresh().await?;
        let seed = Create::new(RecordId::new("person", "tobie"))
            .set("name", "Tobie")
            .build_with(inline())?;
        assert_eq!(seed.sql(), "CREATE person:tobie SET name = 'Tobie'");
        assert!(seed.variables().is_empty());
        let _: Vec<Value> = fetch(&db, seed).await?;
        let name: Option<String> = select_value(&db, "RETURN person:tobie.name").await?;
        assert_eq!(name.as_deref(), Some("Tobie"));
        Ok(())
    });
}

#[test]
fn the_prefix_example_names_the_generated_variables_after_the_prefix() {
    let fragment = Expr::field("age").gte(18).build_with(adult()).unwrap();
    assert_eq!(fragment.sql(), "age >= $adult_0");
    assert_eq!(fragment.variables().len(), 1);
    assert_eq!(
        fragment.variables().get("adult_0"),
        Some(&18_i64.into_value())
    );
}

#[test]
fn a_prefixed_fragment_runs_inside_a_query_with_the_default_prefix() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE person:1 SET age = 12, active = true;
             CREATE person:2 SET age = 30, active = true;
             CREATE person:3 SET age = 40, active = false;",
        )
        .await?
        .check()?;
        let (sql, variables) = Expr::field("age").gte(18).build_with(adult())?.into_parts();
        let mut fragment = Raw::new(sql);
        for (name, value) in variables {
            fragment = fragment.bind(name, value);
        }
        let query = Select::value(Expr::field("id"))
            .from("person")
            .condition(Expr::field("active").eq(true).and(fragment))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE id FROM person WHERE active = $qb_0 AND (age >= $adult_0)"
        );
        let ids: Vec<RecordId> = fetch(&db, query).await?;
        assert_eq!(ids, vec![RecordId::new("person", 2)]);
        Ok(())
    });
}

#[test]
fn every_value_of_a_prefixed_query_numbers_from_zero_with_the_prefix() {
    let query = Batch::new()
        .statement(Let::new("x", 1))
        .statement(
            Select::all().from("person").condition(
                Expr::field("a")
                    .eq(2)
                    .and(Expr::field("b").eq(Raw::new("$k").bind("k", 3))),
            ),
        )
        .build_with(BuildOptions::new().prefix("p"))
        .unwrap();
    assert_eq!(
        query.sql(),
        "LET $x = $p_0; SELECT * FROM person WHERE a = $p_1 AND b = ($k);"
    );
    let mut names: Vec<&String> = query.variables().iter().map(|(name, _)| name).collect();
    names.sort();
    assert_eq!(names, ["k", "p_0", "p_1"]);
}

#[test]
fn a_raw_fragment_keeps_its_own_binding_under_inline_trusted_values() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE item:1 SET v = 1; CREATE item:2 SET v = 2; CREATE item:3 SET v = 3;")
            .await?
            .check()?;
        let query = Select::value(Expr::field("v"))
            .from("item")
            .condition(
                Expr::field("v")
                    .eq(Raw::new("$k").bind("k", 1_i64))
                    .or(Expr::field("v").eq(3)),
            )
            .order(Order::by("v").asc())
            .build_with(inline())?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE v FROM item WHERE v = ($k) OR v = 3 ORDER BY v ASC"
        );
        assert_eq!(query.variables().len(), 1);
        assert_eq!(query.variables().get("k"), Some(&1_i64.into_value()));
        let values: Vec<i64> = fetch(&db, query).await?;
        assert_eq!(values, [1, 3]);
        Ok(())
    });
}

#[test]
fn expr_build_renders_a_leading_parameter_equals_without_parentheses() {
    let query = Expr::param("a").eq(1).build().unwrap();
    assert_eq!(query.sql(), "$a = $qb_0");
    assert_eq!(query.variables().get("qb_0"), Some(&1_i64.into_value()));
}

#[test]
fn raw_build_gives_its_text_and_bindings() {
    let query = Raw::new("$a + 1").bind("a", 2).build().unwrap();
    assert_eq!(query.sql(), "$a + 1");
    assert_eq!(query.variables().get("a"), Some(&2_i64.into_value()));
    let query = Raw::new("$a").bind("a", 2).build_with(inline()).unwrap();
    assert_eq!(query.variables().get("a"), Some(&2_i64.into_value()));
}

#[test]
fn names_with_the_set_prefix_are_reserved() {
    assert_reserved(
        Let::new("adult_x", 1).build_with(adult()),
        "adult_x",
        "adult_",
    );
    assert_reserved(
        Expr::param("adult_x").build_with(adult()),
        "adult_x",
        "adult_",
    );
    assert_reserved(
        Raw::new("$adult_x").bind("adult_x", 1).build_with(adult()),
        "adult_x",
        "adult_",
    );
    assert_reserved(
        Throw::new(Expr::param("adult_x")).build_with(adult()),
        "adult_x",
        "adult_",
    );
    assert_reserved(
        Select::all()
            .from("person")
            .condition(Expr::field("a").eq(Raw::new("$adult_0").bind("adult_0", 1)))
            .build_with(adult()),
        "adult_0",
        "adult_",
    );
}

#[test]
fn qb_stays_reserved_with_a_prefix_set() {
    assert_reserved(Let::new("qb_x", 1).build_with(adult()), "qb_x", "qb_");
    assert_reserved(Expr::param("qb_x").build_with(adult()), "qb_x", "qb_");
    assert_reserved(
        Raw::new("1").bind("qb_x", 1).build_with(adult()),
        "qb_x",
        "qb_",
    );
}

#[test]
fn without_a_prefix_names_like_adult_x_build() {
    Let::new("adult_x", 1).build().unwrap();
    Expr::param("adult_x").build().unwrap();
    Raw::new("$adult_x").bind("adult_x", 1).build().unwrap();
    let query = Let::new("adult_x", 1)
        .build_with(BuildOptions::new().prefix("child"))
        .unwrap();
    assert_eq!(query.sql(), "LET $adult_x = $child_0");
}

#[test]
fn the_first_reserved_name_in_the_text_is_the_error() {
    let built = Batch::new()
        .statement(Raw::new("RETURN $adult_b").bind("adult_b", 1))
        .statement(Let::new("adult_a", 1))
        .build_with(adult());
    assert_reserved(built, "adult_b", "adult_");
    let built = Batch::new()
        .statement(Let::new("adult_a", 1))
        .statement(Raw::new("RETURN $adult_b").bind("adult_b", 1))
        .build_with(adult());
    assert_reserved(built, "adult_a", "adult_");
}

#[test]
fn a_prefix_that_is_not_an_identifier_or_starts_with_qb_is_invalid() {
    for prefix in ["", "a b", "1a", "qb_x"] {
        let built = Select::all()
            .from("person")
            .build_with(BuildOptions::new().prefix(prefix));
        assert!(
            matches!(&built, Err(QueryError::InvalidPrefix { prefix: found, .. }) if found == prefix),
            "{prefix:?}: {built:?}"
        );
    }
    assert!(matches!(
        Expr::field("a").build_with(BuildOptions::new().prefix("a-b")),
        Err(QueryError::InvalidPrefix { .. })
    ));
}

#[test]
fn every_builder_takes_build_options() {
    fn sql(query: Result<Query, QueryError>) -> String {
        query.unwrap().sql().to_string()
    }
    let record = || RecordId::new("person", "tobie");
    assert_eq!(
        sql(surrealdb_extra::query::Update::new(record())
            .set("a", 1)
            .build_with(inline())),
        "UPDATE person:tobie SET a = 1"
    );
    assert_eq!(
        sql(surrealdb_extra::query::Delete::new(record()).build_with(adult())),
        "DELETE $adult_0"
    );
    assert_eq!(
        sql(surrealdb_extra::query::If::when(Expr::param("x").gt(1))
            .then(Block::new().statement(Raw::new("1")))
            .build_with(adult())),
        "IF $x > $adult_0 { 1 }"
    );
    assert_eq!(
        sql(surrealdb_extra::query::If::when(Expr::param("x"))
            .then(Block::new().statement(Raw::new("1")))
            .otherwise(Block::new().statement(Throw::new("no")))
            .build_with(inline())),
        "IF $x { 1 } ELSE { THROW 'no' }"
    );
    assert_eq!(
        sql(surrealdb_extra::query::Transaction::begin()
            .statement(Let::new("x", 1))
            .commit()
            .build_with(adult())),
        "BEGIN TRANSACTION; LET $x = $adult_0; COMMIT TRANSACTION;"
    );
}

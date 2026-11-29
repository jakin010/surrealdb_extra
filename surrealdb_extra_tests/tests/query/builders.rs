use std::fmt::Debug;

use chrono::{DateTime, Utc};
use surrealdb::types::{Datetime, Duration, RecordId, SurrealValue, Uuid};
use surrealdb_extra::query::{
    Assign, Batch, Block, Break, BuildOptions, Content, Continue, Create, Delete, Document, Edge,
    Expr, For, GraphStep, If, IfCondition, IfElse, Insert, InsertFields, InsertInto, InsertRows,
    InsertValue, Kill, Let, Live, LiveFields, NoData, OpenTransaction, Query, QueryError, Raw,
    Relate, Return, Select, SelectFields, Sleep, Statements, TableRef, Throw, Transaction, Unset,
    Update, Upsert,
};

const SECRET: &str = "hunter2";

fn account() -> RecordId {
    RecordId::new("account", "tobie")
}

fn secret_condition() -> Expr {
    Expr::field("password").eq(SECRET)
}

fn assert_redacted(name: &str, debug: &str) {
    assert!(debug.contains("<redacted>"), "{name}: {debug}");
    assert!(!debug.contains(SECRET), "{name}: {debug}");
}

#[test]
fn query_expr_and_every_builder_are_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Query>();
    assert_send_sync::<Expr>();
    assert_send_sync::<Raw>();
    assert_send_sync::<Select>();
    assert_send_sync::<SelectFields>();
    assert_send_sync::<Create>();
    assert_send_sync::<Create<surrealdb_extra::query::Assign>>();
    assert_send_sync::<Create<surrealdb_extra::query::Content>>();
    assert_send_sync::<Update<surrealdb_extra::query::NoData>>();
    assert_send_sync::<Update<surrealdb_extra::query::Assign>>();
    assert_send_sync::<Update<surrealdb_extra::query::Unset>>();
    assert_send_sync::<Update<surrealdb_extra::query::Document>>();
    assert_send_sync::<Delete>();
    assert_send_sync::<Let>();
    assert_send_sync::<If>();
    assert_send_sync::<IfCondition>();
    assert_send_sync::<IfElse>();
    assert_send_sync::<Block>();
    assert_send_sync::<Throw>();
    assert_send_sync::<Batch>();
    assert_send_sync::<Statements>();
    assert_send_sync::<OpenTransaction>();
    assert_send_sync::<Transaction>();
}

#[test]
fn query_expr_and_every_builder_are_clone() {
    fn assert_clone<T: Clone>() {}
    assert_clone::<Query>();
    assert_clone::<Expr>();
    assert_clone::<Raw>();
    assert_clone::<Select>();
    assert_clone::<SelectFields>();
    assert_clone::<Create>();
    assert_clone::<Update<surrealdb_extra::query::NoData>>();
    assert_clone::<Delete>();
    assert_clone::<Let>();
    assert_clone::<If>();
    assert_clone::<IfCondition>();
    assert_clone::<IfElse>();
    assert_clone::<Block>();
    assert_clone::<Throw>();
    assert_clone::<Batch>();
    assert_clone::<Statements>();
    assert_clone::<OpenTransaction>();
    assert_clone::<Transaction>();
}

#[test]
fn debug_of_query_expr_and_every_builder_shows_no_bound_value() -> Result<(), QueryError> {
    let raw = Raw::new("$p").bind("p", SECRET);
    let select_fields = Select::value(secret_condition());
    let select = Select::all().from("account").condition(secret_condition());
    let create = Create::new(account()).set("password", SECRET);
    let create_content = Create::new(account()).content(SECRET.to_string());
    let update = Update::new(account()).set("password", SECRET);
    let update_document = Update::new(account()).merge(SECRET.to_string());
    let delete = Delete::new(account()).condition(secret_condition());
    let r#let = Let::new("password", SECRET);
    let condition = If::when(secret_condition());
    let block = Block::new().statement(Throw::new(SECRET));
    let r#if = condition.clone().then(block.clone());
    let if_else = r#if.clone().otherwise(Expr::value(SECRET));
    let throw = Throw::new(SECRET);
    let batch = Batch::new().statement(r#let.clone());
    let open = Transaction::begin().statement(update.clone());
    let transaction = open.clone().commit();
    let query = select.clone().build()?;

    let printed: [(&str, String); 18] = [
        ("Query", format!("{query:?}")),
        ("Expr", format!("{:?}", secret_condition())),
        ("Raw", format!("{raw:?}")),
        ("Select", format!("{select:?}")),
        ("SelectFields", format!("{select_fields:?}")),
        ("Create<Assign>", format!("{create:?}")),
        ("Create<Content>", format!("{create_content:?}")),
        ("Update<Assign>", format!("{update:?}")),
        ("Update<Document>", format!("{update_document:?}")),
        ("Delete", format!("{delete:?}")),
        ("Let", format!("{let:?}")),
        ("If", format!("{if:?}")),
        ("IfCondition", format!("{condition:?}")),
        ("IfElse", format!("{if_else:?}")),
        ("Block", format!("{block:?}")),
        ("Throw", format!("{throw:?}")),
        ("Batch", format!("{batch:#?}")),
        ("OpenTransaction", format!("{open:?}")),
    ];
    for (name, debug) in &printed {
        assert_redacted(name, debug);
    }
    assert_redacted("Transaction", &format!("{transaction:#?}"));
    let statements = Statements::new()
        .statement(r#let.clone())
        .statement(throw.clone());
    assert_redacted("Statements", &format!("{statements:#?}"));
    assert_redacted(
        "Statements",
        &format!("{:?}", Statements::default().statement(update)),
    );
    Ok(())
}

#[test]
fn every_builder_builds_the_same_query_from_a_clone() -> Result<(), QueryError> {
    fn twice<T: Clone + Debug>(builder: &T, build: fn(T) -> Result<Query, QueryError>) {
        let first = build(builder.clone());
        let second = build(builder.clone());
        match (first, second) {
            (Ok(first), Ok(second)) => assert_eq!(first, second, "{builder:?}"),
            (first, second) => panic!("{builder:?} did not build: {first:?}, {second:?}"),
        }
    }
    fn in_batch<T: surrealdb_extra::query::Statement + Debug + Send + Sync + 'static>(
        statement: T,
    ) -> Result<Query, QueryError> {
        Batch::new().statement(statement).build()
    }

    let update = Update::new(account()).set("balance", 10_i64);
    let condition = If::when(Expr::field("balance").gt(5_i64));
    let block = Block::new().statement(Throw::new("too low"));
    let r#if = condition.clone().then(block.clone());

    twice(&Expr::field("age").gte(18_i64), in_batch);
    twice(&Raw::new("$p + 1").bind("p", 2_i64), in_batch);
    twice(
        &Select::all()
            .from("person")
            .condition(Expr::field("age").gte(18_i64)),
        Select::build,
    );
    twice(&Select::value(Expr::field("name")), |fields| {
        fields.from("person").build()
    });
    twice(&Create::new(account()), Create::build);
    twice(&Create::new(account()).set("name", "Tobie"), Create::build);
    twice(
        &Create::new(account()).content("document".to_string()),
        Create::build,
    );
    twice(&Update::new(account()), Update::build);
    twice(&update, Update::build);
    twice(&Update::new(account()).unset(["name"]), Update::build);
    twice(
        &Update::new(account()).merge("document".to_string()),
        Update::build,
    );
    twice(
        &Delete::new(account()).condition(Expr::field("age").lt(18_i64)),
        Delete::build,
    );
    twice(&Let::new("x", 1_i64), Let::build);
    twice(&condition, |condition| condition.then(Block::new()).build());
    twice(&r#if, If::build);
    twice(&r#if.clone().otherwise(Expr::value(1_i64)), IfElse::build);
    twice(&block, |block| If::when(true).then(block).build());
    twice(&Throw::new("failed"), Throw::build);
    twice(
        &Batch::new()
            .statement(update.clone())
            .statement(r#if.clone()),
        Batch::build,
    );
    twice(&Transaction::begin().statement(update.clone()), |open| {
        open.commit().build()
    });
    twice(
        &Transaction::begin().statement(update).cancel(),
        Transaction::build,
    );
    Ok(())
}

#[test]
fn timeout_takes_a_std_duration_and_version_a_chrono_datetime() -> Result<(), QueryError> {
    let timeout = std::time::Duration::from_millis(1500);
    let version: DateTime<Utc> = DateTime::from_timestamp(1_767_225_600, 0).unwrap_or_default();
    let query = Select::all()
        .from("person")
        .version(version)
        .timeout(timeout)
        .build()?;
    assert_eq!(
        query.sql(),
        "SELECT * FROM person VERSION $qb_0 TIMEOUT 1s500ms"
    );
    assert_eq!(
        query.variables().get("qb_0"),
        Some(&Datetime::from(version).into_value())
    );
    assert_eq!(query.variables().len(), 1);
    assert_eq!(Duration::from(timeout), Duration::from_millis(1500));

    for sql in [
        Create::new(account())
            .timeout(timeout)
            .build()?
            .sql()
            .to_owned(),
        Update::new(account())
            .timeout(timeout)
            .build()?
            .sql()
            .to_owned(),
        Delete::new(account())
            .timeout(timeout)
            .build()?
            .sql()
            .to_owned(),
    ] {
        assert!(sql.ends_with("TIMEOUT 1s500ms"), "{sql}");
    }
    Ok(())
}

#[test]
fn every_new_type_is_send_sync_clone_and_debug() {
    fn assert_traits<T: Clone + Send + Sync + Debug>() {}
    assert_traits::<Upsert<NoData>>();
    assert_traits::<Upsert<Assign>>();
    assert_traits::<Upsert<Unset>>();
    assert_traits::<Upsert<Document>>();
    assert_traits::<Insert<InsertValue>>();
    assert_traits::<Insert<InsertRows>>();
    assert_traits::<InsertInto>();
    assert_traits::<InsertFields>();
    assert_traits::<Relate<NoData>>();
    assert_traits::<Relate<Assign>>();
    assert_traits::<Relate<Content>>();
    assert_traits::<Edge>();
    assert_traits::<Return>();
    assert_traits::<For>();
    assert_traits::<Break>();
    assert_traits::<Continue>();
    assert_traits::<Sleep>();
    assert_traits::<Live>();
    assert_traits::<LiveFields>();
    assert_traits::<Kill>();
    assert_traits::<TableRef>();
    assert_traits::<GraphStep>();
    assert_traits::<BuildOptions>();
}

#[test]
fn debug_of_every_new_type_holding_a_value_shows_no_bound_value() {
    let id = Uuid::new_v4();
    let edge = Edge::from(RecordId::new("likes", SECRET));
    let step = GraphStep::from("likes").condition(secret_condition());
    let printed: [(&str, String); 16] = [
        (
            "Upsert<NoData>",
            format!("{:?}", Upsert::new(account()).condition(secret_condition())),
        ),
        (
            "Upsert<Assign>",
            format!("{:?}", Upsert::new(account()).set("password", SECRET)),
        ),
        (
            "Upsert<Unset>",
            format!(
                "{:?}",
                Upsert::new(account())
                    .unset(["a"])
                    .condition(secret_condition())
            ),
        ),
        (
            "Upsert<Document>",
            format!("{:?}", Upsert::new(account()).content(SECRET.to_string())),
        ),
        (
            "Insert<InsertValue>",
            format!("{:?}", Insert::into("account").value(SECRET)),
        ),
        (
            "Insert<InsertRows>",
            format!(
                "{:?}",
                Insert::into("account")
                    .fields(["password"])
                    .values([SECRET])
            ),
        ),
        (
            "Relate<NoData>",
            format!("{:?}", Relate::new(account(), "likes", Expr::value(SECRET))),
        ),
        (
            "Relate<Assign>",
            format!(
                "{:?}",
                Relate::new(account(), "likes", account()).set("password", SECRET)
            ),
        ),
        (
            "Relate<Content>",
            format!(
                "{:?}",
                Relate::new(account(), "likes", account()).content(SECRET.to_string())
            ),
        ),
        ("Edge", format!("{edge:?}")),
        ("Return", format!("{:?}", Return::new(SECRET))),
        (
            "For",
            format!("{:?}", For::new("n", vec![SECRET], Block::new())),
        ),
        (
            "Live",
            format!(
                "{:?}",
                Live::all().from("account").condition(secret_condition())
            ),
        ),
        (
            "LiveFields",
            format!("{:?}", Live::value(secret_condition())),
        ),
        ("Kill", format!("{:?}", Kill::new(id))),
        ("GraphStep", format!("{step:?}")),
    ];
    for (name, debug) in &printed {
        assert_redacted(name, debug);
    }
    assert!(
        !printed[14].1.contains(&id.to_string()),
        "{}",
        printed[14].1
    );
}

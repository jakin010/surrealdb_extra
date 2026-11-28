//! How long the query builder takes to build each query into a `Query`.
//!
//! Each benchmark builds its builder once and clones it outside the timed part,
//! because `build` takes `self`: only `build` is measured.

use std::hint::black_box;
use std::time::Duration;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use surrealdb_extra::query::{
    Create, Delete, Expr, Group, Insert, Order, Query, QueryError, Relate, Returning, Select,
    Selection, Transaction, Update, Upsert,
};
use surrealdb_extra::types::{RecordId, RecordIdKeyRange, object};

fn bench_build<B: Clone>(
    criterion: &mut Criterion, name: &str, builder: &B, build: fn(B) -> Result<Query, QueryError>,
) {
    let expectation = format!("the {name} builds");
    criterion.bench_function(name, |bencher| {
        bencher.iter_batched(
            || builder.clone(),
            |builder| black_box(build(builder).expect(&expectation)),
            BatchSize::SmallInput,
        );
    });
}

fn select(criterion: &mut Criterion) {
    let simple = Select::all().from("person");
    bench_build(criterion, "simple SELECT", &simple, Select::build);

    let complex = Select::fields([
        Selection::field("name").alias("full_name"),
        Selection::expr(Expr::function("math::sum", [Expr::field("orders.total")])).alias("spent"),
    ])
    .from(["person", "user-archive"])
    .omit(["password"])
    .with_index(["idx_age"])
    .condition(
        Expr::field("age")
            .gte(18)
            .and(Expr::field("tags").contains("vip")),
    )
    .split(["emails"])
    .group(Group::by(["full_name"]))
    .order(Order::by("spent").numeric().desc())
    .order(Order::by("full_name").collate().asc())
    .limit(10)
    .start(20)
    .fetch(["friends"])
    .timeout(Duration::from_secs(5))
    .explain_full();
    bench_build(criterion, "complex SELECT", &complex, Select::build);
}

fn create(criterion: &mut Criterion) {
    let simple = Create::new(RecordId::new("person", "tobie")).set("name", "Tobie");
    bench_build(criterion, "simple CREATE", &simple, Create::build);

    let complex = Create::new(RecordId::new("person", "tobie"))
        .only()
        .set("name", "Tobie")
        .set_add("tags", "new")
        .set_add_unique("seen", "home")
        .set_subtract("score", 1)
        .returning(Returning::After)
        .timeout(Duration::from_secs(2));
    bench_build(criterion, "complex CREATE", &complex, Create::build);
}

fn update(criterion: &mut Criterion) {
    let simple = Update::new("person").set("active", true);
    bench_build(criterion, "simple UPDATE", &simple, Update::build);

    let complex = Update::new(RecordId::new("person", RecordIdKeyRange::from(1..50)))
        .with_noindex()
        .merge(object! { settings: object! { theme: "dark" } })
        .condition(Expr::field("settings.theme").is_none())
        .returning(Returning::Diff)
        .timeout(Duration::from_secs(10))
        .explain();
    bench_build(criterion, "complex UPDATE", &complex, Update::build);
}

fn delete(criterion: &mut Criterion) {
    let simple = Delete::new("person");
    bench_build(criterion, "simple DELETE", &simple, Delete::build);

    let complex = Delete::new("person")
        .with_noindex()
        .condition(Expr::field("age").lt(18))
        .returning(Returning::Before)
        .timeout(Duration::from_secs(5))
        .explain();
    bench_build(criterion, "complex DELETE", &complex, Delete::build);
}

fn subqueries(criterion: &mut Criterion) {
    let query = Select::fields([Selection::expr(Expr::function(
        "count",
        [Select::value(Expr::field("test")).from("test")],
    ))
    .alias("n")])
    .from("person")
    .condition(Expr::field("test").is_in(Select::value(Expr::field("test")).from("test")));
    bench_build(criterion, "SELECT with subqueries", &query, Select::build);
}

fn transaction(criterion: &mut Criterion) {
    let query = Transaction::begin()
        .statement(Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"))
        .statement(Update::new(RecordId::new("account", "tobie")).set_subtract("balance", 100))
        .commit();
    bench_build(criterion, "transaction", &query, Transaction::build);
}

fn upsert(criterion: &mut Criterion) {
    let complex = Upsert::new([
        RecordId::new("person", "tobie"),
        RecordId::new("person", "jaime"),
    ])
    .set("name", "Tobie")
    .set_add("tags", "returning")
    .set_add_unique("seen", "home")
    .set_subtract("credits", 1)
    .condition(
        Expr::field("active")
            .eq(true)
            .and(Expr::field("credits").gt(0)),
    )
    .returning(Returning::After)
    .timeout(Duration::from_secs(5));
    bench_build(criterion, "complex UPSERT", &complex, Upsert::build);
}

fn insert(criterion: &mut Criterion) {
    let first = Insert::into("person")
        .fields(["id", "name", "age"])
        .values([Expr::value(0), Expr::value("person 0"), Expr::value(20)]);
    let rows = (1..100).fold(first, |insert, index| {
        insert.values([
            Expr::value(index),
            Expr::value(format!("person {index}")),
            Expr::value(20 + index % 50),
        ])
    });
    bench_build(criterion, "INSERT of 100 rows", &rows, Insert::build);

    let documents: Vec<_> = (0..100)
        .map(|index| object! { id: index, name: format!("person {index}"), age: 20 + index % 50 })
        .collect();
    let value = Insert::into("person").value(documents);
    bench_build(
        criterion,
        "INSERT of a 100-element array",
        &value,
        Insert::build,
    );
}

fn relate(criterion: &mut Criterion) {
    let query = Relate::new(
        RecordId::new("person", "tobie"),
        "likes",
        RecordId::new("post", "surrealdb"),
    )
    .set("since", "2024-01-01")
    .set_add("reasons", "fast")
    .returning(Returning::After)
    .timeout(Duration::from_secs(2));
    bench_build(criterion, "RELATE", &query, Relate::build);
}

criterion_group!(
    benches, select, create, update, delete, subqueries, transaction, upsert, insert, relate
);
criterion_main!(benches);

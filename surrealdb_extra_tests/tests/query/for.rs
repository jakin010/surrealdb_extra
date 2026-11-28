use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{SurrealValue, Value};
use surrealdb_extra::query::{
    Batch, Block, Break, BuildOptions, Continue, Create, Expr, For, If, Let, QueryError, Raw,
    Return, Select,
};

use crate::embedded_db::{TestError, assert_variables, fetch, fresh, run, select_value};

/// A loop that creates one `c` record with `v` set to each element.
fn create_each(iterable: impl surrealdb_extra::query::IntoExpr) -> For {
    For::new("n", iterable, Create::new("c").set("v", Expr::param("n")))
}

async fn created_values(db: &Surreal<Db>) -> Result<Vec<i64>, TestError> {
    select_value(db, "SELECT VALUE v FROM c ORDER BY v").await
}

#[test]
fn the_section_6_example_creates_the_counters_for_one_and_three() {
    run(async {
        let db = fresh().await?;
        let query = For::new(
            "n",
            vec![1, 2, 3, 4],
            Block::new()
                .statement(If::when(Expr::param("n").eq(2)).then(Continue))
                .statement(If::when(Expr::param("n").eq(4)).then(Break))
                .statement(Create::new("counter").set("amount", Expr::param("n"))),
        )
        .build()?;
        assert_eq!(
            query.sql(),
            "FOR $n IN $qb_0 { IF $n = $qb_1 { CONTINUE }; IF $n = $qb_2 { BREAK }; \
             CREATE counter SET amount = $n }"
        );
        assert_variables(
            &query,
            &[
                vec![1_i64, 2, 3, 4].into_value(),
                2_i64.into_value(),
                4_i64.into_value(),
            ],
        );
        assert_eq!(fetch::<Value>(&db, query).await?, Value::None);
        let amounts: Vec<i64> =
            select_value(&db, "SELECT VALUE amount FROM counter ORDER BY amount").await?;
        assert_eq!(amounts, vec![1, 3]);
        Ok(())
    });
}

#[test]
fn a_for_over_an_array_runs_the_body_for_each_element_and_gives_none() {
    run(async {
        let db = fresh().await?;
        assert_eq!(
            fetch::<Value>(&db, create_each(vec![1, 2, 3]).build()?).await?,
            Value::None
        );
        assert_eq!(created_values(&db).await?, vec![1, 2, 3]);
        Ok(())
    });
}

#[test]
fn a_return_in_the_body_stops_the_loop_and_becomes_the_result() {
    run(async {
        let db = fresh().await?;
        let query = For::new(
            "n",
            vec![1, 2, 3],
            Block::new()
                .statement(
                    If::when(Expr::param("n").eq(2)).then(Return::new(Expr::param("n") * 10)),
                )
                .statement(Create::new("c").set("v", Expr::param("n"))),
        )
        .build()?;
        assert_eq!(fetch::<Value>(&db, query).await?, 20_i64.into_value());
        assert_eq!(created_values(&db).await?, vec![1]);
        Ok(())
    });
}

#[test]
fn a_for_over_a_range_runs() {
    run(async {
        let db = fresh().await?;
        let query = create_each(Raw::new("1..4")).build()?;
        assert_eq!(query.sql(), "FOR $n IN 1..4 { CREATE c SET v = $n }");
        assert_eq!(fetch::<Value>(&db, query).await?, Value::None);
        assert_eq!(created_values(&db).await?, vec![1, 2, 3]);
        Ok(())
    });
}

#[test]
fn a_for_over_a_subquery_runs() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE p:1 SET v = 10; CREATE p:2 SET v = 20")
            .await?
            .check()?;
        let query = create_each(Select::value(Expr::field("v")).from("p")).build()?;
        assert_eq!(
            query.sql(),
            "FOR $n IN (SELECT VALUE v FROM p) { CREATE c SET v = $n }"
        );
        assert_eq!(fetch::<Value>(&db, query).await?, Value::None);
        assert_eq!(created_values(&db).await?, vec![10, 20]);
        Ok(())
    });
}

#[test]
fn an_empty_body_builds_and_runs() {
    run(async {
        let db = fresh().await?;
        let query = For::new("n", vec![1, 2], Block::new()).build()?;
        assert_eq!(query.sql(), "FOR $n IN $qb_0 {}");
        assert_eq!(fetch::<Value>(&db, query).await?, Value::None);
        Ok(())
    });
}

#[test]
fn an_odd_name_renders_in_backticks_and_runs() {
    run(async {
        let db = fresh().await?;
        let query = For::new(
            "odd name",
            vec![1, 2],
            Create::new("c").set("v", Expr::param("odd name")),
        )
        .build()?;
        assert_eq!(
            query.sql(),
            "FOR $`odd name` IN $qb_0 { CREATE c SET v = $`odd name` }"
        );
        fetch::<Value>(&db, query).await?;
        assert_eq!(created_values(&db).await?, vec![1, 2]);
        Ok(())
    });
}

#[test]
fn the_loop_variable_does_not_leak_past_the_loop() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(create_each(vec![1, 2]))
            .statement(Raw::new("RETURN $n"))
            .build()?;
        let (sql, variables) = query.into_parts();
        let returned: Value = db.query(sql).bind(variables).await?.check()?.take(1)?;
        assert_eq!(returned, Value::None);

        let query = Batch::new()
            .statement(Let::new("n", 99))
            .statement(create_each(vec![1, 2]))
            .statement(Raw::new("RETURN $n"))
            .build()?;
        let (sql, variables) = query.into_parts();
        let returned: Value = db.query(sql).bind(variables).await?.check()?.take(2)?;
        assert_eq!(returned, 99_i64.into_value());
        assert_eq!(created_values(&db).await?, vec![1, 1, 2, 2]);
        Ok(())
    });
}

#[test]
fn bad_loop_names_fail_to_build() {
    let named = |name: &str| For::new(name, Expr::param("list"), Block::new());
    assert!(matches!(
        named("").build(),
        Err(QueryError::EmptyName { clause: "for", .. })
    ));
    assert!(matches!(
        named("qb_x").build(),
        Err(QueryError::ReservedPrefix { name, prefix, .. }) if name == "qb_x" && prefix == "qb_"
    ));
    assert!(matches!(
        named("adult_x").build_with(BuildOptions::new().prefix("adult")),
        Err(QueryError::ReservedPrefix { name, prefix, .. })
            if name == "adult_x" && prefix == "adult_"
    ));
    assert!(matches!(
        named("auth").build(),
        Err(QueryError::ProtectedVariable { name, .. }) if name == "auth"
    ));
    assert!(matches!(
        For::new("n", Raw::new("$n").bind("n", vec![1]), Block::new()).build(),
        Err(QueryError::LetShadowsBinding { name, .. }) if name == "n"
    ));
}

#[test]
fn break_and_continue_build_alone_but_fail_outside_a_loop() {
    run(async {
        let db = fresh().await?;
        for query in [Break.build()?, Continue.build()?] {
            let sql = query.sql().to_string();
            assert!(sql == "BREAK" || sql == "CONTINUE", "{sql}");
            let (sql, variables) = query.into_parts();
            let error = db
                .query(sql)
                .bind(variables)
                .await?
                .check()
                .err()
                .ok_or("ran outside a loop")?;
            assert!(
                error
                    .to_string()
                    .contains("break or continue statement found outside of loop"),
                "{error}"
            );
        }
        Ok(())
    });
}

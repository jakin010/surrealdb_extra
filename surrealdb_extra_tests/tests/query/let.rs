use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{Kind, RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Batch, Create, Expr, Let, Order, Query, QueryError, Raw, Select, Update,
};

use crate::embedded_db::{TestError, fresh, run, select_value};

/// Runs the `LET` and then `RETURN $name` in the same query, where the
/// variable lives, and gives back what it holds.
async fn value_after(db: &Surreal<Db>, query: Query, name: &str) -> Result<Value, TestError> {
    let (sql, variables) = query.into_parts();
    let mut response = db
        .query(format!("{sql}; RETURN ${name}"))
        .bind(variables)
        .await?
        .check()?;
    Ok(response.take(1)?)
}

#[test]
fn a_bound_value_renders_with_and_without_a_kind_and_runs() {
    run(async {
        let db = fresh().await?;
        let query = Let::new("limit", 5).build()?;
        assert_eq!(query.sql(), "LET $limit = $qb_0");
        assert_eq!(query.variables().len(), 1);
        assert_eq!(query.variables().get("qb_0"), Some(&5_i64.into_value()));
        assert_eq!(value_after(&db, query, "limit").await?, 5_i64.into_value());

        let query = Let::new("limit", 5).kind(Kind::Int).build()?;
        assert_eq!(query.sql(), "LET $limit: int = $qb_0");
        assert_eq!(value_after(&db, query, "limit").await?, 5_i64.into_value());
        Ok(())
    });
}

#[test]
fn none_and_null_render_as_keywords_and_fit_their_kinds() {
    run(async {
        let db = fresh().await?;
        let query = Let::new("x", Expr::none()).kind(Kind::None).build()?;
        assert_eq!(query.sql(), "LET $x: none = NONE");
        assert!(query.variables().is_empty());
        assert_eq!(value_after(&db, query, "x").await?, Value::None);

        let query = Let::new("y", Expr::null()).kind(Kind::Null).build()?;
        assert_eq!(query.sql(), "LET $y: null = NULL");
        assert_eq!(value_after(&db, query, "y").await?, Value::Null);
        Ok(())
    });
}

#[test]
fn compound_kinds_render_as_surrealql_and_coerce_on_the_database() {
    run(async {
        let db = fresh().await?;
        db.query("CREATE person:a; CREATE person:b;")
            .await?
            .check()?;
        let person_ids = Kind::Array(Box::new(Kind::Record(vec!["person".into()])), None);
        let query = Let::new("ids", Select::value(Expr::field("id")).from("person"))
            .kind(person_ids.clone())
            .build()?;
        assert_eq!(
            query.sql(),
            "LET $ids: array<record<person>> = (SELECT VALUE id FROM person)"
        );
        assert!(query.variables().is_empty());
        let mut ids: Vec<RecordId> = Vec::from_value(value_after(&db, query, "ids").await?)?;
        ids.sort_by_key(|id| format!("{id:?}"));
        assert_eq!(
            ids,
            vec![RecordId::new("person", "a"), RecordId::new("person", "b")]
        );

        let query = Let::new("o", Expr::none())
            .kind(Kind::option(Kind::Int))
            .build()?;
        assert_eq!(query.sql(), "LET $o: none | int = NONE");
        assert_eq!(value_after(&db, query, "o").await?, Value::None);
        let query = Let::new("o", 4).kind(Kind::option(Kind::Int)).build()?;
        assert_eq!(query.sql(), "LET $o: none | int = $qb_0");
        assert_eq!(value_after(&db, query, "o").await?, 4_i64.into_value());

        let query = Let::new("v", "x")
            .kind(Kind::Either(vec![Kind::Int, Kind::String]))
            .build()?;
        assert_eq!(query.sql(), "LET $v: int | string = $qb_0");
        assert_eq!(value_after(&db, query, "v").await?, "x".into_value());

        let query = Let::new("a", vec![1_i64, 2])
            .kind(Kind::Array(Box::new(Kind::Int), None))
            .build()?;
        assert_eq!(query.sql(), "LET $a: array<int> = $qb_0");
        assert_eq!(
            value_after(&db, query, "a").await?,
            vec![1_i64, 2].into_value()
        );

        let query = Let::new("r", RecordId::new("post", 1))
            .kind(Kind::Record(vec!["person".into()]))
            .build()?;
        assert_eq!(query.sql(), "LET $r: record<person> = $qb_0");
        let error = value_after(&db, query, "r")
            .await
            .expect_err("a post is not a record<person>");
        assert!(
            error.to_string().contains("Expected `record<person>`"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn a_create_value_numbers_on_and_creates_the_record() {
    run(async {
        let db = fresh().await?;
        let tobie = RecordId::new("person", "tobie");
        let query = Let::new("user", Create::new(tobie.clone()).set("name", "Tobie")).build()?;
        assert_eq!(query.sql(), "LET $user = (CREATE $qb_0 SET name = $qb_1)");
        assert_eq!(query.variables().len(), 2);
        assert_eq!(
            query.variables().get("qb_0"),
            Some(&tobie.clone().into_value())
        );
        assert_eq!(
            query.variables().get("qb_1"),
            Some(&"Tobie".to_string().into_value())
        );

        let (sql, variables) = query.into_parts();
        db.query(sql).bind(variables).await?.check()?;

        let query = Select::value(Expr::field("name"))
            .from_only(tobie)
            .build()?;
        let (sql, variables) = query.into_parts();
        let name: Value = db.query(sql).bind(variables).await?.check()?.take(0)?;
        assert_eq!(name, "Tobie".to_string().into_value());
        Ok(())
    });
}

#[test]
fn a_keyword_name_stays_bare_and_an_odd_name_is_backticked_and_both_run() {
    run(async {
        let db = fresh().await?;
        let query = Let::new("value", 1).build()?;
        assert_eq!(query.sql(), "LET $value = $qb_0");
        assert_eq!(value_after(&db, query, "value").await?, 1_i64.into_value());

        let query = Let::new("odd name", 2).build()?;
        assert_eq!(query.sql(), "LET $`odd name` = $qb_0");
        assert_eq!(
            value_after(&db, query, "`odd name`").await?,
            2_i64.into_value()
        );
        Ok(())
    });
}

#[test]
fn each_name_rule_fails_with_a_message_naming_the_variable() {
    let error = Let::new("", 1).build().unwrap_err();
    assert!(matches!(error, QueryError::EmptyName { .. }));
    assert_eq!(error.to_string(), "empty variable name in `let`");

    let error = Let::new("qb_x", 1).build().unwrap_err();
    assert!(matches!(&error, QueryError::ReservedPrefix { prefix, .. } if prefix == "qb_"));
    assert_eq!(
        error.to_string(),
        "variable `qb_x` uses the reserved prefix `qb_`"
    );

    for name in ["access", "auth", "token", "session"] {
        let error = Let::new(name, 1).build().unwrap_err();
        assert!(matches!(error, QueryError::ProtectedVariable { .. }));
        assert_eq!(
            error.to_string(),
            format!("variable `{name}` is protected and can't be set with `LET`")
        );
    }

    let error = Let::new("x", Raw::new("$x + 1").bind("x", 1))
        .build()
        .unwrap_err();
    assert!(matches!(error, QueryError::LetShadowsBinding { .. }));
    assert_eq!(
        error.to_string(),
        "variable `x` is set by `LET` and also bound by a raw fragment"
    );
}

#[test]
fn the_database_refuses_the_protected_names_in_lower_case_only() {
    run(async {
        let db = fresh().await?;
        for name in ["access", "auth", "token", "session"] {
            let error = db
                .query(format!("LET ${name} = 1"))
                .await?
                .check()
                .unwrap_err();
            assert!(
                error.to_string().contains("is a protected variable"),
                "{name}: {error}"
            );
        }
        for name in ["Auth", "TOKEN", "sessions"] {
            let query = Let::new(name, 1).build()?;
            assert_eq!(value_after(&db, query, name).await?, 1_i64.into_value());
        }
        Ok(())
    });
}

#[test]
fn a_value_that_does_not_fit_its_kind_builds_and_the_database_refuses_it() {
    run(async {
        let db = fresh().await?;
        let query = Let::new("limit", "five").kind(Kind::Int).build()?;
        assert_eq!(query.sql(), "LET $limit: int = $qb_0");
        let (sql, variables) = query.into_parts();
        let error = db.query(sql).bind(variables).await?.check().unwrap_err();
        assert!(
            error.to_string().contains("couldn't coerce value"),
            "{error}"
        );
        Ok(())
    });
}

#[test]
fn let_is_clone_send_and_sync_and_its_debug_redacts_bound_values() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Let>();

    let statement = Let::new("password", "hunter2").kind(Kind::String);
    let debug = format!("{:?}", statement.clone());
    assert!(debug.contains("password"), "{debug}");
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(!debug.contains("hunter2"), "{debug}");
    assert_eq!(
        statement.clone().build().unwrap(),
        statement.build().unwrap()
    );
}

/// Sends the query with its variables and gives back result `index` of the
/// response, read through `$rows.<part>` so each row's part comes back in
/// order.
async fn part_of_result<T: SurrealValue>(
    db: &Surreal<Db>, query: Query, index: usize, part: &str,
) -> Result<T, TestError> {
    let (sql, variables) = query.into_parts();
    let rows: Value = db.query(sql).bind(variables).await?.check()?.take(index)?;
    let value: Value = db
        .query(format!("$rows.{part}"))
        .bind(("rows", rows))
        .await?
        .check()?
        .take(0)?;
    Ok(T::from_value(value)?)
}

fn vip_posts_newest_first() -> Batch {
    Batch::new()
        .statement(Let::new(
            "ids",
            Select::value(Expr::field("id"))
                .from("person")
                .condition(Expr::field("vip").eq(true)),
        ))
        .statement(
            Select::all()
                .from("post")
                .condition(Expr::field("author").is_in(Expr::param("ids")))
                .order(Order::by("created").desc())
                .limit(5),
        )
}

#[test]
fn a_let_holding_a_select_renders_in_parentheses_and_a_later_where_reads_it() {
    let query = vip_posts_newest_first().build().unwrap();
    assert_eq!(
        query.sql(),
        "LET $ids = (SELECT VALUE id FROM person WHERE vip = $qb_0); \
         SELECT * FROM `post` WHERE author IN $ids ORDER BY created DESC LIMIT 5;"
    );
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("qb_0"), Some(&true.into_value()));
}

#[test]
fn a_let_holding_a_select_limits_a_later_select_to_the_newest_posts_of_its_ids() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE person:a SET vip = true;
             CREATE person:b SET vip = false;
             CREATE person:c SET vip = true;
             FOR $n IN 1..=4 { CREATE type::record('post', 'a' + <string>$n) SET author = person:a, created = $n * 10 };
             FOR $n IN 1..=3 { CREATE type::record('post', 'c' + <string>$n) SET author = person:c, created = $n * 10 + 5 };
             CREATE post:b1 SET author = person:b, created = 100;",
        )
        .await?
        .check()?;
        let query = vip_posts_newest_first().build()?;
        let ids: Vec<RecordId> = part_of_result(&db, query.clone(), 1, "id").await?;
        assert_eq!(
            ids,
            ["a4", "c3", "a3", "c2", "a2"]
                .map(|key| RecordId::new("post", key))
                .to_vec()
        );
        let created: Vec<i64> = part_of_result(&db, query.clone(), 1, "created").await?;
        assert_eq!(created, vec![40, 35, 30, 25, 20]);
        let authors: Vec<RecordId> = part_of_result(&db, query, 1, "author").await?;
        assert_eq!(
            authors,
            ["a", "c", "a", "c", "a"]
                .map(|key| RecordId::new("person", key))
                .to_vec()
        );
        Ok(())
    });
}

fn mark_regulars_vip_then_list_them() -> Batch {
    Batch::new()
        .statement(Let::new(
            "promoted",
            Update::new("person")
                .set("vip", true)
                .condition(Expr::field("vip").eq(false)),
        ))
        .statement(Select::value(Expr::field("id")).from(Expr::param("promoted")))
}

#[test]
fn a_let_holding_an_update_holds_the_updated_rows_for_a_later_select() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE person:a SET vip = true;
             CREATE person:b SET vip = false;
             CREATE person:c SET vip = false;",
        )
        .await?
        .check()?;
        let query = mark_regulars_vip_then_list_them().build()?;
        assert_eq!(
            query.sql(),
            "LET $promoted = (UPDATE person SET vip = $qb_0 WHERE vip = $qb_1); \
             SELECT VALUE id FROM $promoted;"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(query.variables().get("qb_0"), Some(&true.into_value()));
        assert_eq!(query.variables().get("qb_1"), Some(&false.into_value()));

        let (sql, variables) = query.into_parts();
        let mut promoted: Vec<RecordId> = db.query(sql).bind(variables).await?.check()?.take(1)?;
        promoted.sort_by_key(|id| format!("{id:?}"));
        assert_eq!(
            promoted,
            vec![RecordId::new("person", "b"), RecordId::new("person", "c")]
        );
        let vips: Vec<bool> = select_value(&db, "SELECT VALUE vip FROM person ORDER BY id").await?;
        assert_eq!(vips, vec![true, true, true]);
        Ok(())
    });
}

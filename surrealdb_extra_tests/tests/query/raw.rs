use surrealdb::Surreal;
use surrealdb::engine::local::Db;
use surrealdb::types::{Duration, RecordId, SurrealValue, Value};
use surrealdb_extra::query::{
    Batch, Expr, Field, Order, Query, QueryError, Raw, Select, Selection, Update, escape_name, raw,
};
use surrealdb_extra::table::Table;

use crate::embedded_db::{fetch, fresh, run, select_value};

#[derive(Table)]
#[table(name = "team")]
struct Team;

/// Articles created at known offsets before now, with `views`:
/// `article:1` 10m ago (5), `article:2` 30m ago (50), `article:3` 2h ago (50),
/// `article:4` 5m ago (100), `article:5` 1m ago (20).
async fn articles() -> Result<Surreal<Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query(
        "CREATE article:1 SET created = time::now() - 10m, views = 5;
         CREATE article:2 SET created = time::now() - 30m, views = 50;
         CREATE article:3 SET created = time::now() - 2h, views = 50;
         CREATE article:4 SET created = time::now() - 5m, views = 100;
         CREATE article:5 SET created = time::now() - 1m, views = 20;",
    )
    .await?
    .check()?;
    Ok(db)
}

fn article(key: i64) -> Value {
    RecordId::new("article", key).into_value()
}

fn as_statement(fragment: Raw) -> Result<Query, QueryError> {
    Batch::new().statement(fragment).build()
}

#[test]
fn a_placeholder_binds_the_local_variable_it_names() {
    let max_age = Duration::from_secs(60);
    let query = as_statement(raw!("time::now() - {max_age}")).unwrap();
    assert_eq!(query.sql(), "time::now() - $max_age;");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(
        query.variables().get("max_age"),
        Some(&Duration::from_secs(60).into_value())
    );
}

#[test]
fn named_arguments_are_bound_in_order_of_first_use() {
    let list = vec![1_i64, 2, 3];
    let query = as_statement(raw!(
        "count({items}) > {limit}",
        limit = 10_i64,
        items = list
    ))
    .unwrap();
    assert_eq!(query.sql(), "count($items) > $limit;");
    assert_eq!(query.variables().len(), 2);
    assert_eq!(
        query.variables().get("items"),
        Some(&vec![1_i64, 2, 3].into_value())
    );
    assert_eq!(query.variables().get("limit"), Some(&10_i64.into_value()));
    assert_eq!(
        format!("{:?}", raw!("{b} {a}", a = 1, b = 2)),
        format!("{:?}", Raw::new("$b $a").bind("b", 2).bind("a", 1))
    );
}

#[test]
fn a_named_argument_wins_over_a_local_of_the_same_name() {
    let name = "local";
    let query = as_statement(raw!("{name}", name = "argument")).unwrap();
    assert_eq!(
        query.variables().get("name"),
        Some(&"argument".into_value())
    );
    assert_eq!(name, "local");
}

#[test]
fn a_placeholder_used_twice_is_bound_once() {
    let x = 4_i64;
    let fragment = raw!("{x} * {x}");
    assert_eq!(
        format!("{fragment:?}"),
        r#"Raw { text: "$x * $x", bindings: {"x": <redacted>} }"#
    );
    let query = as_statement(fragment).unwrap();
    assert_eq!(query.sql(), "$x * $x;");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("x"), Some(&4_i64.into_value()));
}

#[test]
fn doubled_braces_render_an_object_around_a_placeholder() {
    let name = "Tobie";
    let query = as_statement(raw!("RETURN {{ name: {name}, tags: [] }}")).unwrap();
    assert_eq!(query.sql(), "RETURN { name: $name, tags: [] };");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("name"), Some(&"Tobie".into_value()));
}

#[test]
fn a_placeholder_inside_literal_braces_renders_braces_around_the_parameter() {
    let x = 7_i64;
    let query = as_statement(raw!("{{{x}}}")).unwrap();
    assert_eq!(query.sql(), "{$x};");
    assert_eq!(query.variables().len(), 1);
    assert_eq!(query.variables().get("x"), Some(&7_i64.into_value()));
}

#[test]
fn text_without_placeholders_binds_nothing() {
    let query = as_statement(raw!("RETURN $parent")).unwrap();
    assert_eq!(query.sql(), "RETURN $parent;");
    assert!(query.variables().is_empty());
}

#[test]
fn the_value_is_moved_and_a_clone_keeps_it() {
    let tags = vec![String::from("a")];
    let fragment = raw!("{tags}", tags = tags.clone());
    assert_eq!(tags, ["a"]);
    let owned = String::from("moved");
    let moved = raw!("{owned}");
    assert_eq!(
        as_statement(moved).unwrap().variables().get("owned"),
        Some(&"moved".into_value())
    );
    assert_eq!(
        as_statement(fragment).unwrap().variables().get("tags"),
        Some(&vec!["a"].into_value())
    );
}

#[test]
fn a_keyword_placeholder_captures_a_raw_identifier() {
    let r#type = "admin";
    let query = as_statement(raw!("{type}")).unwrap();
    assert_eq!(query.sql(), "$type;");
    assert_eq!(query.variables().get("type"), Some(&"admin".into_value()));
}

#[test]
fn the_edition_2024_keyword_gen_captures_a_raw_identifier() {
    let r#gen = 7_i64;
    let query = as_statement(raw!("{gen}")).unwrap();
    assert_eq!(query.sql(), "$gen;");
    assert_eq!(query.variables().get("gen"), Some(&7_i64.into_value()));
}

#[test]
fn a_placeholder_shared_with_a_raw_of_another_value_fails_to_build() {
    let x = 1_i64;
    let error = Batch::new()
        .statement(Expr::field("a").eq(raw!("{x}")))
        .statement(raw!("{x}", x = 2_i64))
        .build()
        .unwrap_err();
    assert!(
        matches!(error, QueryError::ConflictingBinding { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("`x`"), "{error}");
}

#[test]
fn expanded_fragments_run_on_the_database() {
    run(async {
        let db = fresh().await?;

        let x = 6_i64;
        let product: i64 = fetch(&db, as_statement(raw!("{x} * {x}"))?).await?;
        assert_eq!(product, 36);

        let name = "Tobie";
        let document: Value = fetch(
            &db,
            as_statement(raw!("RETURN {{ name: {name}, tags: [] }}"))?,
        )
        .await?;
        let expected: Value = select_value(&db, "RETURN { name: 'Tobie', tags: [] }").await?;
        assert_eq!(document, expected);

        let block: i64 = fetch(&db, as_statement(raw!("{{{x}}}"))?).await?;
        assert_eq!(block, 6);

        let longer: bool = fetch(
            &db,
            as_statement(raw!(
                "count({items}) > {limit}",
                items = vec![1_i64, 2, 3],
                limit = 2_i64
            ))?,
        )
        .await?;
        assert!(longer);
        Ok(())
    });
}

#[test]
fn a_raw_time_window_with_a_typed_comparison_and_limit_returns_only_the_recent_rows() {
    run(async {
        let db = articles().await?;
        let max_age = Duration::from_secs(60 * 60);
        let query = Select::value(Expr::field("id"))
            .from("article")
            .condition(
                Expr::field("created")
                    .gt(raw!("time::now() - {max_age}"))
                    .and(Expr::field("views").gte(10_i64)),
            )
            .order(Order::by("views").desc())
            .limit(2)
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE id FROM article WHERE created > (time::now() - $max_age) \
             AND views >= $qb_0 ORDER BY views DESC LIMIT 2"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(
            query.variables().get("max_age"),
            Some(&Duration::from_secs(3600).into_value())
        );
        assert_eq!(query.variables().get("qb_0"), Some(&10_i64.into_value()));
        let ids: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(ids, vec![article(4), article(2)]);
        Ok(())
    });
}

#[test]
fn typed_and_raw_variables_number_together_without_clashing() {
    run(async {
        let db = articles().await?;
        let max_age = Duration::from_secs(60 * 60);
        let query = Select::value(Expr::field("id"))
            .from("article")
            .condition(
                Expr::field("views")
                    .gte(10_i64)
                    .and(Expr::field("created").gt(raw!("time::now() - {max_age}")))
                    .and(Expr::field("views").lt(raw!("{cap} * 2", cap = 50_i64)))
                    .and(Expr::field("views").ne(20_i64)),
            )
            .order(Order::by("views").desc())
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE id FROM article WHERE views >= $qb_0 \
             AND created > (time::now() - $max_age) AND views < ($cap * 2) \
             AND views != $qb_1 ORDER BY views DESC"
        );
        assert_eq!(query.variables().len(), 4);
        assert_eq!(query.variables().get("qb_0"), Some(&10_i64.into_value()));
        assert_eq!(
            query.variables().get("max_age"),
            Some(&Duration::from_secs(3600).into_value())
        );
        assert_eq!(query.variables().get("cap"), Some(&50_i64.into_value()));
        assert_eq!(query.variables().get("qb_1"), Some(&20_i64.into_value()));
        let ids: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(ids, vec![article(2)]);
        Ok(())
    });
}

#[test]
fn a_raw_set_value_in_update_is_computed_per_record() {
    run(async {
        let db = articles().await?;
        let query = Update::new("article")
            .set("score", raw!("views * {factor}", factor = 2_i64))
            .condition(Expr::field("views").gte(50_i64))
            .build()?;
        assert_eq!(
            query.sql(),
            "UPDATE article SET score = views * $factor WHERE views >= $qb_0"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(query.variables().get("factor"), Some(&2_i64.into_value()));
        assert_eq!(query.variables().get("qb_0"), Some(&50_i64.into_value()));
        let updated: Vec<Value> = fetch(&db, query).await?;
        assert_eq!(updated.len(), 3);
        let scores: Vec<Value> =
            select_value(&db, "SELECT VALUE [id, score] FROM article ORDER BY id").await?;
        let expected: Vec<Value> = select_value(
            &db,
            "RETURN [[article:1, NONE], [article:2, 100], [article:3, 100], [article:4, 200], [article:5, NONE]]",
        )
        .await?;
        assert_eq!(scores, expected);
        Ok(())
    });
}

#[test]
fn a_raw_selection_with_an_alias_returns_the_computed_field_under_the_alias() {
    run(async {
        let db = articles().await?;
        let query = Select::fields([
            Selection::field("id"),
            Selection::expr(raw!("views * {factor}", factor = 3_i64)).alias("tripled"),
        ])
        .from("article")
        .condition(Expr::field("views").lt(50_i64))
        .order(Order::by("id"))
        .build()?;
        assert_eq!(
            query.sql(),
            "SELECT id, views * $factor AS tripled FROM article WHERE views < $qb_0 ORDER BY id"
        );
        assert_eq!(query.variables().len(), 2);
        assert_eq!(query.variables().get("factor"), Some(&3_i64.into_value()));
        assert_eq!(query.variables().get("qb_0"), Some(&50_i64.into_value()));
        let rows: Vec<Value> = fetch(&db, query).await?;
        let expected: Vec<Value> = select_value(
            &db,
            "RETURN [{ id: article:1, tripled: 15 }, { id: article:5, tripled: 60 }]",
        )
        .await?;
        assert_eq!(rows, expected);
        Ok(())
    });
}

#[test]
fn a_table_shortcut_as_an_in_subquery_matches_its_records() {
    run(async {
        let db = fresh().await?;
        db.query(
            "CREATE team:red SET active = true;
             CREATE team:blue SET active = false;
             CREATE team:green SET active = true;
             CREATE member:1 SET name = 'ann', team = team:red;
             CREATE member:2 SET name = 'bob', team = team:blue;
             CREATE member:3 SET name = 'cid', team = team:green;
             CREATE member:4 SET name = 'dee', team = team:gone;",
        )
        .await?
        .check()?;
        let active_teams =
            Team::select_value(Field::new("id")).condition(Expr::field("active").eq(true));
        let query = Select::value(Expr::field("name"))
            .from("member")
            .condition(Expr::field("team").is_in(active_teams))
            .order(Order::by("name"))
            .build()?;
        assert_eq!(
            query.sql(),
            "SELECT VALUE name FROM member \
             WHERE team IN (SELECT VALUE id FROM team WHERE active = $qb_0) ORDER BY name"
        );
        assert_eq!(query.variables().len(), 1);
        assert_eq!(query.variables().get("qb_0"), Some(&true.into_value()));
        let names: Vec<String> = fetch(&db, query).await?;
        assert_eq!(names, ["ann", "cid"]);
        Ok(())
    });
}

#[test]
fn an_ident_placeholder_splices_the_name_and_binds_nothing() {
    let table = "person";
    let query = raw!("INFO FOR TABLE {table:ident}").build().unwrap();
    assert_eq!(query.sql(), "INFO FOR TABLE person");
    assert!(query.variables().is_empty());
    assert_eq!(table, "person");
}

#[test]
fn ident_placeholders_escape_as_escape_name_does() {
    for name in ["user-archive", "value", "a`b", "person"] {
        let query = raw!("SELECT * FROM {name:ident}").build().unwrap();
        assert_eq!(query.sql(), format!("SELECT * FROM {}", escape_name(name)));
    }
    let keyword = String::from("value");
    let query = raw!("{keyword:ident}").build().unwrap();
    assert_eq!(query.sql(), "`value`");
    assert_eq!(keyword, "value");
}

#[test]
fn an_ident_placeholder_takes_a_named_argument_of_any_str_type() {
    let name = String::from("user-archive");
    let query = raw!("INFO FOR TABLE {t:ident}", t = name).build().unwrap();
    assert_eq!(query.sql(), "INFO FOR TABLE `user-archive`");

    let query = raw!("INFO FOR TABLE {t:ident}", t = Team::TABLE_NAME)
        .build()
        .unwrap();
    assert_eq!(query.sql(), "INFO FOR TABLE team");
}

#[test]
fn ident_and_bound_placeholders_mix_in_one_text() {
    let table = "user-archive";
    let field = "name";
    let name = "Ana";
    let query = raw!(
        "SELECT * FROM {table:ident} WHERE {field:ident} = {name} AND {table:ident}.x = {limit}",
        limit = 3_i64
    )
    .build()
    .unwrap();
    assert_eq!(
        query.sql(),
        "SELECT * FROM `user-archive` WHERE name = $name AND `user-archive`.x = $limit"
    );
    assert_eq!(query.variables().len(), 2);
    assert_eq!(query.variables().get("name"), Some(&"Ana".into_value()));

    let x = String::from("label");
    let query = raw!("{x:ident} = {x}").build().unwrap();
    assert_eq!(query.sql(), "label = $x");
    assert_eq!(query.variables().get("x"), Some(&"label".into_value()));
}

#[test]
fn a_named_argument_spliced_and_bound_is_evaluated_once() {
    let mut calls = 0;
    let mut next = || {
        calls += 1;
        String::from("person")
    };
    let query = raw!("{t:ident} {t} {t:ident}", t = next()).build().unwrap();
    assert_eq!(query.sql(), "person $t person");
    assert_eq!(query.variables().get("t"), Some(&"person".into_value()));
    assert_eq!(calls, 1);
}

#[test]
fn an_empty_ident_name_fails_to_build_naming_raw() {
    let table = "";
    let error = raw!("INFO FOR TABLE {table:ident}").build().unwrap_err();
    assert!(
        matches!(&error, QueryError::EmptyName { clause: "raw", .. }),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "empty name in `raw`");
    assert!(matches!(
        as_statement(raw!("INFO FOR TABLE {table:ident}")),
        Err(QueryError::EmptyName { clause: "raw", .. })
    ));
}

#[test]
fn ident_placeholders_run_on_the_database() {
    run(async {
        let db = fresh().await?;
        db.query("DEFINE TABLE person; DEFINE TABLE `user-archive`; DEFINE TABLE `value`;")
            .await?
            .check()?;

        let table = "person";
        let query = raw!("INFO FOR TABLE {table:ident}").build()?;
        assert_eq!(query.sql(), "INFO FOR TABLE person");
        let info: Value = fetch(&db, query).await?;
        let expected: Value = select_value(&db, "INFO FOR TABLE person").await?;
        assert_eq!(info, expected);

        for table in ["user-archive", "value"] {
            let name = "Ana";
            let created: Vec<Value> = fetch(
                &db,
                as_statement(raw!(
                    "CREATE {table:ident} SET name = {name} RETURN VALUE name"
                ))?,
            )
            .await?;
            assert_eq!(created, vec!["Ana".into_value()]);
            let names: Vec<Value> = fetch(
                &db,
                as_statement(raw!("SELECT VALUE name FROM {table:ident}"))?,
            )
            .await?;
            assert_eq!(names, vec!["Ana".into_value()]);
        }
        Ok(())
    });
}

#[test]
fn an_ident_named_argument_may_borrow_a_temporary() {
    let query = raw!(
        "INFO FOR TABLE {t:ident}",
        t = String::from("person").as_str()
    )
    .build()
    .unwrap();
    assert_eq!(query.sql(), "INFO FOR TABLE person");
}

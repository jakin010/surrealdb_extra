use surrealdb::types::{RecordId, SurrealValue, Value, object};
use surrealdb_extra::query::{
    Batch, Block, Expr, If, Let, QueryError, Raw, Return, Select, Statements, Transaction, Update,
};

use crate::embedded_db::{assert_variables, fresh, results, run};

fn person(key: i64) -> RecordId {
    RecordId::new("person", key)
}

/// `LET $bonus = <bonus>; UPDATE person:<key> SET score += $bonus`, the
/// piece the tests reuse.
fn award(key: i64, bonus: i64) -> Statements {
    Statements::new()
        .statement(Let::new("bonus", bonus))
        .statement(
            Update::new(person(key))
                .set_add("score", Expr::param("bonus"))
                .returning(surrealdb_extra::query::Returning::value(Expr::field(
                    "score",
                ))),
        )
}

async fn seeded() -> Result<surrealdb::Surreal<surrealdb::engine::local::Db>, surrealdb::Error> {
    let db = fresh().await?;
    db.query("CREATE person:1, person:2 SET score = 0")
        .await?
        .check()?;
    Ok(db)
}

#[test]
fn a_piece_in_a_batch_renders_flat_numbers_on_and_gives_one_result_per_statement() {
    run(async {
        let db = seeded().await?;
        let query = Batch::new()
            .statement(award(1, 5))
            .statement(award(2, 7))
            .statement(Select::value(Expr::field("score")).from("person"))
            .build()?;
        assert_eq!(
            query.sql(),
            "LET $bonus = $qb_0; UPDATE $qb_1 SET score += $bonus RETURN VALUE score; \
             LET $bonus = $qb_2; UPDATE $qb_3 SET score += $bonus RETURN VALUE score; \
             SELECT VALUE score FROM person;"
        );
        assert_variables(
            &query,
            &[
                5_i64.into_value(),
                person(1).into_value(),
                7_i64.into_value(),
                person(2).into_value(),
            ],
        );
        let values = results(&db, query).await?;
        assert_eq!(values.len(), 5);
        assert_eq!(values[1], vec![5_i64].into_value());
        assert_eq!(values[3], vec![7_i64].into_value());
        assert_eq!(values[4], vec![5_i64, 7].into_value());
        Ok(())
    });
}

#[test]
fn a_piece_in_a_transaction_renders_between_begin_and_commit_and_runs() {
    run(async {
        let db = seeded().await?;
        let query = Transaction::begin()
            .statement(award(1, 5))
            .statement(Return::new(Expr::param("bonus")))
            .commit()
            .build()?;
        assert_eq!(
            query.sql(),
            "BEGIN TRANSACTION; LET $bonus = $qb_0; UPDATE $qb_1 SET score += $bonus \
             RETURN VALUE score; RETURN $bonus; COMMIT TRANSACTION;"
        );
        let values = results(&db, query).await?;
        // BEGIN, LET, UPDATE, RETURN, COMMIT: one result each.
        assert_eq!(values.len(), 5, "{values:?}");
        assert_eq!(values[2], vec![5_i64].into_value());
        assert_eq!(values[3], 5_i64.into_value());
        let score: Value = db.query("RETURN person:1.score").await?.check()?.take(0)?;
        assert_eq!(score, 5_i64.into_value());
        Ok(())
    });
}

#[test]
fn a_piece_in_an_if_block_renders_inside_the_braces_and_runs() {
    run(async {
        let db = seeded().await?;
        let query = Batch::new()
            .statement(
                If::when(Expr::param("go"))
                    .then(Block::from(award(1, 5)))
                    .otherwise(Expr::value(0)),
            )
            .build()?;
        assert_eq!(
            query.sql(),
            "IF $go { LET $bonus = $qb_0; UPDATE $qb_1 SET score += $bonus RETURN VALUE score } \
             ELSE { $qb_2 };"
        );
        let (sql, variables) = query.into_parts();
        let value: Value = db
            .query(sql)
            .bind(variables)
            .bind(("go", true))
            .await?
            .check()?
            .take(0)?;
        assert_eq!(value, vec![5_i64].into_value());
        Ok(())
    });
}

#[test]
fn nested_pieces_render_flat() {
    let query = Batch::new()
        .statement(
            Statements::new()
                .statement(award(1, 5))
                .statement(Statements::new().statement(Return::new(Expr::param("bonus")))),
        )
        .build()
        .unwrap();
    assert_eq!(
        query.sql(),
        "LET $bonus = $qb_0; UPDATE $qb_1 SET score += $bonus RETURN VALUE score; RETURN $bonus;"
    );
}

#[test]
fn an_empty_piece_fails_to_build_alone_nested_and_in_a_block() {
    let alone = Batch::new().statement(Statements::new()).build();
    let nested = Batch::new()
        .statement(award(1, 5).statement(Statements::new()))
        .build();
    let in_block = Batch::new()
        .statement(If::when(true).then(Statements::new()))
        .build();
    let in_transaction = Transaction::begin()
        .statement(Statements::default())
        .commit()
        .build();
    for built in [alone, nested, in_block, in_transaction] {
        let error = built.unwrap_err();
        assert!(
            matches!(error, QueryError::EmptyStatements { .. }),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "empty `Statements`, which needs at least one statement"
        );
    }
}

#[test]
fn a_let_in_a_piece_that_a_raw_fragment_binds_fails_in_either_order() {
    let raw = || Raw::new("RETURN $bonus").bind("bonus", 1);
    for batch in [
        Batch::new().statement(raw()).statement(award(1, 5)),
        Batch::new().statement(award(1, 5)).statement(raw()),
    ] {
        let error = batch.build().unwrap_err();
        assert!(
            matches!(&error, QueryError::LetShadowsBinding { name, .. } if name == "bonus"),
            "{error:?}"
        );
    }
}

#[test]
fn a_piece_with_a_let_twice_builds_and_the_second_wins() {
    run(async {
        let db = fresh().await?;
        let query = Batch::new()
            .statement(
                Statements::new()
                    .statement(Let::new("x", 1))
                    .statement(Let::new("x", 2)),
            )
            .statement(Return::new(object_of_x()))
            .build()?;
        assert_eq!(
            query.sql(),
            "LET $x = $qb_0; LET $x = $qb_1; RETURN { x: $x };"
        );
        let values = results(&db, query).await?;
        assert_eq!(values[2], object! { x: 2_i64 }.into_value());
        Ok(())
    });
}

fn object_of_x() -> Expr {
    Expr::object([("x", Expr::param("x"))])
}

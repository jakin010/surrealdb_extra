# SurrealDB Extra

Helpers for working with [SurrealDB](https://surrealdb.com) in Rust: a `Table` trait for your table structs, a derive that stores fieldless enums as integers, and a typed SurrealQL query builder.

It builds on [`surrealdb-types`](https://docs.rs/surrealdb-types) (the same types the SurrealDB SDK exposes as `surrealdb::types`), so it works alongside the `surrealdb` crate but doesn't require it.

## Installation

```toml
[dependencies]
surrealdb_extra = "0.16"

# To also get the enum derive and the query builder with its SDK methods:
# surrealdb_extra = { version = "0.16", features = ["repr", "surrealdb"] }
```

| Feature | Default | What it adds |
|---|---|---|
| `table` | yes | The `Table` trait and `#[derive(Table)]` |
| `repr` | no | `#[derive(SurrealValueRepr)]` for integer enums |
| `query` | no | The query builder; no new dependency |
| `surrealdb` | no | The builders' `db` and `db_transaction` methods; turns on `query` and adds the `surrealdb` 4.0 dependency, without its default features |

## Table

`#[derive(Table)]` gives a struct its table name and a helper for making record IDs.

```rust
use surrealdb_extra::table::Table;

#[derive(Table)]
struct UserProfile;            // table name: "user_profile"

#[derive(Table)]
#[table(name = "people")]
struct Person;                 // table name: "people"

assert_eq!(UserProfile::TABLE_NAME, "user_profile");

let id = Person::create_record_id("tobie");   // people:tobie
```

Without `#[table(name = "...")]`, the name is the struct name in snake_case (`HTTPServer` becomes `http_server`).

## Integer enums (`repr` feature)

`#[derive(SurrealValueRepr)]` works like [`serde_repr`](https://docs.rs/serde_repr), but for SurrealDB's `SurrealValue` trait: each variant is stored as its discriminant. No serde involved.

```rust
use surrealdb_extra::repr::SurrealValueRepr;
use surrealdb_extra::types::{Number, SurrealValue, ToSql, Value};

#[derive(Debug, PartialEq, SurrealValueRepr)]
#[repr(u8)]
enum Status {
    Inactive = 0,
    Active = 1,
    Banned = 7,
}

assert_eq!(Status::Banned.into_value(), Value::Number(Number::Int(7)));
assert_eq!(Status::from_value(Value::Number(Number::Int(1))).unwrap(), Status::Active);

// Use the kind in a schema so the database only accepts valid values:
// DEFINE FIELD status ON user TYPE 0 | 1 | 7
assert_eq!(Status::kind_of().to_sql(), "0 | 1 | 7");
```

- Supports `u8` through `u64`, `i8` through `i64`, `usize` and `isize`. Discriminants can be implicit, negative or const expressions.
- Unknown values are an error, unless you mark a fallback variant with `#[surreal_repr(other)]`.
- `#[surreal_repr(kind = "int")]` reports the type as plain `int` instead of the exact values.

## Query builder (`query` feature)

The builders in `surrealdb_extra::query` render SurrealQL text together with the variables to bind with it. Every value you pass where a value goes is bound as a variable (`$qb_0`, `$qb_1`, ...), not written into the text, so user input can't change the query. The exceptions are written as text: `NONE` and `NULL` as keywords, the `LIMIT`, `START` and `TIMEOUT` amounts, the `SLEEP` duration, values you pass to `Expr::inline`, and every value under `BuildOptions::inline_trusted_values` (see [Build options](#build-options)).

```rust
use surrealdb_extra::query::{Create, Expr, Select};
use surrealdb_extra::types::RecordId;

let query = Select::all()
    .from("person")
    .condition(Expr::field("age").gte(18))
    .build()
    .unwrap();
assert_eq!(query.sql(), "SELECT * FROM person WHERE age >= $qb_0");

let query = Create::new(RecordId::new("person", "tobie"))
    .set("name", "Tobie")
    .build()
    .unwrap();
assert_eq!(query.sql(), "CREATE $qb_0 SET name = $qb_1");

// The SQL and the variables, to send with any client:
let (sql, variables) = query.into_parts();
assert_eq!(variables.len(), 2);
```

A statement can sit inside an expression as a subquery:

```rust
use surrealdb_extra::query::{Expr, Select};

let query = Select::all()
    .from("person")
    .condition(Expr::field("test").is_in(Select::value(Expr::field("test")).from("test")))
    .build()
    .unwrap();
assert_eq!(query.sql(), "SELECT * FROM person WHERE test IN (SELECT VALUE test FROM test)");
```

With the `table` feature too, a `Table` struct has shortcuts that start a builder on its table:

```rust
use surrealdb_extra::query::{Expr, Field};
use surrealdb_extra::table::Table;

#[derive(Table)]
struct Person;

let query = Person::select_all().condition(Expr::field("age").gte(18)).build().unwrap();
assert_eq!(query.sql(), "SELECT * FROM person WHERE age >= $qb_0");

let ids = Person::select_value(Field::new("id")).build().unwrap();
assert_eq!(ids.sql(), "SELECT VALUE id FROM person");
```

### Writing records

`Upsert` has the methods of `Update`. On a table target, a `WHERE` that matches nothing creates one record. A record id that doesn't exist is created, and an existing record that fails the `WHERE` is left unchanged.

```rust
use std::time::Duration;

use surrealdb_extra::query::{Returning, Upsert};
use surrealdb_extra::types::RecordId;

let query = Upsert::new(RecordId::new("person", "tobie"))
    .set("name", "Tobie")
    .set_add("visits", 1)
    .returning(Returning::After)
    .timeout(Duration::from_secs(2))
    .build()
    .unwrap();
assert_eq!(query.sql(), "UPSERT $qb_0 SET name = $qb_1, visits += $qb_2 RETURN AFTER TIMEOUT 2s");
```

`CONTENT`, `MERGE`, `PATCH` and `REPLACE` take a value, bound as one variable, or an expression that reads the record.

```rust
use surrealdb_extra::query::{Expr, Update};
use surrealdb_extra::types::RecordId;

let query = Update::new(RecordId::new("person", "tobie"))
    .merge(Expr::object([("visits", Expr::field("visits") + 1)]))
    .build()
    .unwrap();
assert_eq!(query.sql(), "UPDATE $qb_0 MERGE { visits: visits + $qb_1 }");
```

`Insert` takes one value (an object or an array of objects) or rows of `VALUES`. In `ON DUPLICATE KEY UPDATE`, `$input` is the document being inserted.

```rust
use surrealdb_extra::query::{Expr, Insert, Returning};
use surrealdb_extra::types::object;

let query = Insert::into("person")
    .value(vec![object! { id: 1, name: "Tobie" }, object! { id: 2, name: "Jaime" }])
    .on_duplicate_set_add("visits", 1)
    .on_duplicate_set("name", Expr::param("input").part("name"))
    .returning(Returning::After)
    .build()
    .unwrap();
assert_eq!(
    query.sql(),
    "INSERT INTO person $qb_0 ON DUPLICATE KEY UPDATE visits += $qb_1, name = $input.name RETURN AFTER"
);

let query = Insert::into("person")
    .fields(["id", "name"])
    .values([Expr::value(1), Expr::value("Tobie")])
    .values([Expr::value(2), Expr::value("Jaime")])
    .ignore()
    .build()
    .unwrap();
assert_eq!(query.sql(), "INSERT IGNORE INTO person (id, name) VALUES ($qb_0, $qb_1), ($qb_2, $qb_3)");
```

`Relate` creates an edge from one record to another. The ends and the edge take a record, a parameter or a subquery.

```rust
use surrealdb_extra::query::{Expr, Relate, Returning, Select};
use surrealdb_extra::types::RecordId;

let query = Relate::new(RecordId::new("person", "tobie"), "likes", RecordId::new("article", 1))
    .set("rating", 5)
    .returning(Returning::After)
    .build()
    .unwrap();
assert_eq!(query.sql(), "RELATE $qb_0->likes->$qb_1 SET rating = $qb_2 RETURN AFTER");

let query = Relate::new(
    Expr::param("user").part("id"),
    "likes",
    Select::value(Expr::field("id")).from("article"),
)
.build()
.unwrap();
assert_eq!(query.sql(), "RELATE ($user.id)->likes->(SELECT VALUE id FROM article)");
```

### Control flow

`For` loops over an array, with `Break` and `Continue` in its body. `Return` gives a value and `Sleep` pauses.

```rust
use std::time::Duration;

use surrealdb_extra::query::{Block, Break, Continue, Create, Expr, For, If, Return, Sleep};
use surrealdb_extra::types::RecordId;

let query = For::new(
    "n",
    vec![1, 2, 3, 4],
    Block::new()
        .statement(If::when(Expr::param("n").eq(2)).then(Continue))
        .statement(If::when(Expr::param("n").eq(4)).then(Break))
        .statement(Create::new("counter").set("amount", Expr::param("n"))),
)
.build()
.unwrap();
assert_eq!(
    query.sql(),
    "FOR $n IN $qb_0 { IF $n = $qb_1 { CONTINUE }; IF $n = $qb_2 { BREAK }; \
     CREATE counter SET amount = $n }"
);

let query = Return::new(RecordId::new("person", 1)).fetch(["friend"]).build().unwrap();
assert_eq!(query.sql(), "RETURN $qb_0 FETCH friend");

let query = Sleep::new(Duration::from_millis(500)).build().unwrap();
assert_eq!(query.sql(), "SLEEP 500ms");
```

At the top level of a batch, `RETURN` is one more result and later statements still run. In an `IF` block it ends the block with its value, and in a `FOR` body it stops the loop. Inside an expression it ends the enclosing top-level statement, function body or per-row clause value, so `LET $v = IF true { RETURN 1 }` leaves `$v` as `NONE`. The builders refuse a `RETURN` in an `IF` used as a value where that gives a wrong value; an `IF` that is the whole value of a per-row clause (`SET`, `WHERE`, a `SELECT` field, a `RETURN` clause, a whole document) or of a `RETURN`, or that stands as a statement, may hold one.

```rust
use surrealdb_extra::query::{Expr, If, Let, QueryError, Return, Update};
use surrealdb_extra::types::RecordId;

let error = Let::new("v", If::when(true).then(Return::new(1))).build().unwrap_err();
assert!(matches!(error, QueryError::ReturnInValue { clause: "let", .. }));

let query = Update::new(RecordId::new("person", 1))
    .set("rank", If::when(Expr::field("score").gt(10)).then(Return::new("gold")).otherwise(Expr::value("none")))
    .build()
    .unwrap();
assert_eq!(query.sql(), "UPDATE $qb_0 SET rank = (IF score > $qb_1 { RETURN $qb_2 } ELSE { $qb_3 })");
```

### Live queries

`Live` watches a table and `Kill` stops a live query by its id. They build on their own, or go at the top level of a `Batch` or a `Transaction`, but not inside a block or a subquery.

```rust
use surrealdb_extra::query::{Expr, Kill, Live, Selection};
use surrealdb_extra::types::Uuid;

let query = Live::fields([Selection::field("name")])
    .from("person")
    .condition(Expr::field("age").gte(18))
    .fetch(["friend"])
    .build()
    .unwrap();
assert_eq!(query.sql(), "LIVE SELECT name FROM person WHERE age >= $qb_0 FETCH friend");

let query = Kill::new(Uuid::nil()).build().unwrap();
assert_eq!(query.sql(), "KILL $qb_0");
```

The table must exist when `LIVE` runs. A parameter must hold a table, as `type::table('person')` gives; a string fails.

### More expressions

`Expr::object` and `Expr::call` build objects and function calls, `nullish_or` writes `??`, `Expr::group` puts a value in parentheses, `method` and `call_method` write method calls (a keyword name such as `uppercase` renders in backticks), and `GraphStep` gives a graph step a condition, a limit or an alias.

```rust
use std::time::Duration;

use surrealdb_extra::query::{Expr, Field, GraphStep};

let query = Expr::object([
    ("code_hash", Expr::function("crypto::sha256", [Expr::param("code")])),
    ("expires_at", Expr::call("time::now") + Expr::inline(Duration::from_secs(600))),
])
.build()
.unwrap();
assert_eq!(query.sql(), "{ code_hash: crypto::sha256($code), expires_at: time::now() + 10m }");

let query = Expr::field("recovery_key_secret").nullish_or(1).build().unwrap();
assert_eq!(query.sql(), "recovery_key_secret ?? $qb_0");

// A group applies the index to the whole path; bare, it applies to each element.
let query = Expr::group(Expr::field("items").part("tags")).index(0).build().unwrap();
assert_eq!(query.sql(), "(items.tags)[0]");

let query = Expr::param("list").method("slice", [1, 3]).call_method("len").build().unwrap();
assert_eq!(query.sql(), "$list.slice($qb_0, $qb_1).len()");

let path = Field::graph()
    .outgoing(GraphStep::from("manages").condition(Expr::field("role").eq("owner")))
    .outgoing("profile")
    .part("username");
let query = Expr::from(path).build().unwrap();
assert_eq!(query.sql(), "->(manages WHERE role = $qb_0)->profile.username");
```

### Build options

`build_with` takes `BuildOptions`. A prefix names the generated variables, so fragments built on their own don't clash. `inline_trusted_values` writes every value into the text instead of binding it: never use it with user input.

```rust
use surrealdb_extra::query::{BuildOptions, Create, Expr};
use surrealdb_extra::types::RecordId;

let fragment = Expr::field("age")
    .gte(18)
    .build_with(BuildOptions::new().prefix("adult"))
    .unwrap();
assert_eq!(fragment.sql(), "age >= $adult_0");

let seed = Create::new(RecordId::new("person", "tobie"))
    .set("name", "Tobie")
    .build_with(BuildOptions::new().inline_trusted_values())
    .unwrap();
assert_eq!(seed.sql(), "CREATE person:tobie SET name = 'Tobie'");
```

### Transactions and batches

`Transaction::begin()` takes statements and ends with `commit()` or `cancel()`. The statements share one variable numbering, so their values never clash.

```rust
use surrealdb_extra::query::{Create, Transaction, Update};
use surrealdb_extra::types::RecordId;

let query = Transaction::begin()
    .statement(Create::new(RecordId::new("person", "tobie")).set("name", "Tobie"))
    .statement(Update::new(RecordId::new("account", "tobie")).set_subtract("balance", 100))
    .commit()
    .build()
    .unwrap();
assert_eq!(
    query.sql(),
    "BEGIN TRANSACTION; CREATE $qb_0 SET name = $qb_1; \
     UPDATE $qb_2 SET balance -= $qb_3; COMMIT TRANSACTION;"
);
```

`BEGIN` is a result of its own, so statement `n` (counting from 0) is result `n + 1` of the response. `Batch` sends several statements as one query without a transaction; there statement `n` is result `n`. A `LET` takes a result slot like any statement.

`Statements` keeps several statements as one piece to reuse in a batch, a transaction or a block. They render flat, share the query's numbering, and each is one result.

```rust
use surrealdb_extra::query::{Batch, Expr, Let, Select, Statements, Update};

let touch = Statements::new()
    .statement(Let::new("now", Expr::call("time::now")))
    .statement(Update::new("device").set("seen", Expr::param("now")));
let query = Batch::new().statement(touch).statement(Select::all().from("device")).build().unwrap();
assert_eq!(query.sql(), "LET $now = time::now(); UPDATE device SET seen = $now; SELECT * FROM device;");
```

### Raw fragments

For SurrealQL the builder doesn't cover, `raw!` takes a `format!`-like text whose placeholders become bound variables, never text:

```rust
use surrealdb_extra::query::{Expr, Raw, Select, escape_name, raw};
use surrealdb_extra::types::Duration;

let max_age = Duration::from_secs(60);
// The same as Raw::new("time::now() - $max_age").bind("max_age", max_age)
let fresh = Expr::field("updated_at").gt(raw!("time::now() - {max_age}"));

// A raw fragment under an operator keeps its own parentheses:
let query = Select::all().from("person").condition(fresh).build().unwrap();
assert_eq!(query.sql(), "SELECT * FROM person WHERE updated_at > (time::now() - $max_age)");

// SurrealQL's own braces are written `{{` and `}}`:
let name = "Tobie";
let document: Raw = raw!("{{ name: {name} }}");

// A name spliced with `:ident` is escaped as the builders escape names:
let table = "user-archive";
let info = raw!("INFO FOR TABLE {table:ident}").build().unwrap();
assert_eq!(info.sql(), "INFO FOR TABLE `user-archive`");
assert_eq!(escape_name("user-archive"), "`user-archive`");
```

### Running a query (`surrealdb` feature)

With the `surrealdb` feature, every builder and `Query` has a `db` method that gives the SDK query with the SQL set and the variables bound. Chain more `.query(..)` and `.bind(..)` calls before awaiting it if you need them.

```rust,no_run
use surrealdb::{Connection, Surreal};
use surrealdb_extra::query::{Expr, Select, Update};
use surrealdb_extra::types::RecordId;

async fn adult_names<C: Connection>(db: &Surreal<C>) -> surrealdb::Result<Vec<String>> {
    let query = Select::value(Expr::field("name"))
        .from("person")
        .condition(Expr::field("age").gte(18));
    let mut response = query.db(db)?.await?;
    response.take(0)
}

async fn run_built<C: Connection>(db: &Surreal<C>) -> surrealdb::Result<()> {
    let built = Select::all().from("person").build()?;
    built.db(db).await?.check()?;
    Ok(())
}

async fn pay<C: Connection>(db: &Surreal<C>) -> surrealdb::Result<()> {
    let transaction = db.clone().begin().await?;
    let query = Update::new(RecordId::new("account", "tobie")).set_subtract("balance", 100);
    query.db_transaction(&transaction)?.await?.check()?;
    transaction.commit().await?;
    Ok(())
}
```

`db_transaction` runs a builder inside an SDK transaction the same way.

### Good to know

- **`NONE` and `NULL`:** `NONE` is no value (the field is absent), `NULL` an explicit empty value. A field set to `NULL` doesn't match `IS NONE`, and an absent field doesn't match `IS NULL`. `None::<T>` renders `NONE`.
- **`ONLY`:** `ONLY` with several targets, or with a target that gives several rows, builds; SurrealDB fails at run time.
- **Chaining built queries:** every query built on its own numbers its values from `$qb_0`, so two built queries chained on one SDK call bind one value over the other. Put the builders in one `Batch` instead, or give each its own `BuildOptions::prefix`.
- **Logging:** `Debug` of a query or a builder shows each bound value as `<redacted>`. A value inlined with `Expr::inline` is part of the SQL text and does show, so never inline a secret.

```rust
use surrealdb_extra::query::{Create, Expr, Select};
use surrealdb_extra::types::RecordId;

let query = Create::new(RecordId::new("person", "tobie"))
    .set("nickname", None::<String>)
    .set("api_key", "hunter2")
    .build()
    .unwrap();
assert_eq!(query.sql(), "CREATE $qb_0 SET nickname = NONE, api_key = $qb_1");
assert!(!format!("{query:?}").contains("hunter2"));

let query = Select::all()
    .from("person")
    .condition(Expr::field("nickname").is_none())
    .build()
    .unwrap();
assert_eq!(query.sql(), "SELECT * FROM person WHERE nickname IS NONE");
```

## Types re-export

`surrealdb_extra::types` re-exports `surrealdb-types`, so you don't need `surrealdb` just for the types. They're the same items as `surrealdb::types`, so you can mix the two freely.

When you use SurrealDB's own `#[derive(SurrealValue)]` without depending on `surrealdb`, point it at the re-export:

```rust
use surrealdb_extra::types::SurrealValue;

#[derive(SurrealValue)]
#[surreal(crate = "surrealdb_extra::types")]
struct User {
    name: String,
}
```

Two quirks of SurrealDB's derive (not of this crate):

- It refers to `SurrealValue` without a path, so keep `use surrealdb_extra::types::SurrealValue;` in scope.
- For `#[surreal(untagged)]` enums whose variants use `#[surreal(value = ...)]`, it ignores `crate = ...`. Add `use surrealdb_extra::types as surrealdb_types;` in that module.

## Renamed dependency

The derives read your `Cargo.toml`, so renaming the dependency (`extra = { package = "surrealdb_extra" }`) just works. If you reach them through another crate's re-export instead, point them at it with `#[table(crate = "...")]` and `#[surreal_repr(crate = "...::types")]`.

## Documentation

See [docs.rs/surrealdb_extra](https://docs.rs/surrealdb_extra) for the full API.

## License

[MIT](https://github.com/jakin010/surrealdb_extra/blob/main/LICENSE)

## Note

surrealdb_extra is an independent crate and is not affiliated with or endorsed by SurrealDB or its developers.

# SurrealDB Extra

Helpers for working with [SurrealDB](https://surrealdb.com) in Rust: a `Table` trait for your table structs, a derive that stores fieldless enums as integers, and a typed SurrealQL query builder.

It builds on [`surrealdb-types`](https://docs.rs/surrealdb-types) (the same types the SurrealDB SDK exposes as `surrealdb::types`), so it works alongside the `surrealdb` crate but doesn't require it.

## Installation

```toml
[dependencies]
surrealdb_extra = "0.14"

# To also get the enum derive and the query builder with its SDK methods:
# surrealdb_extra = { version = "0.14", features = ["repr", "surrealdb"] }
```

| Feature | Default | What it adds |
|---|---|---|
| `table` | yes | The `Table` trait and `#[derive(Table)]` |
| `repr` | no | `#[derive(SurrealValueRepr)]` for integer enums |
| `query` | no | The query builder; no new dependency |
| `surrealdb` | no | The builders' `db` methods; turns on `query` and adds the `surrealdb` 4.0 dependency, without its default features |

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

The builders in `surrealdb_extra::query` render SurrealQL text together with the variables to bind with it. Every value you pass where a value goes is bound as a variable (`$qb_0`, `$qb_1`, ...), not written into the text, so user input can't change the query. The exceptions are written as text: `NONE` and `NULL` as keywords, the `LIMIT`, `START` and `TIMEOUT` amounts, and values you pass to `Expr::inline`.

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

### Raw fragments

For SurrealQL the builder doesn't cover, `raw!` takes a `format!`-like text whose placeholders become bound variables, never text:

```rust
use surrealdb_extra::query::{Expr, Raw, Select, raw};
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
```

### Running a query (`surrealdb` feature)

With the `surrealdb` feature, every builder and `Query` has a `db` method that gives the SDK query with the SQL set and the variables bound. Chain more `.query(..)` and `.bind(..)` calls before awaiting it if you need them.

```rust,no_run
use surrealdb::{Connection, Surreal};
use surrealdb_extra::query::{Expr, Select};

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
```

### Good to know

- **`NONE` and `NULL`:** `NONE` is no value (the field is absent), `NULL` an explicit empty value. A field set to `NULL` doesn't match `IS NONE`, and an absent field doesn't match `IS NULL`. `None::<T>` renders `NONE`.
- **`ONLY`:** `ONLY` with several targets, or with a target that gives several rows, builds; SurrealDB fails at run time.
- **Chaining built queries:** every query built on its own numbers its values from `$qb_0`, so two built queries chained on one SDK call bind one value over the other. Put the builders in one `Batch` instead.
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

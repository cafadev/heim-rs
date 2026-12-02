# heim-rs

[django-heim](../django-heim)'s contract model in Rust, on [Loco](https://loco.rs).
A business operation is a `Feature` with an explicit contract. The compiler checks every part
of it that types can express. The runtime checks the rest.

## A feature

```rust
heim::inputs! {
    pub struct UpdateTodoInputs {
        todo: i128 = integer().min_value(1),
        title: Option<String> = char().max_length(200).optional(),
        done: Option<bool> = boolean().optional(),
    }
}

impl Feature for UpdateTodo {
    type Actor = heim::Actor;
    type Inputs = UpdateTodoInputs;
    type Output = TodoItem;
    type Failure = TodoFailure;
    type Effects = NoEffects;
    const PERMISSIONS: &'static [&'static str] = &[];
    const WRITES: &'static [Write] = &[Write::update::<todos::Entity>()];
    const RULES: &'static [Rule<Self>] = &[mine_rule()];
    const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::patch("/todos/{todo}", todo_errors));

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<TodoItem, Error<TodoFailure>> { ... }
}
```

The whole example is [examples/todo/src/features/](examples/todo/src/features/), one module per feature.

## Python declaration to Rust

| django-heim | heim-rs | Checked by |
| --- | --- | --- |
| `Inputs` serializer, scalar fields | `inputs!` struct; the field's type says required or optional | compiler, then DRF rules at runtime |
| Unknown fields rejected | `unknown` issue, sorted | runtime |
| `Output` dataclass, exact class | `type Output: Serialize` | compiler |
| `permissions` with `has_perms` | `PERMISSIONS`, `Actor::has_perms` | runtime; uniqueness at compile time |
| `@rule(Failure)` returning bool | `Rule { name, failure, check }`; `check` returns `bool` | compiler |
| `Failure(code, message)` | `failures!` enum; codes valid, unique, not reserved | compiler |
| Undeclared domain failure | impossible: `execute` returns `Error<Self::Failure>` | compiler |
| `execute()` in `transaction.atomic` | one transaction per run, rolled back on any error | runtime |
| `writes = ("app.Model:verb",)` | `WRITES = &[Write::update::<Entity>()]`; the table comes from the entity | runtime SQL guard |
| `class Effects`, after commit | `type Effects` enum; `ctx.effect()` needs `&mut Ctx`, which rules never get | compiler; dispatch at runtime |
| `expose = PATCH(path, errors={...})` | `Endpoint::patch(path, errors)`; `errors` is an exhaustive `match` | compiler |
| GET has no writes or effects | `Endpoint::get` asserts it | compiler |
| 204 needs an empty Output | `Endpoint::delete_no_content` needs `Output = NoContent` | compiler |
| Every `{name}` is an input | checked when `EXPOSE` is evaluated | compiler |
| Error status in 400..499 | `ClientError::new::<410>()` | compiler |
| Two features, one method and route shape | `Api::router` refuses to build | runtime, at boot |
| `inspect_feature`, `feature_schema` | `todo task inspect_feature`, `todo task feature_schema` | runtime metadata |

[heim/src/guarantees.rs](heim/src/guarantees.rs) holds one `compile_fail` example per row the
compiler checks. Each one fails for its own reason, not a typo.

`cargo check` reports the const checks only for features listed in a
`const _: () = heim::check::<MyFeature>();` item. `cargo build` reports them for every
registered feature.

## Beyond django-heim

An app with its own users and HTTP conventions keeps the contract and brings its own caller:

- `type Actor` names who may call a feature. `heim::Actor` is django-heim's user; an app
  implements `heim::Principal` for its own (a UUID user, say) and can open the feature's
  transaction itself, for example to bind a tenant for row-level security.
- `const IGNORE_UNKNOWN: bool = true` drops undeclared inputs, as a Django REST framework
  serializer does, instead of refusing them as django-heim does.
- Every input issue carries DRF's message; `Issues::drf()` renders DRF's error body
  (`{"field": ["message"]}`, and `{"index": [...]}` for a bad list item).
- Kinds beyond django-heim's scalars, each checked against DRF 3.16: `uuid()`, `date()`,
  `decimal(max_digits, decimal_places)` and `list(child)`. `.nullable()` makes `null` a value;
  `.optional_nullable()` tells left out, `null` and a value apart for partial updates.

`Api`, the built-in HTTP adapter, answers as django-heim and takes `heim::Actor` features. An
app with another wire format calls `heim::run` from its own handlers.

## HTTP

`Api` mounts every exposed feature on one Axum fallback, inside Loco. It answers in Django REST
framework's order: content negotiation, authentication, the method, then the inputs. Status
codes and bodies match django-heim byte for byte on every recorded case.

## Run

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd examples/todo && cargo run -- db migrate && cargo run -- db seed && cargo run -- start
```

## Proof against the Python original

[examples/todo/README.md](examples/todo/README.md) explains the rust-anything recording:
298 HTTP cases taken from the Python app, replayed against the Rust build.

## Limits

- The SQL guard sees what goes through `ctx.db()`. A feature that opens its own connection
  escapes it, as raw SQL outside Django's connection escapes django-heim's.
- Integers are `i128`. Python has no limit; longer integers are `invalid` here.
- A malformed JSON body answers 400 with serde's message, not Python's.
- Effects run in process after the commit, with no retries, as in django-heim.

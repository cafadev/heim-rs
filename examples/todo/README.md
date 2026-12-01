# To-do backend on heim-rs

A Loco app whose whole HTTP API is five Heim features. It ports django-heim's
`examples/todo` and answers every recorded request the same way.

## Run it

```bash
cargo run -- db migrate
cargo run -- db seed   # alice/alice, bob/bob, and carol/carol (inactive)
cargo run -- start     # http://127.0.0.1:5150, or PORT
```

Set `TODO_DB_URL` to use another SQLite file. Read a contract with
`cargo run -- task inspect_feature feature:UpdateTodo`, or as JSON with
`cargo run -- task feature_schema feature:UpdateTodo`.

## HTTP contract

The same as the Python example. Every request needs HTTP Basic auth.

| Feature | Request | Success |
| --- | --- | --- |
| `CreateTodo` | `POST /todos` with `{"title"}` | 201 and the todo |
| `ListTodos` | `GET /todos`, optional `?done=true\|false` | 200 and `{"items": [...]}` in creation order |
| `GetTodo` | `GET /todos/{todo}` | 200 and the todo |
| `UpdateTodo` | `PATCH /todos/{todo}` with `title` and/or `done` | 200 and the todo |
| `DeleteTodo` | `DELETE /todos/{todo}` | 204, empty body |

| Case | Status | Body |
| --- | --- | --- |
| No or bad credentials | 401 | `{"detail": ...}` |
| Invalid input, unknown field, repeated query key | 400 | `error.code` `INVALID_INPUT` |
| Body or query key that repeats a path parameter | 400 | issue `path_parameter` |
| Todo missing or owned by someone else | 404 | `error.code` `TODO_NOT_FOUND` |
| Method with no feature on that path | 405 | `{"detail": ...}` |
| `Accept` without JSON | 406 | `{"detail": ...}` |
| Body that is not JSON | 415 | `{"detail": ...}` |
| Unknown path | 404 | Django's plain HTML page |

## Proof: rust-anything

`recording/` starts each app on a throwaway SQLite database with the same three users.
`rust/app-cases/` holds 298 recorded cases: 61 from `recording/cases.jsonl`, which mirrors the
Python tests and error table, and 237 traps rust-anything generated.

```bash
# Record the Python original again (needs ../django-heim with its .venv).
rust-anything app record . --http --inputs recording/cases.jsonl -- sh recording/run-python.sh

# Replay against the original, then against the Rust build.
rust-anything app replay .
cargo build --release -p todo
rust-anything app replay . --build "sh recording/run-rust.sh"
```

Both replays pass 298 of 298. The report is `rust/app-cases/replay-report.md`.

The replay is the proof of done, not `rust-anything gate` or `app lift`, which need
rust-anything's own Axum app. See [rust/DECISIONS.md](rust/DECISIONS.md).

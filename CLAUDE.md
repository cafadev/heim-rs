# heim-rs

django-heim's feature contracts in Rust on Loco. `heim/` is the library, `examples/todo/`
the port of the Python to-do example, proven against it with rust-anything.

## Commands

- `cargo test --workspace` (unit, runtime and `compile_fail` doctests)
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cd examples/todo && rust-anything app replay . --build "sh recording/run-rust.sh"`
  after `cargo build --release -p todo`: must pass every recorded case.

## Definition of done

The replay above at 100%, plus fmt, clippy and tests. `rust-anything gate` and `app lift`
do not apply to a Loco app: see `examples/todo/rust/DECISIONS.md` (ADR-001).

## Rules

- Never edit `../django-heim`; it is the reference.
- Recording runs the real Python app on a throwaway SQLite database only.
- A replay mismatch is a bug in the port, never in the cases.
- Code, comments and docs in English. Conventional Commits, no Claude attribution.
- Reports for the user are bilingual (EN/ES) HTML artifacts in `.tmp/`, never Markdown files.

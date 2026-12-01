# Decisions

## ADR-001: Replay is the proof; the app stays on Loco
Status: accepted (2026-12-01)
Context: `rust-anything gate` runs only on a unit crate made by `bridge`, and `app lift` only
on the Axum front door that `app front-door` generates. heim-rs is a Loco app written from
scratch, so both refuse it. Following their path would replace Loco with rust-anything's Axum app.
Decision: done means `rust-anything app replay . --build "sh recording/run-rust.sh"` passes
every recorded case, plus what gate checks, run by hand: `cargo fmt --check`,
`cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
Consequences: no `bridge`, `front-door`, `wire` or `lift`. A replay mismatch is a bug in the
port, never in the cases; changing a case needs the user's approval and a new ADR.

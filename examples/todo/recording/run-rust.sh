#!/bin/sh
# Start the Rust to-do API on $PORT with a fresh throwaway SQLite database.
# Same users as run-python.sh. Build first: cargo build --release -p todo.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin=${TODO_BIN:-$here/../../../target/release/todo}
TODO_DB_URL="sqlite://$(mktemp -d)/todo.sqlite?mode=rwc"
export TODO_DB_URL
cd "$here/.."
"$bin" db migrate >/dev/null
"$bin" db seed >/dev/null
exec "$bin" start --port "$PORT"

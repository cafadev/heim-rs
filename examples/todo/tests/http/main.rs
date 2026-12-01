//! HTTP tests, one module per feature slice, plus `routes` for what no slice owns.

mod common;

mod create_todo;
mod delete_todo;
mod get_todo;
mod list_todos;
mod routes;
mod update_todo;

//! One module per feature (vertical slices). Each holds its inputs, output, rules and route.
//! Adding a feature means adding a module and listing it in `features!` below.

mod create_todo;
mod delete_todo;
mod get_todo;
mod list_todos;
mod shared;
mod update_todo;

pub use create_todo::CreateTodo;
pub use delete_todo::DeleteTodo;
pub use get_todo::GetTodo;
pub use list_todos::{ListTodos, TodoList};
pub use shared::{TodoFailure, TodoItem};
pub use update_todo::UpdateTodo;

/// The catalog from one list: `api()` registers each feature and `cargo check` evaluates
/// each contract.
macro_rules! features {
    ($($feature:ty),+ $(,)?) => {
        /// Every feature, registered explicitly; nothing is scanned.
        pub fn api() -> heim::Api {
            heim::Api::new()$(.feature::<$feature>())+
        }

        const _: () = { $(heim::check::<$feature>();)+ };
    };
}

features!(CreateTodo, ListTodos, GetTodo, UpdateTodo, DeleteTodo);

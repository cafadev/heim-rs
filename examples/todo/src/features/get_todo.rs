//! GET /todos/{todo}: one of the actor's todos.

use heim::input::integer;
use heim::{Ctx, Endpoint, Error, Feature, NoEffects, Rule, Write};

use super::shared::{NamesTodo, TodoFailure, TodoItem, load, mine_rule, todo_errors};

heim::inputs! {
    pub struct GetTodoInputs {
        todo: i128 = integer().min_value(1),
    }
}

impl NamesTodo for GetTodoInputs {
    fn todo(&self) -> i128 {
        self.todo
    }
}

pub struct GetTodo;

impl Feature for GetTodo {
    type Actor = heim::Actor;
    type Inputs = GetTodoInputs;
    type Output = TodoItem;
    type Failure = TodoFailure;
    type Effects = NoEffects;
    const PERMISSIONS: &'static [&'static str] = &[];
    const WRITES: &'static [Write] = &[];
    const RULES: &'static [Rule<Self>] = &[mine_rule()];
    const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::get("/todos/{todo}", todo_errors));

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<TodoItem, Error<TodoFailure>> {
        Ok(load(ctx).await?.into())
    }
}

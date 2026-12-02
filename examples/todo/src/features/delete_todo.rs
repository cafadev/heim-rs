//! DELETE /todos/{todo}: remove one of the actor's todos; 204 without a body.

use heim::input::integer;
use heim::{Ctx, Endpoint, Error, Feature, NoContent, NoEffects, Rule, Write};
use sea_orm::EntityTrait;

use super::shared::{NamesTodo, TodoFailure, load, mine_rule, todo_errors};
use crate::models::todos;

heim::inputs! {
    pub struct DeleteTodoInputs {
        todo: i128 = integer().min_value(1),
    }
}

impl NamesTodo for DeleteTodoInputs {
    fn todo(&self) -> i128 {
        self.todo
    }
}

pub struct DeleteTodo;

impl Feature for DeleteTodo {
    type Actor = heim::Actor;
    type Inputs = DeleteTodoInputs;
    type Output = NoContent;
    type Failure = TodoFailure;
    type Effects = NoEffects;
    const PERMISSIONS: &'static [&'static str] = &[];
    const WRITES: &'static [Write] = &[Write::delete::<todos::Entity>()];
    const RULES: &'static [Rule<Self>] = &[mine_rule()];
    const EXPOSE: Option<Endpoint<Self>> =
        Some(Endpoint::delete_no_content("/todos/{todo}", todo_errors));

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<NoContent, Error<TodoFailure>> {
        let todo = load(ctx).await?;
        todos::Entity::delete_by_id(todo.id).exec(ctx.db()).await?;
        Ok(NoContent)
    }
}

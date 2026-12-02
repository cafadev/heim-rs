//! PATCH /todos/{todo}: change only the fields sent.

use heim::input::{boolean, char, integer};
use heim::{Ctx, Endpoint, Error, Feature, NoEffects, Rule, Write};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, IntoActiveModel};

use super::shared::{NamesTodo, TodoFailure, TodoItem, load, mine_rule, todo_errors};
use crate::models::todos;

heim::inputs! {
    /// Changes only the fields sent; the others keep their value.
    pub struct UpdateTodoInputs {
        todo: i128 = integer().min_value(1),
        title: Option<String> = char().max_length(200).optional(),
        done: Option<bool> = boolean().optional(),
    }
}

impl NamesTodo for UpdateTodoInputs {
    fn todo(&self) -> i128 {
        self.todo
    }
}

pub struct UpdateTodo;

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

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<TodoItem, Error<TodoFailure>> {
        let todo = load(ctx).await?;
        let (title, done) = (ctx.inputs.title.clone(), ctx.inputs.done);
        if title.is_none() && done.is_none() {
            return Ok(todo.into());
        }
        let mut changes = todo.into_active_model();
        if let Some(title) = title {
            changes.title = Set(title);
        }
        if let Some(done) = done {
            changes.done = Set(done);
        }
        Ok(changes.update(ctx.db()).await?.into())
    }
}

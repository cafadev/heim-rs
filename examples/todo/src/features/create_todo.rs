//! POST /todos: create a todo owned by the actor.

use heim::input::char;
use heim::{Ctx, Endpoint, Error, Feature, NoEffects, NoFailure, Rule, Write, no_failures};
use sea_orm::{ActiveModelTrait, ActiveValue::Set};

use super::shared::TodoItem;
use crate::models::todos;

heim::inputs! {
    pub struct CreateTodoInputs {
        title: String = char().max_length(200),
    }
}

pub struct CreateTodo;

impl Feature for CreateTodo {
    type Actor = heim::Actor;
    type Inputs = CreateTodoInputs;
    type Output = TodoItem;
    type Failure = NoFailure;
    type Effects = NoEffects;
    const PERMISSIONS: &'static [&'static str] = &[];
    const WRITES: &'static [Write] = &[Write::create::<todos::Entity>()];
    const RULES: &'static [Rule<Self>] = &[];
    const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::post_created("/todos", no_failures));

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<TodoItem, Error<NoFailure>> {
        let todo = todos::ActiveModel {
            owner_id: Set(ctx.actor.id),
            title: Set(ctx.inputs.title.clone()),
            done: Set(false),
            ..Default::default()
        };
        Ok(todo.insert(ctx.db()).await?.into())
    }
}

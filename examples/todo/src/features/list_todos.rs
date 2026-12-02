//! GET /todos: the actor's todos in creation order, optionally filtered by `done`.

use heim::input::boolean;
use heim::{Ctx, Endpoint, Error, Feature, NoEffects, NoFailure, Rule, Write, no_failures};
use sea_orm::{ColumnTrait, QueryFilter, QueryOrder};
use serde::Serialize;

use super::shared::TodoItem;
use crate::models::todos;

heim::inputs! {
    pub struct ListTodosInputs {
        done: Option<bool> = boolean().optional(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TodoList {
    pub items: Vec<TodoItem>,
}

pub struct ListTodos;

impl Feature for ListTodos {
    type Actor = heim::Actor;
    type Inputs = ListTodosInputs;
    type Output = TodoList;
    type Failure = NoFailure;
    type Effects = NoEffects;
    const PERMISSIONS: &'static [&'static str] = &[];
    const WRITES: &'static [Write] = &[];
    const RULES: &'static [Rule<Self>] = &[];
    const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::get("/todos", no_failures));

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<TodoList, Error<NoFailure>> {
        // ponytail: no pagination; add limit/cursor inputs when a list outgrows one response.
        let mut query = todos::Entity::owned_by(ctx.actor);
        if let Some(done) = ctx.inputs.done {
            query = query.filter(todos::Column::Done.eq(done));
        }
        let todos = query.order_by_asc(todos::Column::Id).all(ctx.db()).await?;
        Ok(TodoList {
            items: todos.into_iter().map(TodoItem::from).collect(),
        })
    }
}

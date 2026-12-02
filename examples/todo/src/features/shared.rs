//! What several slices use: the todo's wire shape, its one failure, and the rule that a
//! todo must be the actor's.

use heim::{Actor, BoxFuture, ClientError, Ctx, Error, Feature, Rule};
use sea_orm::{ColumnTrait, DbErr, QueryFilter, Select};
use serde::Serialize;

use crate::models::todos;

heim::failures! {
    /// Another user's todo answers exactly like a missing one, so ids reveal nothing.
    pub enum TodoFailure {
        NotFound = ("TODO_NOT_FOUND", "Todo not found."),
    }
}

pub(super) fn todo_errors(failure: TodoFailure) -> ClientError {
    match failure {
        TodoFailure::NotFound => ClientError::NOT_FOUND,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TodoItem {
    pub id: i64,
    pub title: String,
    pub done: bool,
}

impl From<todos::Model> for TodoItem {
    fn from(todo: todos::Model) -> Self {
        Self {
            id: todo.id,
            title: todo.title,
            done: todo.done,
        }
    }
}

/// Inputs that name one todo.
pub trait NamesTodo {
    fn todo(&self) -> i128;
}

/// The actor's todo with this id. An id beyond i64 names no row at all.
fn mine(todo: i128, actor: &Actor) -> Option<Select<todos::Entity>> {
    let id = i64::try_from(todo).ok()?;
    Some(todos::Entity::owned_by(actor).filter(todos::Column::Id.eq(id)))
}

async fn find_mine<F: Feature<Actor = Actor>>(
    ctx: &Ctx<'_, F>,
) -> Result<Option<todos::Model>, DbErr>
where
    F::Inputs: NamesTodo,
{
    match mine(ctx.inputs.todo(), ctx.actor) {
        Some(query) => query.one(ctx.db()).await,
        None => Ok(None),
    }
}

fn todo_must_be_mine<'c, 'a, F: Feature<Actor = Actor>>(
    ctx: &'c Ctx<'a, F>,
) -> BoxFuture<'c, Result<bool, DbErr>>
where
    F::Inputs: NamesTodo,
{
    Box::pin(async move { Ok(find_mine(ctx).await?.is_some()) })
}

/// The rule every feature on one todo starts with.
pub(super) const fn mine_rule<F: Feature<Actor = Actor, Failure = TodoFailure>>() -> Rule<F>
where
    F::Inputs: NamesTodo,
{
    Rule {
        name: "todo_must_be_mine",
        failure: TodoFailure::NotFound,
        check: todo_must_be_mine::<F>,
    }
}

/// Load the todo a rule has already found; gone since then answers like missing.
pub(super) async fn load<F: Feature<Actor = Actor, Failure = TodoFailure>>(
    ctx: &Ctx<'_, F>,
) -> Result<todos::Model, Error<TodoFailure>>
where
    F::Inputs: NamesTodo,
{
    find_mine(ctx)
        .await?
        .ok_or(Error::Failure(TodoFailure::NotFound))
}

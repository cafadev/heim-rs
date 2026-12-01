//! A to-do backend as five features. Every todo belongs to the actor who created it.

use heim::input::{boolean, char, integer};
use heim::{
    Actor, BoxFuture, ClientError, Ctx, Endpoint, Error, Feature, NoContent, NoEffects, NoFailure,
    Rule, Write, no_failures,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DbErr, EntityTrait, IntoActiveModel,
    QueryFilter, QueryOrder, Select,
};
use serde::Serialize;

use crate::models::todos;

heim::failures! {
    /// Another user's todo answers exactly like a missing one, so ids reveal nothing.
    pub enum TodoFailure {
        NotFound = ("TODO_NOT_FOUND", "Todo not found."),
    }
}

fn todo_errors(failure: TodoFailure) -> ClientError {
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
    Some(todos::Entity::find_by_id(id).filter(todos::Column::OwnerId.eq(actor.id)))
}

async fn find_mine<F: Feature>(ctx: &Ctx<'_, F>) -> Result<Option<todos::Model>, DbErr>
where
    F::Inputs: NamesTodo,
{
    match mine(ctx.inputs.todo(), ctx.actor) {
        Some(query) => query.one(ctx.db()).await,
        None => Ok(None),
    }
}

fn todo_must_be_mine<'c, 'a, F: Feature>(ctx: &'c Ctx<'a, F>) -> BoxFuture<'c, Result<bool, DbErr>>
where
    F::Inputs: NamesTodo,
{
    Box::pin(async move { Ok(find_mine(ctx).await?.is_some()) })
}

/// The rule every feature on one todo starts with.
const fn mine_rule<F: Feature<Failure = TodoFailure>>() -> Rule<F>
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
async fn load<F: Feature<Failure = TodoFailure>>(
    ctx: &Ctx<'_, F>,
) -> Result<todos::Model, Error<TodoFailure>>
where
    F::Inputs: NamesTodo,
{
    find_mine(ctx)
        .await?
        .ok_or(Error::Failure(TodoFailure::NotFound))
}

heim::inputs! {
    pub struct CreateTodoInputs {
        title: String = char().max_length(200),
    }
}

pub struct CreateTodo;

impl Feature for CreateTodo {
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
        let mut query = todos::Entity::find().filter(todos::Column::OwnerId.eq(ctx.actor.id));
        if let Some(done) = ctx.inputs.done {
            query = query.filter(todos::Column::Done.eq(done));
        }
        let todos = query.order_by_asc(todos::Column::Id).all(ctx.db()).await?;
        Ok(TodoList {
            items: todos.into_iter().map(TodoItem::from).collect(),
        })
    }
}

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

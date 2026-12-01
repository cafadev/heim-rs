//! Loco wiring. Heim owns the HTTP surface: no Loco routes and no Loco middleware.

use std::path::Path;

use async_trait::async_trait;
use heim::{Actor, Api, BoxFuture};
use loco_rs::app::{AppContext, Hooks};
use loco_rs::bgworker::Queue;
use loco_rs::boot::{BootResult, StartMode, create_app};
use loco_rs::config::Config;
use loco_rs::controller::AppRoutes;
use loco_rs::controller::middleware::MiddlewareLayer;
use loco_rs::environment::Environment;
use loco_rs::hash::{hash_password, verify_password};
use loco_rs::task::Tasks;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseConnection, DbErr, EntityTrait,
    QueryFilter,
};

use crate::features::{CreateTodo, DeleteTodo, GetTodo, ListTodos, UpdateTodo};
use crate::migration::Migrator;
use crate::models::{todos, users};
use crate::tasks::{FeatureSchema, InspectFeature};

/// The catalog: every feature is registered here, explicitly.
pub fn api() -> Api {
    Api::new()
        .feature::<CreateTodo>()
        .feature::<ListTodos>()
        .feature::<GetTodo>()
        .feature::<UpdateTodo>()
        .feature::<DeleteTodo>()
}

// `cargo check` reports a bad contract here, before any build.
const _: () = {
    heim::check::<CreateTodo>();
    heim::check::<ListTodos>();
    heim::check::<GetTodo>();
    heim::check::<UpdateTodo>();
    heim::check::<DeleteTodo>();
};

/// HTTP Basic credentials against the users table. Inactive users do not authenticate.
pub fn authenticate<'a>(
    db: &'a DatabaseConnection,
    username: &'a str,
    password: &'a str,
) -> BoxFuture<'a, Result<Option<Actor>, DbErr>> {
    Box::pin(async move {
        let user = users::Entity::find()
            .filter(users::Column::Username.eq(username))
            .one(db)
            .await?;
        Ok(user
            .filter(|u| u.is_active && verify_password(password, &u.password))
            .map(|u| Actor {
                id: u.id,
                username: u.username,
                active: true,
                superuser: false,
                permissions: Vec::new(),
            }))
    })
}

/// Demo accounts for `todo db seed`; the password is the username. carol is inactive.
pub const DEMO_USERS: [(&str, bool); 3] = [("alice", true), ("bob", true), ("carol", false)];

pub struct App;

#[async_trait]
impl Hooks for App {
    fn app_name() -> &'static str {
        env!("CARGO_CRATE_NAME")
    }

    async fn boot(
        mode: StartMode,
        environment: &Environment,
        config: Config,
    ) -> loco_rs::Result<BootResult> {
        create_app::<Self, Migrator>(mode, environment, config).await
    }

    fn routes(_ctx: &AppContext) -> AppRoutes {
        AppRoutes::empty()
    }

    async fn before_routes(_ctx: &AppContext) -> loco_rs::Result<axum::Router<AppContext>> {
        api()
            .router(authenticate)
            .map_err(|e| loco_rs::Error::Message(e.to_string()))
    }

    fn middlewares(_ctx: &AppContext) -> Vec<Box<dyn MiddlewareLayer>> {
        Vec::new()
    }

    async fn connect_workers(_ctx: &AppContext, _queue: &Queue) -> loco_rs::Result<()> {
        Ok(())
    }

    fn register_tasks(tasks: &mut Tasks) {
        tasks.register(FeatureSchema);
        tasks.register(InspectFeature);
    }

    async fn truncate(ctx: &AppContext) -> loco_rs::Result<()> {
        todos::Entity::delete_many().exec(&ctx.db).await?;
        users::Entity::delete_many().exec(&ctx.db).await?;
        Ok(())
    }

    async fn seed(ctx: &AppContext, _base: &Path) -> loco_rs::Result<()> {
        for (name, active) in DEMO_USERS {
            users::ActiveModel {
                username: Set(name.to_owned()),
                password: Set(hash_password(name)?),
                is_active: Set(active),
                ..Default::default()
            }
            .insert(&ctx.db)
            .await?;
        }
        Ok(())
    }
}

//! A booted app on its own SQLite file, with the demo users, and a client that speaks Basic auth.

use std::future::Future;
use std::path::Path;

use axum::http::Method;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use loco_rs::TestServer;
use loco_rs::app::{AppContext, Hooks};
use loco_rs::testing::request::request_with_create_db;
use sea_orm::{DatabaseConnection, EntityTrait};
use serde_json::{Value, json};
use todo::app::App;
use todo::models::todos;

pub struct Client {
    server: TestServer,
    ctx: AppContext,
}

pub struct Response {
    pub status: u16,
    pub bytes: Vec<u8>,
}

impl Response {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or(Value::Null)
    }

    pub fn code(&self) -> Value {
        self.json()["error"]["code"].clone()
    }

    pub fn issues(&self) -> Value {
        self.json()["error"]["issues"].clone()
    }
}

/// Run `test` against a fresh app. alice and bob are active users; their password is their name.
pub async fn with_app<F, Fut>(test: F)
where
    F: FnOnce(Client) -> Fut,
    Fut: Future<Output = ()>,
{
    request_with_create_db::<App, _, _>(|server, ctx| async move {
        App::seed(&ctx, Path::new(""))
            .await
            .expect("seed demo users");
        test(Client { server, ctx }).await;
    })
    .await;
}

impl Client {
    pub fn db(&self) -> &DatabaseConnection {
        &self.ctx.db
    }

    pub async fn call(
        &self,
        user: Option<&str>,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Response {
        let mut request = self.server.method(method, path);
        if let Some(user) = user {
            let credentials = STANDARD.encode(format!("{user}:{user}"));
            request = request.add_header("Authorization", format!("Basic {credentials}"));
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.await;
        Response {
            status: response.status_code().as_u16(),
            bytes: response.as_bytes().to_vec(),
        }
    }

    pub async fn get(&self, user: &str, path: &str) -> Response {
        self.call(Some(user), Method::GET, path, None).await
    }

    pub async fn post(&self, user: &str, path: &str, body: Value) -> Response {
        self.call(Some(user), Method::POST, path, Some(body)).await
    }

    pub async fn patch(&self, user: &str, path: &str, body: Value) -> Response {
        self.call(Some(user), Method::PATCH, path, Some(body)).await
    }

    pub async fn delete(&self, user: &str, path: &str) -> Response {
        self.call(Some(user), Method::DELETE, path, None).await
    }

    /// POST /todos as `user`; the new todo's id.
    pub async fn create(&self, user: &str, title: &str) -> i64 {
        let response = self.post(user, "/todos", json!({ "title": title })).await;
        assert_eq!(response.status, 201);
        response.json()["id"].as_i64().expect("an id")
    }

    pub async fn todos(&self) -> Vec<todos::Model> {
        todos::Entity::find()
            .all(self.db())
            .await
            .expect("read todos")
    }
}

//! What no single slice owns: authentication and methods without a feature.

use axum::http::Method;
use serde_json::json;

use crate::common::with_app;

#[tokio::test]
async fn methods_without_a_feature_are_405() {
    with_app(|app| async move {
        let todo = app.create("alice", "Buy milk").await;
        let put = app
            .call(
                Some("alice"),
                Method::PUT,
                &format!("/todos/{todo}"),
                Some(json!({"title": "x"})),
            )
            .await;
        assert_eq!(put.status, 405);
        assert_eq!(app.delete("alice", "/todos").await.status, 405);
    })
    .await;
}

#[tokio::test]
async fn anonymous_requests_are_401() {
    with_app(|app| async move {
        assert_eq!(
            app.call(None, Method::GET, "/todos", None).await.status,
            401
        );
    })
    .await;
}

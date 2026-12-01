use serde_json::{Value, json};

use crate::common::with_app;

fn titles(body: Value) -> Vec<String> {
    body["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|i| i["title"].as_str().unwrap_or("").to_owned())
        .collect()
}

#[tokio::test]
async fn list_shows_only_my_todos_in_creation_order() {
    with_app(|app| async move {
        app.create("alice", "first").await;
        app.create("bob", "not mine").await;
        app.create("alice", "second").await;
        let response = app.get("alice", "/todos").await;
        assert_eq!(response.status, 200);
        assert_eq!(titles(response.json()), ["first", "second"]);
    })
    .await;
}

#[tokio::test]
async fn list_filters_by_query_parameter() {
    with_app(|app| async move {
        let first = app.create("alice", "first").await;
        app.create("alice", "second").await;
        app.patch("alice", &format!("/todos/{first}"), json!({"done": true}))
            .await;
        assert_eq!(
            titles(app.get("alice", "/todos?done=true").await.json()),
            ["first"]
        );
        assert_eq!(
            titles(app.get("alice", "/todos?done=false").await.json()),
            ["second"]
        );
    })
    .await;
}

#[tokio::test]
async fn repeated_query_parameter_is_rejected() {
    with_app(|app| async move {
        let response = app.get("alice", "/todos?done=true&done=false").await;
        assert_eq!(response.status, 400);
        assert_eq!(response.issues(), json!({"done": [{"code": "multiple"}]}));
    })
    .await;
}

use serde_json::json;

use crate::common::with_app;

#[tokio::test]
async fn create_returns_the_new_todo() {
    with_app(|app| async move {
        let response = app
            .post("alice", "/todos", json!({"title": "Buy milk"}))
            .await;
        let todos = app.todos().await;
        assert_eq!(response.status, 201);
        assert_eq!(
            response.json(),
            json!({"id": todos[0].id, "title": "Buy milk", "done": false})
        );
        assert_eq!(
            app.get("alice", "/todos").await.json()["items"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
        assert_eq!(app.get("bob", "/todos").await.json(), json!({"items": []}));
    })
    .await;
}

#[tokio::test]
async fn title_is_required() {
    with_app(|app| async move {
        let response = app.post("alice", "/todos", json!({})).await;
        assert_eq!(response.status, 400);
        assert_eq!(response.issues(), json!({"title": [{"code": "required"}]}));
    })
    .await;
}

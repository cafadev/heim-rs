use serde_json::json;

use crate::common::with_app;

#[tokio::test]
async fn patch_changes_only_the_fields_sent() {
    with_app(|app| async move {
        let todo = app.create("alice", "Buy milk").await;
        let path = format!("/todos/{todo}");
        let response = app.patch("alice", &path, json!({"done": true})).await;
        assert_eq!(response.status, 200);
        assert_eq!(
            response.json(),
            json!({"id": todo, "title": "Buy milk", "done": true})
        );
        let response = app
            .patch("alice", &path, json!({"title": "Buy oat milk"}))
            .await;
        assert_eq!(
            response.json(),
            json!({"id": todo, "title": "Buy oat milk", "done": true})
        );
    })
    .await;
}

#[tokio::test]
async fn cannot_update_another_users_todo() {
    with_app(|app| async move {
        let todo = app.create("alice", "Buy milk").await;
        let response = app
            .patch("bob", &format!("/todos/{todo}"), json!({"done": true}))
            .await;
        assert_eq!(response.status, 404);
        assert_eq!(response.code(), "TODO_NOT_FOUND");
        assert!(!app.todos().await[0].done);
    })
    .await;
}

#[tokio::test]
async fn body_cannot_override_the_path_parameter() {
    with_app(|app| async move {
        let mine = app.create("alice", "mine").await;
        let other = app.create("alice", "other").await;
        let response = app
            .patch(
                "alice",
                &format!("/todos/{mine}"),
                json!({"todo": other, "done": true}),
            )
            .await;
        assert_eq!(response.status, 400);
        assert_eq!(
            response.issues(),
            json!({"todo": [{"code": "path_parameter"}]})
        );
        assert!(app.todos().await.iter().all(|t| !t.done));
    })
    .await;
}

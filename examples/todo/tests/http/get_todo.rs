use serde_json::json;

use crate::common::with_app;

#[tokio::test]
async fn get_reads_one_todo_from_the_path() {
    with_app(|app| async move {
        let todo = app.create("alice", "Buy milk").await;
        let response = app.get("alice", &format!("/todos/{todo}")).await;
        assert_eq!(response.status, 200);
        assert_eq!(
            response.json(),
            json!({"id": todo, "title": "Buy milk", "done": false})
        );
    })
    .await;
}

#[tokio::test]
async fn another_users_todo_answers_like_a_missing_one() {
    with_app(|app| async move {
        let other = app.create("alice", "Buy milk").await;
        for path in [format!("/todos/{other}"), "/todos/999".to_owned()] {
            let response = app.get("bob", &path).await;
            assert_eq!(response.status, 404, "{path}");
            assert_eq!(response.code(), "TODO_NOT_FOUND");
        }
    })
    .await;
}

#[tokio::test]
async fn path_parameter_is_validated_like_any_input() {
    with_app(|app| async move {
        let response = app.get("alice", "/todos/abc").await;
        assert_eq!(response.status, 400);
        assert_eq!(response.issues(), json!({"todo": [{"code": "invalid"}]}));
    })
    .await;
}

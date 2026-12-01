use crate::common::with_app;

#[tokio::test]
async fn delete_answers_204_without_body_and_removes_the_todo() {
    with_app(|app| async move {
        let todo = app.create("alice", "Buy milk").await;
        let response = app.delete("alice", &format!("/todos/{todo}")).await;
        assert_eq!(response.status, 204);
        assert!(response.bytes.is_empty());
        assert!(app.todos().await.is_empty());
        assert_eq!(
            app.get("alice", &format!("/todos/{todo}")).await.status,
            404
        );
    })
    .await;
}

#[tokio::test]
async fn cannot_delete_another_users_todo() {
    with_app(|app| async move {
        let todo = app.create("alice", "Buy milk").await;
        let response = app.delete("bob", &format!("/todos/{todo}")).await;
        assert_eq!(response.status, 404);
        assert_eq!(response.code(), "TODO_NOT_FOUND");
        assert_eq!(app.todos().await.len(), 1);
    })
    .await;
}

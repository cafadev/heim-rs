//! The checks types cannot make: SQL writes, rollback, authorization, effects and routes.

use std::sync::atomic::{AtomicUsize, Ordering};

use heim::input::char;
use heim::{
    Actor, Api, Ctx, Endpoint, Error, Feature, NoEffects, NoFailure, Rule, Write, no_failures, run,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, Database, DatabaseConnection, EntityTrait,
};
use serde_json::{Map, Value, json};

mod notes {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "notes")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub text: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A fresh database file per test: in-memory pools can share one database across tests.
async fn db() -> DatabaseConnection {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("heim-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{}.sqlite", NEXT.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_file(&file);
    let db = Database::connect(format!("sqlite://{}?mode=rwc", file.display()))
        .await
        .unwrap();
    db.execute_unprepared(
        "CREATE TABLE notes (id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL)",
    )
    .await
    .unwrap();
    db
}

async fn count(db: &DatabaseConnection) -> usize {
    notes::Entity::find().all(db).await.unwrap().len()
}

fn alice() -> Actor {
    Actor {
        id: 1,
        username: "alice".into(),
        active: true,
        superuser: false,
        permissions: vec!["notes.add".into()],
    }
}

fn raw(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

async fn insert<F: Feature>(ctx: &Ctx<'_, F>, text: &str) -> Result<(), sea_orm::DbErr> {
    notes::ActiveModel {
        text: Set(text.into()),
        ..Default::default()
    }
    .insert(ctx.db())
    .await
    .map(|_| ())
}

heim::inputs! {
    pub struct Text { text: String = char() }
}

heim::failures! {
    pub enum NoteFailure { Empty = ("NOTE_EMPTY", "Empty note."), Late = ("TOO_LATE", "Too late.") }
}

/// Writes what it declares, then fails or not depending on the text.
struct AddNote;

impl Feature for AddNote {
    type Actor = heim::Actor;
    type Inputs = Text;
    type Output = i64;
    type Failure = NoteFailure;
    type Effects = Sent;
    const PERMISSIONS: &'static [&'static str] = &["notes.add"];
    const WRITES: &'static [Write] = &[Write::create::<notes::Entity>()];
    const RULES: &'static [Rule<Self>] = &[Rule {
        name: "not_empty",
        failure: NoteFailure::Empty,
        check: |ctx| Box::pin(async move { Ok(ctx.inputs.text != "empty") }),
    }];
    const EXPOSE: Option<Endpoint<Self>> = None;

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<i64, Error<NoteFailure>> {
        insert(ctx, &ctx.inputs.text).await?;
        ctx.effect(Sent(ctx.inputs.text.clone()));
        if ctx.inputs.text == "late" {
            return Err(Error::Failure(NoteFailure::Late));
        }
        Ok(1)
    }
}

/// Texts whose effect ran. Each test uses its own text, so parallel tests do not mix.
static SENT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn sent(text: &str) -> bool {
    SENT.lock().unwrap().iter().any(|t| t == text)
}

struct Sent(String);

impl heim::Effects for Sent {
    const NAMES: &'static [&'static str] = &["sent"];
    async fn dispatch(self) {
        SENT.lock().unwrap().push(self.0);
    }
}

/// Writes without declaring it.
struct Sneaky;

impl Feature for Sneaky {
    type Actor = heim::Actor;
    type Inputs = Text;
    type Output = ();
    type Failure = NoFailure;
    type Effects = NoEffects;
    const PERMISSIONS: &'static [&'static str] = &[];
    const WRITES: &'static [Write] = &[];
    const RULES: &'static [Rule<Self>] = &[];
    const EXPOSE: Option<Endpoint<Self>> = None;

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<(), Error<NoFailure>> {
        // Swallowing the refusal does not help: the run still fails.
        let _ = insert(ctx, &ctx.inputs.text).await;
        Ok(())
    }
}

/// Writes from a rule, where nothing may write.
struct RuleWriter;

impl Feature for RuleWriter {
    type Actor = heim::Actor;
    type Inputs = Text;
    type Output = ();
    type Failure = NoteFailure;
    type Effects = NoEffects;
    const PERMISSIONS: &'static [&'static str] = &[];
    const WRITES: &'static [Write] = &[Write::create::<notes::Entity>()];
    const RULES: &'static [Rule<Self>] = &[Rule {
        name: "writes",
        failure: NoteFailure::Empty,
        check: |ctx| Box::pin(async move { insert(ctx, "x").await.map(|()| true) }),
    }];
    const EXPOSE: Option<Endpoint<Self>> = None;

    async fn execute(_: &mut Ctx<'_, Self>) -> Result<(), Error<NoteFailure>> {
        Ok(())
    }
}

#[tokio::test]
async fn declared_writes_commit_and_effects_follow() {
    let db = db().await;
    let output = run::<AddNote>(&db, Some(&alice()), raw(json!({"text": "hi"}))).await;
    assert!(matches!(output, Ok(1)));
    assert_eq!(count(&db).await, 1);
    assert!(sent("hi"));
}

#[tokio::test]
async fn a_failure_after_a_write_rolls_back_and_drops_effects() {
    let db = db().await;
    let output = run::<AddNote>(&db, Some(&alice()), raw(json!({"text": "late"}))).await;
    assert!(matches!(output, Err(Error::Failure(NoteFailure::Late))));
    assert_eq!(count(&db).await, 0);
    assert!(!sent("late"));
}

#[tokio::test]
async fn a_false_rule_stops_before_execute() {
    let db = db().await;
    let output = run::<AddNote>(&db, Some(&alice()), raw(json!({"text": "empty"}))).await;
    assert!(matches!(output, Err(Error::Failure(NoteFailure::Empty))));
    assert_eq!(count(&db).await, 0);
}

#[tokio::test]
async fn undeclared_writes_fail_even_when_swallowed() {
    let db = db().await;
    let output = run::<Sneaky>(&db, Some(&alice()), raw(json!({"text": "hi"}))).await;
    assert!(matches!(output, Err(Error::Contract(m)) if m == "Undeclared write: notes:create"));
    assert_eq!(count(&db).await, 0);
}

#[tokio::test]
async fn rules_cannot_write() {
    let db = db().await;
    let output = run::<RuleWriter>(&db, Some(&alice()), raw(json!({"text": "hi"}))).await;
    assert!(
        matches!(output, Err(Error::Contract(m)) if m == "Write outside execute: notes:create")
    );
    assert_eq!(count(&db).await, 0);
}

#[tokio::test]
async fn authorization_comes_before_validation() {
    let db = db().await;
    let inactive = Actor {
        active: false,
        ..alice()
    };
    let unprivileged = Actor {
        permissions: vec![],
        ..alice()
    };
    for actor in [None, Some(&inactive), Some(&unprivileged)] {
        let output = run::<AddNote>(&db, actor, raw(json!({"bad": 1}))).await;
        assert!(matches!(output, Err(Error::PermissionDenied)));
    }
}

#[tokio::test]
async fn unknown_inputs_are_reported_alone_and_sorted() {
    let db = db().await;
    let output = run::<AddNote>(&db, Some(&alice()), raw(json!({"zeta": 1, "alpha": 2}))).await;
    let Err(Error::Input(issues)) = output else {
        panic!("expected input issues")
    };
    assert_eq!(
        serde_json::to_string(&issues).unwrap(),
        r#"{"alpha":[{"code":"unknown"}],"zeta":[{"code":"unknown"}]}"#
    );
}

macro_rules! exposed {
    ($name:ident, $inputs:ty, $endpoint:expr) => {
        struct $name;
        impl Feature for $name {
            type Actor = heim::Actor;
            type Inputs = $inputs;
            type Output = ();
            type Failure = NoFailure;
            type Effects = NoEffects;
            const PERMISSIONS: &'static [&'static str] = &[];
            const WRITES: &'static [Write] = &[];
            const RULES: &'static [Rule<Self>] = &[];
            const EXPOSE: Option<Endpoint<Self>> = Some($endpoint);
            async fn execute(_: &mut Ctx<'_, Self>) -> Result<(), Error<NoFailure>> {
                Ok(())
            }
        }
    };
}

heim::inputs! {
    pub struct Id { id: String = char() }
}

exposed!(Read, Text, Endpoint::get("/notes/{text}", no_failures));
exposed!(ReadAgain, Text, Endpoint::get("/notes/{text}", no_failures));
exposed!(ReadById, Id, Endpoint::get("/notes/{id}", no_failures));
exposed!(Change, Text, Endpoint::patch("/notes/{text}", no_failures));
exposed!(
    Deeper,
    Text,
    Endpoint::post("/notes/{text}/copy", no_failures)
);

fn nobody<'a>(
    _: &'a DatabaseConnection,
    _: &'a str,
    _: &'a str,
) -> heim::BoxFuture<'a, Result<Option<Actor>, sea_orm::DbErr>> {
    Box::pin(async { Ok(None) })
}

#[test]
fn routes_conflict_on_method_and_shape() {
    assert!(
        Api::new()
            .feature::<Read>()
            .feature::<Change>()
            .feature::<Deeper>()
            .router(nobody)
            .is_ok()
    );
    let same = Api::new()
        .feature::<Read>()
        .feature::<ReadAgain>()
        .router(nobody)
        .err()
        .unwrap();
    assert_eq!(
        same.0,
        "Duplicate feature route: GET /notes/{text} conflicts with /notes/{text}"
    );
    let renamed = Api::new()
        .feature::<ReadById>()
        .feature::<Change>()
        .router(nobody)
        .err()
        .unwrap();
    assert_eq!(
        renamed.0,
        "Duplicate feature route: GET /notes/{id} conflicts with /notes/{text}"
    );
}

/// An app's own caller: a UUID-style id, no Django permissions, and a
/// transaction it binds itself, as a tenant-aware app does for row-level security.
struct Member {
    id: String,
    begun: std::sync::Arc<AtomicUsize>,
}

impl heim::Principal for Member {
    fn is_active(&self) -> bool {
        true
    }

    fn has_perms(&self, permissions: &[&str]) -> bool {
        permissions.is_empty()
    }

    fn begin<'a>(
        &'a self,
        db: &'a DatabaseConnection,
    ) -> heim::BoxFuture<'a, Result<sea_orm::DatabaseTransaction, sea_orm::DbErr>> {
        Box::pin(async move {
            use sea_orm::TransactionTrait;
            let tx = db.begin().await?;
            // Stands in for `SET LOCAL app.current_org_id`.
            tx.execute_unprepared("CREATE TEMP TABLE IF NOT EXISTS bound (who TEXT)")
                .await?;
            self.begun.fetch_add(1, Ordering::SeqCst);
            Ok(tx)
        })
    }
}

heim::inputs! { pub struct MemberNoteInputs { text: String = char() } }

/// A DRF-style feature: an app's caller, and undeclared inputs dropped.
struct MemberNote;

impl Feature for MemberNote {
    type Actor = Member;
    type Inputs = MemberNoteInputs;
    type Output = String;
    type Failure = NoFailure;
    type Effects = NoEffects;
    const PERMISSIONS: &'static [&'static str] = &[];
    const WRITES: &'static [Write] = &[Write::create::<notes::Entity>()];
    const RULES: &'static [Rule<Self>] = &[];
    const EXPOSE: Option<Endpoint<Self>> = None;
    const IGNORE_UNKNOWN: bool = true;

    async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<String, Error<NoFailure>> {
        notes::ActiveModel {
            text: Set(ctx.inputs.text.clone()),
            ..Default::default()
        }
        .insert(ctx.db())
        .await?;
        Ok(format!("{} wrote {}", ctx.actor.id, ctx.inputs.text))
    }
}

#[tokio::test]
async fn an_apps_own_caller_opens_the_transaction_and_unknown_inputs_are_dropped() {
    let db = db().await;
    let member = Member {
        id: "00000000-0000-4000-8000-000000000001".into(),
        begun: std::sync::Arc::default(),
    };
    let raw: Map<String, Value> = json!({ "text": "hi", "ignored": 1 })
        .as_object()
        .unwrap()
        .clone();
    let output = run::<MemberNote>(&db, Some(&member), raw).await.unwrap();
    assert_eq!(output, "00000000-0000-4000-8000-000000000001 wrote hi");
    assert_eq!(
        member.begun.load(Ordering::SeqCst),
        1,
        "the caller's begin opened it"
    );
    assert_eq!(count(&db).await, 1);
}

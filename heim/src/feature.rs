//! The whole lifecycle, in execution order. What Python checks at runtime, the types check here:
//! the Output type, the failure type, boolean rules, and effects scheduled only from `execute`.

use std::future::Future;
use std::pin::Pin;

use sea_orm::{DatabaseConnection, DatabaseTransaction, DbErr, TransactionTrait};
use serde::Serialize;

use crate::endpoint::Endpoint;
use crate::failure::Failure;
use crate::guard::{Db, Write};
use crate::input::{Inputs, Issues, Raw};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Who calls a feature. Never an input: the transport supplies it.
///
/// [`Actor`] is Django's user, as django-heim sees it. An app with its own users
/// implements this for its own type, and can bind the feature's transaction to
/// the caller, for example to a tenant for row-level security.
pub trait Principal: Send + Sync + 'static {
    /// An inactive caller is refused before anything runs.
    fn is_active(&self) -> bool;
    /// Django's `has_perms`: whether the caller holds every permission.
    fn has_perms(&self, permissions: &[&str]) -> bool;
    /// Open the transaction the feature runs in. The default is a plain `BEGIN`.
    fn begin<'a>(
        &'a self,
        db: &'a DatabaseConnection,
    ) -> BoxFuture<'a, Result<DatabaseTransaction, DbErr>> {
        Box::pin(db.begin())
    }
}

/// Django's user: the caller django-heim authenticates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub id: i64,
    pub username: String,
    pub active: bool,
    pub superuser: bool,
    pub permissions: Vec<String>,
}

impl Principal for Actor {
    fn is_active(&self) -> bool {
        self.active
    }

    /// Django's `has_perms`: an active superuser has every permission.
    fn has_perms(&self, permissions: &[&str]) -> bool {
        self.active
            && (self.superuser
                || permissions
                    .iter()
                    .all(|p| self.permissions.iter().any(|q| q == p)))
    }
}

/// The Output of a feature that answers 204: it has no fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NoContent;

/// Side effects, dispatched in order after the transaction commits.
/// Each variant is one effect; its fields are its keyword arguments.
pub trait Effects: Send + Sync + 'static {
    const NAMES: &'static [&'static str];
    fn dispatch(self) -> impl Future<Output = ()> + Send;
}

/// The Effects of a feature without side effects. It has no values.
#[derive(Debug)]
pub enum NoEffects {}

impl Effects for NoEffects {
    const NAMES: &'static [&'static str] = &[];
    async fn dispatch(self) {
        match self {}
    }
}

/// A boolean precondition. Rules run in order, inside the transaction, before `execute`.
pub struct Rule<F: Feature> {
    pub name: &'static str,
    pub failure: F::Failure,
    pub check: for<'c, 'a> fn(&'c Ctx<'a, F>) -> BoxFuture<'c, Result<bool, DbErr>>,
}

/// One business operation with an explicit contract.
pub trait Feature: Sized + Send + Sync + 'static {
    /// Who may call it: [`Actor`] for django-heim's users, or the app's own.
    type Actor: Principal;
    type Inputs: Inputs;
    type Output: Serialize + Send;
    type Failure: Failure;
    type Effects: Effects;
    /// Permissions the actor needs, all of them. Empty means any active, authenticated actor.
    const PERMISSIONS: &'static [&'static str];
    /// The only SQL writes `execute` may make.
    const WRITES: &'static [Write];
    const RULES: &'static [Rule<Self>];
    /// `None`: callable from Rust only.
    const EXPOSE: Option<Endpoint<Self>>;
    /// Drop inputs the feature does not declare instead of refusing them, as a
    /// Django REST framework serializer does. django-heim refuses them.
    const IGNORE_UNKNOWN: bool = false;

    fn execute(
        ctx: &mut Ctx<'_, Self>,
    ) -> impl Future<Output = Result<Self::Output, Error<Self::Failure>>> + Send;
}

/// What a feature sees: the actor, the parsed inputs and the guarded transaction.
pub struct Ctx<'a, F: Feature> {
    pub actor: &'a F::Actor,
    pub inputs: F::Inputs,
    db: Db<'a>,
    effects: Vec<F::Effects>,
}

impl<'a, F: Feature> Ctx<'a, F> {
    pub fn db(&self) -> &Db<'a> {
        &self.db
    }

    /// Schedule an effect for after the commit. Rules get `&Ctx`, so only `execute` can.
    pub fn effect(&mut self, effect: F::Effects) {
        self.effects.push(effect);
    }
}

/// Why a run did not produce an Output. Everything but `Input`, `PermissionDenied` and
/// `Failure` is a bug: the transport answers 500.
#[derive(Debug)]
pub enum Error<F> {
    Input(Issues),
    PermissionDenied,
    Failure(F),
    Contract(String),
    Db(DbErr),
}

impl<F> From<DbErr> for Error<F> {
    fn from(error: DbErr) -> Self {
        Self::Db(error)
    }
}

pub const INVALID_INPUT: (&str, &str) = ("INVALID_INPUT", "Input validation failed.");
pub const PERMISSION_DENIED: (&str, &str) = ("PERMISSION_DENIED", "Permission denied.");

/// Permissions are unique and nonempty.
pub(crate) const fn check_permissions(permissions: &[&str]) {
    let mut i = 0;
    while i < permissions.len() {
        assert!(!permissions[i].is_empty(), "Permissions must be nonempty.");
        let mut j = i + 1;
        while j < permissions.len() {
            assert!(
                !crate::failure::same(permissions[i], permissions[j]),
                "Permissions must be unique."
            );
            j += 1;
        }
        i += 1;
    }
}

/// Every compile-time check of one feature. `Api::feature` and `run` trigger them on build;
/// `const _: () = heim::check::<MyFeature>();` makes `cargo check` report them too.
pub const fn check<F: Feature>() {
    check_permissions(F::PERMISSIONS);
    let _ = F::EXPOSE;
}

/// Run a feature: authorize, validate, then rules and `execute` in one transaction.
pub async fn run<F: Feature>(
    db: &DatabaseConnection,
    actor: Option<&F::Actor>,
    raw: Raw,
) -> Result<F::Output, Error<F::Failure>> {
    run_then::<F, ()>(db, actor, raw, |_| Ok(()))
        .await
        .map(|(output, ())| output)
}

/// `run`, with `finish` called on the Output before the commit: a failure there rolls back.
pub(crate) async fn run_then<F: Feature, T>(
    db: &DatabaseConnection,
    actor: Option<&F::Actor>,
    raw: Raw,
    finish: impl FnOnce(&F::Output) -> Result<T, String> + Send,
) -> Result<(F::Output, T), Error<F::Failure>> {
    const { check::<F>() };
    let actor = match actor {
        Some(actor) if actor.has_perms(F::PERMISSIONS) => actor,
        _ => return Err(Error::PermissionDenied),
    };
    let unknown: Vec<String> = raw
        .keys()
        .filter(|k| !F::Inputs::NAMES.contains(&k.as_str()))
        .cloned()
        .collect();
    if !unknown.is_empty() && !F::IGNORE_UNKNOWN {
        return Err(Error::Input(Issues::each(unknown, "unknown")));
    }
    let inputs = F::Inputs::parse(&raw).map_err(Error::Input)?;

    let tx = actor.begin(db).await?;
    let mut ctx = Ctx::<F> {
        actor,
        inputs,
        db: Db::new(&tx, F::WRITES),
        effects: Vec::new(),
    };
    let result = attempt(&mut ctx, finish).await;
    let result = match ctx.db.violation() {
        Some(violation) => Err(Error::Contract(violation.clone())),
        None => result,
    };
    let effects = std::mem::take(&mut ctx.effects);
    drop(ctx);
    match result {
        Ok(done) => {
            tx.commit().await?;
            for effect in effects {
                // ponytail: in-process, no retries; an effect logs its own failures. Queue when needed.
                effect.dispatch().await;
            }
            Ok(done)
        }
        Err(error) => {
            // A failed rollback still drops the transaction, which rolls it back.
            let _ = tx.rollback().await;
            Err(error)
        }
    }
}

async fn attempt<F: Feature, T>(
    ctx: &mut Ctx<'_, F>,
    finish: impl FnOnce(&F::Output) -> Result<T, String>,
) -> Result<(F::Output, T), Error<F::Failure>> {
    for rule in F::RULES {
        if !(rule.check)(ctx).await? {
            return Err(Error::Failure(rule.failure));
        }
    }
    ctx.db.set_executing(true);
    let output = F::execute(ctx).await;
    ctx.db.set_executing(false);
    let output = output?;
    let finished = finish(&output).map_err(Error::Contract)?;
    Ok((output, finished))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor(active: bool, superuser: bool, permissions: &[&str]) -> Actor {
        Actor {
            id: 1,
            username: "a".into(),
            active,
            superuser,
            permissions: permissions.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn has_perms_follows_django() {
        assert!(actor(true, false, &[]).has_perms(&[]));
        assert!(actor(true, false, &["a.x", "a.y"]).has_perms(&["a.x"]));
        assert!(!actor(true, false, &["a.x"]).has_perms(&["a.x", "a.y"]));
        assert!(actor(true, true, &[]).has_perms(&["a.x"]));
        assert!(!actor(false, true, &[]).has_perms(&[]));
    }

    #[test]
    #[should_panic(expected = "unique")]
    fn permissions_are_unique() {
        check_permissions(&["a.x", "a.x"]);
    }
}

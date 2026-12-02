//! Heim on Rust: business operations as features with an explicit, machine-checked contract.
//!
//! The compiler checks what it can: the Output type, the failure type and its HTTP statuses,
//! boolean rules, path parameters, read-only GETs and empty 204 Outputs. The runtime checks the
//! rest: SQL writes against `WRITES`, and route conflicts when the router is built.

pub mod endpoint;
pub mod failure;
pub mod feature;
pub mod guarantees;
pub mod guard;
pub mod http;
pub mod input;
pub mod schema;

pub use endpoint::{ClientError, Endpoint, Method, no_failures};
pub use failure::{Failure, NoFailure};
pub use feature::{
    Actor, BoxFuture, Ctx, Effects, Error, Feature, NoContent, NoEffects, Principal, Rule, check,
    run,
};
pub use guard::{Db, Write};
pub use http::{Api, Authenticate, DefinitionError};
pub use input::{Inputs, Issue, Issues};

//! Contracts the compiler rejects. Each example below differs from this valid feature in one
//! declaration, and fails to compile.
//!
//! ```
//! # use heim::input::char;
//! # use heim::{Ctx, Endpoint, Error, Feature, NoEffects, NoFailure, Rule, Write, no_failures};
//! heim::inputs! { pub struct Hello { name: String = char() } }
//! pub struct Greet;
//! impl Feature for Greet {
//!     type Actor = heim::Actor;
//!     type Inputs = Hello;
//!     type Output = String;
//!     type Failure = NoFailure;
//!     type Effects = NoEffects;
//!     const PERMISSIONS: &'static [&'static str] = &[];
//!     const WRITES: &'static [Write] = &[];
//!     const RULES: &'static [Rule<Self>] = &[];
//!     const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::get("/hello/{name}", no_failures));
//!     async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<String, Error<NoFailure>> {
//!         Ok(format!("Hello, {}", ctx.inputs.name))
//!     }
//! }
//! const _: () = heim::check::<Greet>();
//! ```
//!
//! A path parameter that is not an input:
//!
//! ```compile_fail
//! # use heim::input::char;
//! # use heim::{Ctx, Endpoint, Error, Feature, NoEffects, NoFailure, Rule, Write, no_failures};
//! # heim::inputs! { pub struct Hello { name: String = char() } }
//! # pub struct Greet;
//! # impl Feature for Greet {
//! #     type Actor = heim::Actor;
//! #     type Inputs = Hello;
//! #     type Output = String;
//! #     type Failure = NoFailure;
//! #     type Effects = NoEffects;
//! #     const PERMISSIONS: &'static [&'static str] = &[];
//! #     const WRITES: &'static [Write] = &[];
//! #     const RULES: &'static [Rule<Self>] = &[];
//!     const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::get("/hello/{who}", no_failures));
//! #     async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<String, Error<NoFailure>> {
//! #         Ok(format!("Hello, {}", ctx.inputs.name))
//! #     }
//! # }
//! # const _: () = heim::check::<Greet>();
//! ```
//!
//! A GET with side effects (or with writes):
//!
//! ```compile_fail
//! # use heim::input::char;
//! # use heim::{Ctx, Endpoint, Error, Feature, NoFailure, Rule, Write, no_failures};
//! # heim::inputs! { pub struct Hello { name: String = char() } }
//! pub enum Notify { Wave }
//! impl heim::Effects for Notify {
//!     const NAMES: &'static [&'static str] = &["wave"];
//!     async fn dispatch(self) {}
//! }
//! # pub struct Greet;
//! # impl Feature for Greet {
//! #     type Actor = heim::Actor;
//! #     type Inputs = Hello;
//! #     type Output = String;
//! #     type Failure = NoFailure;
//!     type Effects = Notify;
//! #     const PERMISSIONS: &'static [&'static str] = &[];
//! #     const WRITES: &'static [Write] = &[];
//! #     const RULES: &'static [Rule<Self>] = &[];
//! #     const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::get("/hello/{name}", no_failures));
//! #     async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<String, Error<NoFailure>> {
//! #         Ok(format!("Hello, {}", ctx.inputs.name))
//! #     }
//! # }
//! # const _: () = heim::check::<Greet>();
//! ```
//!
//! A 204 whose Output has fields:
//!
//! ```compile_fail
//! # use heim::input::char;
//! # use heim::{Ctx, Endpoint, Error, Feature, NoEffects, NoFailure, Rule, Write, no_failures};
//! # heim::inputs! { pub struct Hello { name: String = char() } }
//! # pub struct Greet;
//! # impl Feature for Greet {
//! #     type Actor = heim::Actor;
//! #     type Inputs = Hello;
//! #     type Output = String;
//! #     type Failure = NoFailure;
//! #     type Effects = NoEffects;
//! #     const PERMISSIONS: &'static [&'static str] = &[];
//! #     const WRITES: &'static [Write] = &[];
//! #     const RULES: &'static [Rule<Self>] = &[];
//!     const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::delete_no_content("/hello/{name}", no_failures));
//! #     async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<String, Error<NoFailure>> {
//! #         Ok(format!("Hello, {}", ctx.inputs.name))
//! #     }
//! # }
//! # const _: () = heim::check::<Greet>();
//! ```
//!
//! An Output of another type than the declared one:
//!
//! ```compile_fail
//! # use heim::input::char;
//! # use heim::{Ctx, Endpoint, Error, Feature, NoEffects, NoFailure, Rule, Write, no_failures};
//! # heim::inputs! { pub struct Hello { name: String = char() } }
//! # pub struct Greet;
//! # impl Feature for Greet {
//! #     type Actor = heim::Actor;
//! #     type Inputs = Hello;
//! #     type Output = String;
//! #     type Failure = NoFailure;
//! #     type Effects = NoEffects;
//! #     const PERMISSIONS: &'static [&'static str] = &[];
//! #     const WRITES: &'static [Write] = &[];
//! #     const RULES: &'static [Rule<Self>] = &[];
//! #     const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::get("/hello/{name}", no_failures));
//!     async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<String, Error<NoFailure>> {
//!         Ok(42)
//!     }
//! # }
//! ```
//!
//! A domain failure without an HTTP status:
//!
//! ```compile_fail
//! # use heim::input::char;
//! # use heim::{ClientError, Ctx, Endpoint, Error, Feature, NoEffects, Rule, Write};
//! # heim::inputs! { pub struct Hello { name: String = char() } }
//! heim::failures! { pub enum GreetFailure { Shy = ("SHY", "Too shy."), Busy = ("BUSY", "Busy.") } }
//! fn errors(failure: GreetFailure) -> ClientError {
//!     match failure {
//!         GreetFailure::Shy => ClientError::FORBIDDEN,
//!     }
//! }
//! # pub struct Greet;
//! # impl Feature for Greet {
//! #     type Actor = heim::Actor;
//! #     type Inputs = Hello;
//! #     type Output = String;
//! #     type Failure = GreetFailure;
//! #     type Effects = NoEffects;
//! #     const PERMISSIONS: &'static [&'static str] = &[];
//! #     const WRITES: &'static [Write] = &[];
//! #     const RULES: &'static [Rule<Self>] = &[];
//! #     const EXPOSE: Option<Endpoint<Self>> = Some(Endpoint::get("/hello/{name}", errors));
//! #     async fn execute(ctx: &mut Ctx<'_, Self>) -> Result<String, Error<GreetFailure>> {
//! #         Ok(format!("Hello, {}", ctx.inputs.name))
//! #     }
//! # }
//! ```
//!
//! A domain status outside 4xx:
//!
//! ```compile_fail
//! let _ = heim::ClientError::new::<500>();
//! ```
//!
//! A failure code that is not an uppercase identifier, repeated, or reserved:
//!
//! ```compile_fail
//! heim::failures! { pub enum F { A = ("not-upper", "x") } }
//! ```
//!
//! ```compile_fail
//! heim::failures! { pub enum F { A = ("SAME", "x"), B = ("SAME", "y") } }
//! ```
//!
//! ```compile_fail
//! heim::failures! { pub enum F { A = ("INVALID_INPUT", "x") } }
//! ```
//!
//! An input named `actor`, or a field whose spec does not fit its type:
//!
//! ```compile_fail
//! heim::inputs! { pub struct I { actor: String = heim::input::char() } }
//! ```
//!
//! ```compile_fail
//! heim::inputs! { pub struct I { count: String = heim::input::integer() } }
//! ```
//!
//! A rule that does not answer a bool:
//!
//! ```compile_fail
//! # use heim::{BoxFuture, Ctx, Feature, Rule};
//! fn says<'c, 'a, F: Feature>(_: &'c Ctx<'a, F>) -> BoxFuture<'c, Result<String, sea_orm::DbErr>> {
//!     Box::pin(async { Ok(String::new()) })
//! }
//! const fn rule<F: Feature>(failure: F::Failure) -> Rule<F> {
//!     Rule { name: "says", failure, check: says::<F> }
//! }
//! ```

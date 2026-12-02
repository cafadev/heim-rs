//! One HTTP adapter for every exposed feature. It answers as Django REST framework does in
//! django-heim: same order of checks, same status codes, same bodies.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use base64::Engine;
use base64::engine::{GeneralPurpose, GeneralPurposeConfig};
use loco_rs::app::AppContext;
use sea_orm::{DatabaseConnection, DbErr};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::endpoint::{Method, Segment, segments, shape};
use crate::failure::Failure;
use crate::feature::{
    Actor, BoxFuture, Error, Feature, INVALID_INPUT, PERMISSION_DENIED, run_then,
};
use crate::input::{Issues, Raw};

/// Checks a username and password. Inactive users should get `None`, as Django's backend does.
pub type Authenticate = for<'a> fn(
    &'a DatabaseConnection,
    &'a str,
    &'a str,
) -> BoxFuture<'a, Result<Option<Actor>, DbErr>>;

type Schema = fn() -> Value;

type Serve = fn(DatabaseConnection, Actor, Raw) -> BoxFuture<'static, Response>;

/// A feature declaration that cannot be served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionError(pub String);

impl std::fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DefinitionError {}

struct Entry {
    name: &'static str,
    method: Method,
    path: &'static str,
    serve: Serve,
}

struct Route {
    path: &'static str,
    segments: Vec<Segment>,
    methods: Vec<(Method, Serve)>,
}

/// The catalog of exposed features. Register each one explicitly; nothing is scanned.
#[derive(Default)]
pub struct Api {
    entries: Vec<Entry>,
    schemas: Vec<(&'static str, Schema)>,
}

impl Api {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a feature. One without `EXPOSE` stays callable from Rust only.
    #[must_use]
    pub fn feature<F: Feature<Actor = Actor>>(mut self) -> Self {
        self.schemas
            .push((std::any::type_name::<F>(), crate::schema::schema::<F>));
        if let Some(endpoint) = F::EXPOSE {
            self.entries.push(Entry {
                name: std::any::type_name::<F>(),
                method: endpoint.method,
                path: endpoint.path,
                serve: serve::<F>,
            });
        }
        self
    }

    /// Every registered feature's schema, sorted by name.
    pub fn schemas(&self) -> Vec<Value> {
        let mut schemas = self.schemas.clone();
        schemas.sort_by_key(|(name, _)| *name);
        schemas.iter().map(|(_, schema)| schema()).collect()
    }

    /// One feature's schema, by its full name or, when unambiguous, its short name.
    pub fn schema(&self, name: &str) -> Result<Value, DefinitionError> {
        let short = |full: &str| full.rsplit("::").next() == Some(name);
        let found: Vec<_> = self
            .schemas
            .iter()
            .filter(|(full, _)| *full == name || short(full))
            .collect();
        match found.as_slice() {
            [(_, schema)] => Ok(schema()),
            [] => Err(DefinitionError(format!("No feature named {name}"))),
            _ => Err(DefinitionError(format!(
                "Ambiguous feature name {name}; use its full name."
            ))),
        }
    }

    /// Group features by path. Two features with one method and one route shape conflict.
    fn routes(mut self) -> Result<Vec<Route>, DefinitionError> {
        // The order of registration by name is the order of the Allow header.
        self.entries.sort_by_key(|e| e.name);
        let mut routes: Vec<Route> = Vec::new();
        for entry in self.entries {
            match routes
                .iter_mut()
                .find(|r| shape(r.path) == shape(entry.path))
            {
                Some(route)
                    if route.path == entry.path
                        && route.methods.iter().all(|(m, _)| *m != entry.method) =>
                {
                    route.methods.push((entry.method, entry.serve));
                }
                Some(route) => {
                    return Err(DefinitionError(format!(
                        "Duplicate feature route: {} {} conflicts with {}",
                        entry.method.as_str(),
                        entry.path,
                        route.path
                    )));
                }
                None => routes.push(Route {
                    path: entry.path,
                    segments: segments(entry.path),
                    methods: vec![(entry.method, entry.serve)],
                }),
            }
        }
        Ok(routes)
    }

    /// An axum router that answers every request through the catalog.
    pub fn router(
        self,
        authenticate: Authenticate,
    ) -> Result<axum::Router<AppContext>, DefinitionError> {
        let routes = Arc::new(self.routes()?);
        Ok(
            axum::Router::new().fallback(move |State(ctx): State<AppContext>, request: Request| {
                let routes = Arc::clone(&routes);
                async move { handle(&routes, authenticate, &ctx.db, request).await }
            }),
        )
    }
}

/// The route and its path parameters, compared on the percent-decoded path as Django does.
fn find<'r>(routes: &'r [Route], path: &str) -> Option<(&'r Route, Raw)> {
    let parts: Vec<&str> = path.strip_prefix('/')?.split('/').collect();
    routes.iter().find_map(|route| {
        if route.segments.len() != parts.len() {
            return None;
        }
        let mut parameters = Map::new();
        for (segment, part) in route.segments.iter().zip(&parts) {
            match segment {
                Segment::Literal(literal) if literal == part => {}
                Segment::Parameter(name) if !part.is_empty() => {
                    parameters.insert((*name).to_owned(), Value::String((*part).to_owned()));
                }
                _ => return None,
            }
        }
        Some((route, parameters))
    })
}

async fn handle(
    routes: &[Route],
    authenticate: Authenticate,
    db: &DatabaseConnection,
    request: Request,
) -> Response {
    let path = percent_encoding::percent_decode_str(request.uri().path())
        .decode_utf8_lossy()
        .into_owned();
    let Some((route, parameters)) = find(routes, &path) else {
        return django_page(
            StatusCode::NOT_FOUND,
            "Not Found",
            "The requested resource was not found on this server.",
        );
    };
    let allow: Vec<&str> = route
        .methods
        .iter()
        .map(|(m, _)| m.as_str())
        .chain(["OPTIONS"])
        .collect();
    let mut response = dispatch(route, authenticate, db, request, parameters).await;
    if let Ok(value) = HeaderValue::from_str(&allow.join(", ")) {
        response.headers_mut().insert(header::ALLOW, value);
    }
    response
}

/// DRF's order: content negotiation, authentication, the method, then the inputs.
async fn dispatch(
    route: &Route,
    authenticate: Authenticate,
    db: &DatabaseConnection,
    request: Request,
    parameters: Raw,
) -> Response {
    let headers = request.headers();
    if !accepts_json(text(headers, header::ACCEPT).unwrap_or("*/*")) {
        return detail(
            StatusCode::NOT_ACCEPTABLE,
            "Could not satisfy the request Accept header.",
        );
    }
    let actor = match credentials(
        headers
            .get(header::AUTHORIZATION)
            .map(HeaderValue::as_bytes),
    ) {
        Credentials::Missing => {
            return unauthorized("Authentication credentials were not provided.");
        }
        Credentials::Invalid(message) => return unauthorized(message),
        Credentials::Basic(username, password) => {
            match authenticate(db, &username, &password).await {
                Err(error) => return server_error(&error.to_string()),
                Ok(None) => return unauthorized("Invalid username/password."),
                Ok(Some(actor)) if !actor.active => {
                    return unauthorized("User inactive or deleted.");
                }
                Ok(Some(actor)) => actor,
            }
        }
    };
    if request.method() == axum::http::Method::OPTIONS {
        return json(StatusCode::OK, METADATA.as_bytes().to_vec());
    }
    let method = request.method().as_str();
    let Some(&(method, serve)) = route.methods.iter().find(|(m, _)| m.as_str() == method) else {
        return detail(
            StatusCode::METHOD_NOT_ALLOWED,
            &format!("Method \"{method}\" not allowed."),
        );
    };
    match inputs(method, request, parameters).await {
        Ok(raw) => serve(db.clone(), actor, raw).await,
        Err(response) => response,
    }
}

/// The view description DRF's OPTIONS answer shows.
const METADATA: &str = r#"{"name":"Feature","description":"Every feature exposed on one path; the request method picks the feature.","renders":["application/json"],"parses":["application/json"]}"#;

// ponytail: Django refuses bodies over 2.5 MB; this answers them as unreadable instead.
const BODY_LIMIT: usize = 2_621_440;

/// Body or query inputs, merged with the path parameters, which nothing may repeat.
async fn inputs(method: Method, request: Request, parameters: Raw) -> Result<Raw, Response> {
    let content_type = text(request.headers(), header::CONTENT_TYPE)
        .unwrap_or("")
        .to_owned();
    let query = request.uri().query().map(str::to_owned);
    let data = if method.body() {
        let body = axum::body::to_bytes(request.into_body(), BODY_LIMIT)
            .await
            .map_err(|e| detail(StatusCode::BAD_REQUEST, &e.to_string()))?;
        body_inputs(&content_type, &body)?
    } else {
        query_inputs(query.as_deref()).map_err(invalid_input)?
    };
    let Value::Object(mut data) = data else {
        return Err(invalid_input(Issues::each(
            ["non_field_errors".to_owned()],
            "invalid",
        )));
    };
    if data.contains_key("actor") {
        return Err(invalid_input(Issues::each(["actor".to_owned()], "unknown")));
    }
    let clash: Vec<String> = data
        .keys()
        .filter(|k| parameters.contains_key(*k))
        .cloned()
        .collect();
    if !clash.is_empty() {
        return Err(invalid_input(Issues::each(clash, "path_parameter")));
    }
    data.extend(parameters);
    Ok(data)
}

/// DRF's request.data: no body is `{}`; a body needs a JSON content type.
fn body_inputs(content_type: &str, body: &[u8]) -> Result<Value, Response> {
    if body.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    if !media_matches(content_type) {
        return Err(detail(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            &format!("Unsupported media type \"{content_type}\" in request."),
        ));
    }
    // ponytail: the message is serde's, not Python's json module's; no recorded case parses bad JSON.
    serde_json::from_slice(body)
        .map_err(|e| detail(StatusCode::BAD_REQUEST, &format!("JSON parse error - {e}")))
}

/// Scalar inputs only: a repeated key is ambiguous, so it is rejected, not guessed.
fn query_inputs(query: Option<&str>) -> Result<Value, Issues> {
    let mut data = Map::new();
    let mut repeated = Vec::new();
    for (key, value) in form_urlencoded::parse(query.unwrap_or("").as_bytes()) {
        if data
            .insert(key.to_string(), Value::String(value.into_owned()))
            .is_some()
            && !repeated.contains(&key)
        {
            repeated.push(key);
        }
    }
    if repeated.is_empty() {
        Ok(Value::Object(data))
    } else {
        Err(Issues::each(
            repeated.into_iter().map(String::from),
            "multiple",
        ))
    }
}

/// DRF's media type match against `application/json`: `*` matches anything, parameters are ignored.
fn media_matches(media_type: &str) -> bool {
    let full = media_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let (main, sub) = full.split_once('/').unwrap_or((&full, ""));
    (sub == "*" || sub == "json") && (main == "*" || main == "application")
}

fn accepts_json(accept: &str) -> bool {
    accept.split(',').any(|token| media_matches(token.trim()))
}

#[derive(Debug, PartialEq, Eq)]
enum Credentials {
    Missing,
    Invalid(&'static str),
    Basic(String, String),
}

const NOT_BASE64: &str = "Invalid basic header. Credentials not correctly base64 encoded.";

/// DRF's BasicAuthentication. Python's lenient base64 drops characters outside the alphabet.
fn credentials(header: Option<&[u8]>) -> Credentials {
    let parts: Vec<&[u8]> = header
        .unwrap_or_default()
        .split(u8::is_ascii_whitespace)
        .filter(|p| !p.is_empty())
        .collect();
    match parts.as_slice() {
        [scheme, ..] if !scheme.eq_ignore_ascii_case(b"basic") => Credentials::Missing,
        [] => Credentials::Missing,
        [_] => Credentials::Invalid("Invalid basic header. No credentials provided."),
        [_, encoded] => {
            let alphabet: Vec<u8> = encoded
                .iter()
                .copied()
                .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
                .collect();
            let lenient = GeneralPurpose::new(
                &base64::alphabet::STANDARD,
                GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
            );
            let Ok(decoded) = lenient.decode(alphabet) else {
                return Credentials::Invalid(NOT_BASE64);
            };
            let text = String::from_utf8(decoded)
                .unwrap_or_else(|e| e.into_bytes().iter().map(|&b| char::from(b)).collect());
            match text.split_once(':') {
                Some((username, password)) => {
                    Credentials::Basic(username.to_owned(), password.to_owned())
                }
                None => Credentials::Invalid(NOT_BASE64),
            }
        }
        _ => Credentials::Invalid(
            "Invalid basic header. Credentials string should not contain spaces.",
        ),
    }
}

fn serve<F: Feature<Actor = Actor>>(
    db: DatabaseConnection,
    actor: Actor,
    raw: Raw,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let Some(endpoint) = F::EXPOSE else {
            return server_error("serve called for a feature without EXPOSE");
        };
        let no_content = endpoint.status == 204;
        // Rendering happens before the commit, so an Output that cannot be rendered rolls back.
        let render = |output: &F::Output| {
            if no_content {
                Ok(Vec::new())
            } else {
                render(output)
            }
        };
        match run_then::<F, Vec<u8>>(&db, Some(&actor), raw, render).await {
            Ok(_) if no_content => empty(StatusCode::NO_CONTENT),
            Ok((_, body)) => json(status(endpoint.status), body),
            Err(Error::Input(issues)) => invalid_input(issues),
            Err(Error::PermissionDenied) => {
                heim_error(StatusCode::FORBIDDEN, PERMISSION_DENIED, None)
            }
            Err(Error::Failure(failure)) => heim_error(
                status((endpoint.errors)(failure).status()),
                (failure.code(), failure.message()),
                None,
            ),
            Err(Error::Contract(message)) => server_error(&message),
            Err(Error::Db(error)) => server_error(&error.to_string()),
        }
    })
}

/// Compact JSON with U+2028 and U+2029 escaped, as DRF's JSONRenderer writes it.
fn render<T: Serialize>(output: &T) -> Result<Vec<u8>, String> {
    let text = serde_json::to_string(output)
        .map_err(|_| "Output cannot be rendered as JSON.".to_owned())?;
    Ok(text
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
        .into_bytes())
}

fn status(code: u16) -> StatusCode {
    StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

fn text(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

fn response(status: StatusCode, content_type: &'static str, body: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}

fn json(status: StatusCode, body: Vec<u8>) -> Response {
    response(status, "application/json", body)
}

/// Django's HttpResponse without content.
fn empty(status: StatusCode) -> Response {
    response(status, "text/html; charset=utf-8", Vec::new())
}

/// A DRF transport error: `{"detail": ...}`.
fn detail(status: StatusCode, message: &str) -> Response {
    #[derive(Serialize)]
    struct Detail<'a> {
        detail: &'a str,
    }
    json(
        status,
        render(&Detail { detail: message }).unwrap_or_default(),
    )
}

fn unauthorized(message: &str) -> Response {
    let mut response = detail(StatusCode::UNAUTHORIZED, message);
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Basic realm=\"api\""),
    );
    response
}

/// A Heim error: `{"error": {"code", "message", "issues"?}}`.
fn heim_error(
    status: StatusCode,
    (code, message): (&str, &str),
    issues: Option<&Issues>,
) -> Response {
    #[derive(Serialize)]
    struct Payload<'a> {
        code: &'a str,
        message: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        issues: Option<&'a Issues>,
    }
    #[derive(Serialize)]
    struct Body<'a> {
        error: Payload<'a>,
    }
    json(
        status,
        render(&Body {
            error: Payload {
                code,
                message,
                issues,
            },
        })
        .unwrap_or_default(),
    )
}

fn invalid_input(issues: Issues) -> Response {
    heim_error(StatusCode::BAD_REQUEST, INVALID_INPUT, Some(&issues))
}

/// Django's plain error page, as it answers with DEBUG off.
fn django_page(status: StatusCode, title: &str, details: &str) -> Response {
    let page = format!(
        "\n<!doctype html>\n<html lang=\"en\">\n<head>\n  <title>{title}</title>\n</head>\n<body>\n  <h1>{title}</h1><p>{details}</p>\n</body>\n</html>\n"
    );
    response(status, "text/html; charset=utf-8", page.into_bytes())
}

/// A bug: the transaction rolled back, the cause goes to the log, the client sees Django's 500.
fn server_error(cause: &str) -> Response {
    tracing::error!(cause, "feature failed");
    django_page(StatusCode::INTERNAL_SERVER_ERROR, "Server Error (500)", "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD;

    fn basic(text: &str) -> Vec<u8> {
        format!("Basic {}", STANDARD.encode(text)).into_bytes()
    }

    #[test]
    fn credentials_follow_drf() {
        assert_eq!(credentials(None), Credentials::Missing);
        assert_eq!(credentials(Some(b"Bearer abc")), Credentials::Missing);
        assert_eq!(
            credentials(Some(b"Basic")),
            Credentials::Invalid("Invalid basic header. No credentials provided.")
        );
        assert_eq!(
            credentials(Some(b"Basic !!!")),
            Credentials::Invalid(NOT_BASE64)
        );
        assert_eq!(
            credentials(Some(b"Basic a b")),
            Credentials::Invalid(
                "Invalid basic header. Credentials string should not contain spaces."
            )
        );
        assert_eq!(
            credentials(Some(&basic("alice:pa:ss"))),
            Credentials::Basic("alice".into(), "pa:ss".into())
        );
        assert_eq!(
            credentials(Some(&basic("nocolon"))),
            Credentials::Invalid(NOT_BASE64)
        );
        assert_eq!(
            credentials(Some(b"bAsIc YWxpY2U6YQ==")),
            Credentials::Basic("alice".into(), "a".into())
        );
    }

    #[test]
    fn media_types_match_like_drf() {
        for ok in [
            "*/*",
            "application/json",
            "application/*",
            "Application/JSON; q=0.5",
            "*/json",
        ] {
            assert!(media_matches(ok), "{ok}");
        }
        for bad in ["text/html", "", "application/xml", "json"] {
            assert!(!media_matches(bad), "{bad}");
        }
        assert!(accepts_json("text/html, application/json"));
    }

    #[test]
    fn query_rejects_repeated_keys_sorted() {
        assert_eq!(
            query_inputs(Some("done=true&page")),
            Ok(serde_json::json!({"done": "true", "page": ""}))
        );
        let issues = query_inputs(Some("b=1&a=1&b=2&a=3&b=4")).unwrap_err();
        assert_eq!(
            issues,
            Issues::each(["a".to_owned(), "b".to_owned()], "multiple")
        );
    }

    #[test]
    fn find_matches_decoded_segments() {
        fn nothing(_: DatabaseConnection, _: Actor, _: Raw) -> BoxFuture<'static, Response> {
            Box::pin(async { empty(StatusCode::OK) })
        }
        let routes = vec![Route {
            path: "/todos/{todo}",
            segments: segments("/todos/{todo}"),
            methods: vec![(Method::Get, nothing)],
        }];
        let (_, parameters) = find(&routes, "/todos/a b").unwrap();
        assert_eq!(parameters["todo"], "a b");
        assert!(find(&routes, "/todos/").is_none());
        assert!(find(&routes, "/todos").is_none());
        assert!(find(&routes, "/todos/1/x").is_none());
    }
}

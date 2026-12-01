//! HTTP exposure. Each constructor fixes the method and its allowed success status, and checks
//! the path when the declaring constant is evaluated, so a bad declaration does not compile.

use crate::feature::{Effects, Feature, NoContent};
use crate::input::Inputs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Patch,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }

    /// Inputs come from a JSON body, otherwise from the query string.
    pub fn body(self) -> bool {
        matches!(self, Self::Post | Self::Patch)
    }
}

/// A 4xx status for a domain failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientError(u16);

impl ClientError {
    pub const BAD_REQUEST: Self = Self::new::<400>();
    pub const FORBIDDEN: Self = Self::new::<403>();
    pub const NOT_FOUND: Self = Self::new::<404>();
    pub const CONFLICT: Self = Self::new::<409>();
    pub const UNPROCESSABLE: Self = Self::new::<422>();

    /// Any other 4xx: `ClientError::new::<410>()`. Anything else does not compile.
    pub const fn new<const STATUS: u16>() -> Self {
        const {
            assert!(
                STATUS >= 400 && STATUS < 500,
                "Domain error status must be in 400..499."
            )
        };
        Self(STATUS)
    }

    pub fn status(self) -> u16 {
        self.0
    }
}

/// The status of every domain failure. A `match` over the failure enum is exhaustive, so no
/// failure can be left without a status.
pub type Errors<F> = fn(<F as Feature>::Failure) -> ClientError;

/// The `errors` of a feature without domain failures.
pub fn no_failures(failure: crate::NoFailure) -> ClientError {
    match failure {}
}

/// One method on one path. `{name}` segments are inputs taken from the URL.
pub struct Endpoint<F: Feature> {
    pub method: Method,
    pub path: &'static str,
    pub status: u16,
    pub errors: Errors<F>,
}

impl<F: Feature> Clone for Endpoint<F> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<F: Feature> Copy for Endpoint<F> {}

impl<F: Feature> Endpoint<F> {
    const fn new(method: Method, path: &'static str, status: u16, errors: Errors<F>) -> Self {
        check_path(path, F::Inputs::NAMES);
        Self {
            method,
            path,
            status,
            errors,
        }
    }

    /// Read-only: inputs from the query string, 200.
    pub const fn get(path: &'static str, errors: Errors<F>) -> Self {
        const {
            assert!(
                F::WRITES.is_empty() && F::Effects::NAMES.is_empty(),
                "GET is read-only: WRITES and Effects must be empty."
            )
        };
        Self::new(Method::Get, path, 200, errors)
    }

    /// Inputs from a JSON body, 200.
    pub const fn post(path: &'static str, errors: Errors<F>) -> Self {
        Self::new(Method::Post, path, 200, errors)
    }

    /// Inputs from a JSON body, 201.
    pub const fn post_created(path: &'static str, errors: Errors<F>) -> Self {
        Self::new(Method::Post, path, 201, errors)
    }

    /// Inputs from a JSON body, 200.
    pub const fn patch(path: &'static str, errors: Errors<F>) -> Self {
        Self::new(Method::Patch, path, 200, errors)
    }

    /// Inputs from the query string, 200 with the Output.
    pub const fn delete(path: &'static str, errors: Errors<F>) -> Self {
        Self::new(Method::Delete, path, 200, errors)
    }
}

impl<F: Feature<Output = NoContent>> Endpoint<F> {
    /// Inputs from the query string, 204 without a body: only for an Output with no fields.
    pub const fn delete_no_content(path: &'static str, errors: Errors<F>) -> Self {
        Self::new(Method::Delete, path, 204, errors)
    }
}

const fn is_literal(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// `(start, end)` of the name inside each `{name}` segment, checked as it goes.
const fn parameter(path: &[u8], start: usize, end: usize) -> (usize, usize) {
    let (first, last) = (start + 1, end - 1);
    assert!(
        path[end - 1] == b'}',
        "Path segments are literal or {{name}}."
    );
    assert!(
        first < last && (path[first].is_ascii_lowercase() || path[first] == b'_'),
        "Bad path parameter name."
    );
    let mut i = first;
    while i < last {
        let b = path[i];
        assert!(
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_',
            "Bad path parameter name."
        );
        i += 1;
    }
    (first, last)
}

const fn same_bytes(path: &[u8], a: (usize, usize), b: &[u8]) -> bool {
    if a.1 - a.0 != b.len() {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        if path[a.0 + i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// An absolute path of literal or `{name}` segments; every name is an input and appears once.
pub const fn check_path(path: &str, names: &[&str]) {
    let bytes = path.as_bytes();
    assert!(
        bytes.len() > 1 && bytes[0] == b'/' && bytes[1] != b'/',
        "Path must be absolute with one or more segments."
    );
    let mut seen: [(usize, usize); 16] = [(0, 0); 16];
    let mut count = 0;
    let mut start = 1;
    while start < bytes.len() {
        let mut end = start;
        while end < bytes.len() && bytes[end] != b'/' {
            end += 1;
        }
        assert!(end > start, "Path segments cannot be empty.");
        if bytes[start] == b'{' {
            let name = parameter(bytes, start, end);
            let mut known = false;
            let mut n = 0;
            while n < names.len() {
                known = known || same_bytes(bytes, name, names[n].as_bytes());
                n += 1;
            }
            assert!(known, "Every path parameter must be declared in Inputs.");
            let mut s = 0;
            while s < count {
                let (a, b) = seen[s];
                assert!(
                    !same_bytes(bytes, name, bytes.split_at(b).0.split_at(a).1),
                    "Path repeats a parameter."
                );
                s += 1;
            }
            assert!(count < seen.len(), "Too many path parameters.");
            seen[count] = name;
            count += 1;
        } else {
            let mut i = start;
            while i < end {
                assert!(
                    is_literal(bytes[i]),
                    "Path segments are literal or {{name}}."
                );
                i += 1;
            }
        }
        start = end + 1;
    }
}

/// A path segment, as routing compares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Segment {
    Literal(&'static str),
    Parameter(&'static str),
}

pub(crate) fn segments(path: &'static str) -> Vec<Segment> {
    path[1..]
        .split('/')
        .map(
            |s| match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                Some(name) => Segment::Parameter(name),
                None => Segment::Literal(s),
            },
        )
        .collect()
}

/// The path with parameter names erased: `/todos/{}`. Two routes with one shape conflict.
pub(crate) fn shape(path: &'static str) -> Vec<Option<&'static str>> {
    segments(path)
        .into_iter()
        .map(|s| match s {
            Segment::Literal(l) => Some(l),
            Segment::Parameter(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_paths_pass() {
        check_path("/todos", &[]);
        check_path("/todos/{todo}", &["todo"]);
        check_path("/a-b/{x}/c_d/{y}/", &["x", "y"]);
    }

    #[test]
    #[should_panic(expected = "declared in Inputs")]
    fn path_parameters_must_be_inputs() {
        check_path("/todos/{todo}", &["id"]);
    }

    #[test]
    #[should_panic(expected = "repeats")]
    fn path_parameters_appear_once() {
        check_path("/{a}/{a}", &["a"]);
    }

    #[test]
    #[should_panic(expected = "absolute")]
    fn paths_are_absolute() {
        check_path("todos", &[]);
    }

    #[test]
    #[should_panic(expected = "literal or {name}")]
    fn segments_are_literal_or_parameters() {
        check_path("/to.dos", &[]);
    }

    #[test]
    #[should_panic(expected = "empty")]
    fn segments_are_not_empty() {
        check_path("/a//b", &[]);
    }

    #[test]
    fn shapes_erase_parameter_names() {
        assert_eq!(shape("/todos/{todo}"), shape("/todos/{id}"));
        assert_ne!(shape("/todos/{todo}"), shape("/todos"));
    }
}

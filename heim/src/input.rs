//! Scalar inputs, validated once at the boundary with Django REST framework's rules.
//!
//! A field's Rust type decides whether it is required: `String` must be sent,
//! `Option<String>` may be left out. A sent `null` is always the issue `null`.

use std::marker::PhantomData;

use serde::Serialize;
use serde::ser::SerializeMap;
use serde_json::{Map, Number, Value};

/// Raw inputs as they arrive: a JSON object, or query and path values as JSON strings.
pub type Raw = Map<String, Value>;

/// One reason an input was refused: a stable code, and the message Django REST
/// framework gives for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub code: &'static str,
    pub message: String,
}

impl Issue {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// An issue the transport raises, with its fixed message.
    fn transport(code: &'static str) -> Self {
        let message = match code {
            "unknown" => "This input is not accepted.",
            "multiple" => "This input was sent more than once.",
            "path_parameter" => "This input is set by the path.",
            "invalid" => "Invalid data. Expected a dictionary.",
            _ => "Invalid input.",
        };
        Self::new(code, message)
    }
}

/// Issues per input name, in the order they were found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Issues(Vec<(String, Vec<Issue>)>);

impl Issues {
    pub fn push(&mut self, name: &str, issue: Issue) {
        match self.0.iter_mut().find(|(n, _)| n == name) {
            Some((_, issues)) => issues.push(issue),
            None => self.0.push((name.to_owned(), vec![issue])),
        }
    }

    /// Django REST framework's error body: `{"name": ["message", ...]}`.
    pub fn drf(&self) -> Value {
        Value::Object(
            self.0
                .iter()
                .map(|(name, issues)| {
                    let messages = issues.iter().map(|i| Value::String(i.message.clone()));
                    (name.clone(), Value::Array(messages.collect()))
                })
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One issue with the same code for each name, sorted by name.
    pub fn each(names: impl IntoIterator<Item = String>, code: &'static str) -> Self {
        let mut names: Vec<String> = names.into_iter().collect();
        names.sort();
        Self(
            names
                .into_iter()
                .map(|n| (n, vec![Issue::transport(code)]))
                .collect(),
        )
    }

    /// Each name with its issue codes.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Vec<&'static str>)> {
        self.0
            .iter()
            .map(|(n, issues)| (n.as_str(), issues.iter().map(|i| i.code).collect()))
    }
}

/// `{"name": [{"code": "..."}]}`, the wire shape of input issues.
impl Serialize for Issues {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Code {
            code: &'static str,
        }
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, issues) in &self.0 {
            let codes: Vec<Code> = issues.iter().map(|i| Code { code: i.code }).collect();
            map.serialize_entry(name, &codes)?;
        }
        map.end()
    }
}

/// A feature's inputs: written with [`inputs!`](crate::inputs).
pub trait Inputs: Sized + Send + Sync + 'static {
    /// Input names, in declaration order.
    const NAMES: &'static [&'static str];
    /// Parse inputs whose names are all known. Issues come in declaration order.
    fn parse(raw: &Raw) -> Result<Self, Issues>;
    /// Each input with its rules, for inspection.
    fn describe() -> Vec<(&'static str, Spec)>;
}

/// What a field accepts, for inspection and schemas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Spec {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_value: Option<i128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_value: Option<i128>,
}

/// One scalar kind: how a raw JSON value becomes a Rust value.
pub trait Kind: Copy + Send + Sync + 'static {
    type Value: Send + Sync + 'static;
    fn parse(&self, value: &Value) -> Result<Self::Value, Vec<Issue>>;
    fn spec(&self) -> Spec;
}

/// A field declaration. `T` is the Rust type the parsed value lands in.
#[derive(Debug, Clone, Copy)]
pub struct Field<K, T> {
    kind: K,
    required: bool,
    _value: PhantomData<fn() -> T>,
}

impl<K: Kind> Field<K, K::Value> {
    const fn required(kind: K) -> Self {
        Self {
            kind,
            required: true,
            _value: PhantomData,
        }
    }

    /// The field may be left out; its value is then `None`.
    pub const fn optional(self) -> Field<K, Option<K::Value>> {
        Field {
            kind: self.kind,
            required: false,
            _value: PhantomData,
        }
    }
}

/// How a field's value fills its Rust type: present, or absent when optional.
pub trait Slot<V>: Sized {
    fn present(value: V) -> Self;
    fn absent() -> Option<Self>;
}

impl<V> Slot<V> for V {
    fn present(value: V) -> Self {
        value
    }
    fn absent() -> Option<Self> {
        None
    }
}

impl<V> Slot<V> for Option<V> {
    fn present(value: V) -> Self {
        Some(value)
    }
    fn absent() -> Option<Self> {
        Some(None)
    }
}

impl<K: Kind, T: Slot<K::Value>> Field<K, T> {
    /// The parsed value, or `None` after recording why it is missing or invalid.
    pub fn take(&self, name: &str, raw: &Raw, issues: &mut Issues) -> Option<T> {
        let found = match raw.get(name) {
            None if self.required => Err(vec![Issue::new("required", "This field is required.")]),
            None => return T::absent(),
            Some(Value::Null) => Err(vec![Issue::new("null", "This field may not be null.")]),
            Some(value) => self.kind.parse(value),
        };
        match found {
            Ok(value) => Some(T::present(value)),
            Err(found) => {
                for issue in found {
                    issues.push(name, issue);
                }
                None
            }
        }
    }

    pub fn spec(&self) -> Spec {
        Spec {
            required: self.required,
            ..self.kind.spec()
        }
    }
}

const fn spec(kind: &'static str) -> Spec {
    Spec {
        kind,
        required: true,
        min_length: None,
        max_length: None,
        min_value: None,
        max_value: None,
    }
}

/// Text, trimmed. Numbers are accepted as their Python text; booleans are not.
#[derive(Debug, Clone, Copy)]
pub struct Char {
    min_length: Option<usize>,
    max_length: Option<usize>,
}

pub const fn char() -> Field<Char, String> {
    Field::required(Char {
        min_length: None,
        max_length: None,
    })
}

impl<T> Field<Char, T> {
    pub const fn max_length(mut self, max: usize) -> Self {
        self.kind.max_length = Some(max);
        self
    }
    pub const fn min_length(mut self, min: usize) -> Self {
        self.kind.min_length = Some(min);
        self
    }
}

impl Kind for Char {
    type Value = String;

    fn parse(&self, value: &Value) -> Result<String, Vec<Issue>> {
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => python_number(number),
            _ => return Err(vec![Issue::new("invalid", "Not a valid string.")]),
        };
        let text = python_strip(&text);
        if text.is_empty() {
            return Err(vec![Issue::new("blank", "This field may not be blank.")]);
        }
        let length = text.chars().count();
        let mut issues = Vec::new();
        if let Some(max) = self.max_length.filter(|max| length > *max) {
            issues.push(Issue::new(
                "max_length",
                format!("Ensure this field has no more than {max} characters."),
            ));
        }
        if let Some(min) = self.min_length.filter(|min| length < *min) {
            issues.push(Issue::new(
                "min_length",
                format!("Ensure this field has at least {min} characters."),
            ));
        }
        if text.contains('\0') {
            issues.push(Issue::new(
                "null_characters_not_allowed",
                "Null characters are not allowed.",
            ));
        }
        if issues.is_empty() {
            Ok(text.to_owned())
        } else {
            Err(issues)
        }
    }

    fn spec(&self) -> Spec {
        Spec {
            min_length: self.min_length,
            max_length: self.max_length,
            ..spec("CharField")
        }
    }
}

/// `true`/`false`, `1`/`0`, and the strings `yes`, `on`, `t`... in any case.
#[derive(Debug, Clone, Copy)]
pub struct Boolean;

pub const fn boolean() -> Field<Boolean, bool> {
    Field::required(Boolean)
}

const TRUE: [&str; 6] = ["t", "y", "yes", "true", "on", "1"];
const FALSE: [&str; 6] = ["f", "n", "no", "false", "off", "0"];

impl Kind for Boolean {
    type Value = bool;

    fn parse(&self, value: &Value) -> Result<bool, Vec<Issue>> {
        let found = match value {
            Value::Bool(b) => Some(*b),
            Value::String(text) => {
                let text = text.to_lowercase();
                if TRUE.contains(&text.as_str()) {
                    Some(true)
                } else if FALSE.contains(&text.as_str()) {
                    Some(false)
                } else {
                    None
                }
            }
            // Python compares numbers by value: 1.0 == 1 and -0.0 == 0.
            Value::Number(n) => match n.as_f64() {
                Some(1.0) => Some(true),
                Some(0.0) => Some(false),
                _ => None,
            },
            _ => None,
        };
        found.ok_or_else(|| vec![Issue::new("invalid", "Must be a valid boolean.")])
    }

    fn spec(&self) -> Spec {
        spec("BooleanField")
    }
}

/// An integer, parsed from its text like Python's `int()`. `"1.0"` is 1; `"1.5"` is invalid.
#[derive(Debug, Clone, Copy)]
pub struct Integer {
    min_value: Option<i128>,
    max_value: Option<i128>,
}

// ponytail: i128 holds 38 digits; Python has no limit. Longer integers are `invalid` here.
pub const fn integer() -> Field<Integer, i128> {
    Field::required(Integer {
        min_value: None,
        max_value: None,
    })
}

impl<T> Field<Integer, T> {
    pub const fn min_value(mut self, min: i128) -> Self {
        self.kind.min_value = Some(min);
        self
    }
    pub const fn max_value(mut self, max: i128) -> Self {
        self.kind.max_value = Some(max);
        self
    }
}

const MAX_STRING_LENGTH: usize = 1000;

impl Kind for Integer {
    type Value = i128;

    fn parse(&self, value: &Value) -> Result<i128, Vec<Issue>> {
        let invalid = || vec![Issue::new("invalid", "A valid integer is required.")];
        let text = match value {
            Value::String(text) if text.chars().count() > MAX_STRING_LENGTH => {
                return Err(vec![Issue::new(
                    "max_string_length",
                    "String value too large.",
                )]);
            }
            Value::String(text) => text.clone(),
            Value::Number(number) => python_number(number),
            _ => return Err(invalid()),
        };
        let number = python_int(strip_decimal_zeros(&text)).ok_or_else(invalid)?;
        let mut issues = Vec::new();
        if let Some(max) = self.max_value.filter(|max| number > *max) {
            issues.push(Issue::new(
                "max_value",
                format!("Ensure this value is less than or equal to {max}."),
            ));
        }
        if let Some(min) = self.min_value.filter(|min| number < *min) {
            issues.push(Issue::new(
                "min_value",
                format!("Ensure this value is greater than or equal to {min}."),
            ));
        }
        if issues.is_empty() {
            Ok(number)
        } else {
            Err(issues)
        }
    }

    fn spec(&self) -> Spec {
        Spec {
            min_value: self.min_value,
            max_value: self.max_value,
            ..spec("IntegerField")
        }
    }
}

/// Python's `str.isspace`: Rust's whitespace plus the ASCII separators 0x1C to 0x1F.
fn python_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn python_strip(text: &str) -> &str {
    text.trim_matches(python_space)
}

/// DRF's `re.sub(r'\.0*\s*$', '', text)`: drop a trailing `.`, zeros and spaces.
fn strip_decimal_zeros(text: &str) -> &str {
    for (i, c) in text.char_indices() {
        if c == '.'
            && text[i + 1..]
                .trim_start_matches('0')
                .chars()
                .all(python_space)
        {
            return &text[..i];
        }
    }
    text
}

/// Python's `int(text)` in base 10: spaces around, a sign, `_` between digits.
fn python_int(text: &str) -> Option<i128> {
    let text = python_strip(text);
    let (negative, digits) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
    {
        return None;
    }
    let mut number: i128 = 0;
    for c in digits.chars().filter(|&c| c != '_') {
        let digit = i128::from(c.to_digit(10)?);
        number = number
            .checked_mul(10)?
            .checked_add(if negative { -digit } else { digit })?;
    }
    Some(number)
}

/// Python's `str()` of a JSON number: integers as digits, floats as `repr`.
fn python_number(number: &Number) -> String {
    match number.as_f64() {
        Some(x) if number.is_f64() => python_float(x),
        _ => number.to_string(),
    }
}

/// Python's `repr(float)`: shortest digits, scientific below 1e-4 and from 1e16.
fn python_float(x: f64) -> String {
    let scientific = format!("{x:e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let Ok(exponent) = exponent.parse::<i32>() else {
        return scientific;
    };
    if (-4..16).contains(&exponent) {
        let text = x.to_string();
        return if text.contains('.') {
            text
        } else {
            format!("{text}.0")
        };
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{mantissa}e{sign}{:02}", exponent.abs())
}

/// Declares an inputs struct and its fields in one place.
///
/// ```
/// heim::inputs! {
///     pub struct UpdateTodoInputs {
///         todo: i128 = heim::input::integer().min_value(1),
///         title: Option<String> = heim::input::char().max_length(200).optional(),
///     }
/// }
/// ```
#[macro_export]
macro_rules! inputs {
    ($(#[$meta:meta])* $vis:vis struct $name:ident { $($field:ident : $ty:ty = $spec:expr),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq)]
        $vis struct $name { $(pub $field: $ty),* }

        const _: () = $crate::input::check_names(&[$(stringify!($field)),*]);

        impl $crate::Inputs for $name {
            const NAMES: &'static [&'static str] = &[$(stringify!($field)),*];

            fn parse(raw: &$crate::input::Raw) -> ::core::result::Result<Self, $crate::input::Issues> {
                let mut issues = $crate::input::Issues::default();
                $(let $field: ::core::option::Option<$ty> = $spec.take(stringify!($field), raw, &mut issues);)*
                match ($($field,)*) {
                    ($(::core::option::Option::Some($field),)*) if issues.is_empty() => {
                        ::core::result::Result::Ok(Self { $($field),* })
                    }
                    _ => ::core::result::Result::Err(issues),
                }
            }

            fn describe() -> ::std::vec::Vec<(&'static str, $crate::input::Spec)> {
                ::std::vec![$((stringify!($field), $spec.spec())),*]
            }
        }
    };
}

/// `actor` is reserved for authorization.
pub const fn check_names(names: &[&str]) {
    let mut i = 0;
    while i < names.len() {
        assert!(
            !crate::failure::same(names[i], "actor"),
            "Input name 'actor' is reserved for authorization."
        );
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse<K: Kind>(
        field: Field<K, K::Value>,
        value: Value,
    ) -> Result<K::Value, Vec<&'static str>> {
        let raw = json!({ "f": value });
        let mut issues = Issues::default();
        field
            .take("f", raw.as_object().unwrap(), &mut issues)
            .ok_or_else(|| issues.iter().next().unwrap().1)
    }

    #[test]
    fn char_follows_drf() {
        let title = || char().max_length(5);
        assert_eq!(parse(title(), json!("  hi  ")), Ok("hi".into()));
        assert_eq!(parse(title(), json!(5)), Ok("5".into()));
        assert_eq!(parse(title(), json!(1.5)), Ok("1.5".into()));
        assert_eq!(parse(title(), json!("   ")), Err(vec!["blank"]));
        assert_eq!(parse(title(), json!(true)), Err(vec!["invalid"]));
        assert_eq!(parse(title(), json!([])), Err(vec!["invalid"]));
        assert_eq!(parse(title(), json!(null)), Err(vec!["null"]));
        assert_eq!(parse(title(), json!("abcdef")), Err(vec!["max_length"]));
        assert_eq!(
            parse(title(), json!("ab\0cdef")),
            Err(vec!["max_length", "null_characters_not_allowed"])
        );
        assert_eq!(parse(title(), json!("🦀🦀🦀🦀🦀")), Ok("🦀🦀🦀🦀🦀".into()));
        assert_eq!(
            parse(char().min_length(3), json!("ab")),
            Err(vec!["min_length"])
        );
    }

    #[test]
    fn boolean_follows_drf() {
        for yes in [
            json!(true),
            json!("YES"),
            json!("on"),
            json!("1"),
            json!(1),
            json!(1.0),
        ] {
            assert_eq!(parse(boolean(), yes), Ok(true));
        }
        for no in [
            json!(false),
            json!("False"),
            json!("n"),
            json!("0"),
            json!(0),
            json!(-0.0),
        ] {
            assert_eq!(parse(boolean(), no), Ok(false));
        }
        for bad in [
            json!(""),
            json!("maybe"),
            json!(2),
            json!("null"),
            json!({}),
        ] {
            assert_eq!(parse(boolean(), bad), Err(vec!["invalid"]));
        }
    }

    #[test]
    fn integer_follows_python_int() {
        let id = || integer().min_value(1);
        assert_eq!(parse(id(), json!("12")), Ok(12));
        assert_eq!(parse(id(), json!("1.0")), Ok(1));
        assert_eq!(parse(id(), json!("1.")), Ok(1));
        assert_eq!(parse(id(), json!(" +1_0 ")), Ok(10));
        assert_eq!(parse(id(), json!(3.0)), Ok(3));
        assert_eq!(
            parse(id(), json!("18446744073709551616")),
            Ok(18_446_744_073_709_551_616)
        );
        assert_eq!(parse(id(), json!("-0.0")), Err(vec!["min_value"]));
        assert_eq!(parse(id(), json!("0")), Err(vec!["min_value"]));
        for bad in ["1.5", "1e21", "abc", "1__0", "_1", "", "1.0.0", "0x1"] {
            assert_eq!(parse(id(), json!(bad)), Err(vec!["invalid"]), "{bad}");
        }
        assert_eq!(parse(id(), json!(true)), Err(vec!["invalid"]));
        assert_eq!(
            parse(id(), json!("1".repeat(1001))),
            Err(vec!["max_string_length"])
        );
        assert_eq!(
            parse(integer().max_value(5), json!(6)),
            Err(vec!["max_value"])
        );
    }

    #[test]
    fn issues_render_as_drf_messages() {
        let raw = json!({ "title": "abcdef", "done": "maybe", "n": "0", "s": null });
        let raw = raw.as_object().unwrap();
        let mut issues = Issues::default();
        char().max_length(5).take("title", raw, &mut issues);
        boolean().take("done", raw, &mut issues);
        integer().min_value(1).take("n", raw, &mut issues);
        char().take("s", raw, &mut issues);
        char().take("missing", raw, &mut issues);
        assert_eq!(
            issues.drf(),
            json!({
                "title": ["Ensure this field has no more than 5 characters."],
                "done": ["Must be a valid boolean."],
                "n": ["Ensure this value is greater than or equal to 1."],
                "s": ["This field may not be null."],
                "missing": ["This field is required."],
            })
        );
    }

    #[test]
    fn floats_print_like_python() {
        assert_eq!(python_float(1.5), "1.5");
        assert_eq!(python_float(3.0), "3.0");
        assert_eq!(python_float(1e21), "1e+21");
        assert_eq!(python_float(1.5e16), "1.5e+16");
        assert_eq!(python_float(1e-5), "1e-05");
        assert_eq!(python_float(0.0001), "0.0001");
    }

    #[test]
    fn issues_serialize_in_order() {
        let mut issues = Issues::default();
        issues.push("title", Issue::new("blank", "b"));
        issues.push("done", Issue::new("invalid", "i"));
        issues.push("title", Issue::new("max_length", "m"));
        assert_eq!(
            serde_json::to_string(&issues).unwrap(),
            r#"{"title":[{"code":"blank"},{"code":"max_length"}],"done":[{"code":"invalid"}]}"#
        );
        let sorted = Issues::each(
            ["é".to_owned(), "Apple".to_owned(), "10".to_owned()],
            "unknown",
        );
        assert_eq!(
            sorted.iter().map(|(n, _)| n).collect::<Vec<_>>(),
            ["10", "Apple", "é"]
        );
    }
}

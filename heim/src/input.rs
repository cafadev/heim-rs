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
    /// DRF's body for this input when it is not a list of messages: a list
    /// input reports `{"index": [messages]}` for its bad items.
    pub detail: Option<Value>,
}

impl Issue {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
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
                    if let Some(detail) = issues.iter().find_map(|i| i.detail.clone()) {
                        return (name.clone(), detail);
                    }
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
    /// A sent `null` is a value, not an issue.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub allow_null: bool,
    /// Blank text is a value: `""`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub allow_blank: bool,
    /// The values a choice accepts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<&'static [&'static str]>,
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
    nullable: bool,
    _value: PhantomData<fn() -> T>,
}

impl<K: Kind> Field<K, K::Value> {
    const fn required(kind: K) -> Self {
        Self {
            kind,
            required: true,
            nullable: false,
            _value: PhantomData,
        }
    }

    const fn into<T>(self, required: bool, nullable: bool) -> Field<K, T> {
        Field {
            kind: self.kind,
            required,
            nullable,
            _value: PhantomData,
        }
    }

    /// The field may be left out; its value is then `None`.
    pub const fn optional(self) -> Field<K, Option<K::Value>> {
        self.into(false, false)
    }

    /// The field must be sent, and `null` is a value: `None`. DRF's
    /// `allow_null=True` on a required field.
    pub const fn nullable(self) -> Field<K, Option<K::Value>> {
        self.into(true, true)
    }

    /// Left out, `null` or a value: `None`, `Some(None)` or `Some(Some(v))`,
    /// the three states a partial update tells apart.
    pub const fn optional_nullable(self) -> Field<K, Option<Option<K::Value>>> {
        self.into(false, true)
    }
}

/// How a field's value fills its Rust type: present, absent when optional,
/// null when nullable. `None` from `absent` or `null` means the type cannot
/// hold that state.
pub trait Slot<V>: Sized {
    fn present(value: V) -> Self;
    fn absent() -> Option<Self>;
    fn null() -> Option<Self>;
}

impl<V> Slot<V> for V {
    fn present(value: V) -> Self {
        value
    }
    fn absent() -> Option<Self> {
        None
    }
    fn null() -> Option<Self> {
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
    fn null() -> Option<Self> {
        Some(None)
    }
}

impl<V> Slot<V> for Option<Option<V>> {
    fn present(value: V) -> Self {
        Some(Some(value))
    }
    fn absent() -> Option<Self> {
        Some(None)
    }
    fn null() -> Option<Self> {
        Some(Some(None))
    }
}

impl<K: Kind, T: Slot<K::Value>> Field<K, T> {
    /// The parsed value, or `None` after recording why it is missing or invalid.
    pub fn take(&self, name: &str, raw: &Raw, issues: &mut Issues) -> Option<T> {
        let found = match raw.get(name) {
            None if self.required => Err(vec![Issue::new("required", "This field is required.")]),
            None => return T::absent(),
            Some(Value::Null) if self.nullable => return T::null(),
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
            allow_null: self.nullable,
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
        allow_null: false,
        allow_blank: false,
        choices: None,
    }
}

/// Text, trimmed. Numbers are accepted as their Python text; booleans are not.
#[derive(Debug, Clone, Copy)]
pub struct Char {
    min_length: Option<usize>,
    max_length: Option<usize>,
    allow_blank: bool,
}

pub const fn char() -> Field<Char, String> {
    Field::required(Char {
        min_length: None,
        max_length: None,
        allow_blank: false,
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
    /// Blank or all-space text is the value `""`, as DRF's `allow_blank=True`.
    pub const fn allow_blank(mut self) -> Self {
        self.kind.allow_blank = true;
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
            if self.allow_blank {
                return Ok(String::new());
            }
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
            allow_blank: self.allow_blank,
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

/// One of fixed values, matched exactly against the value's Python `str()`.
#[derive(Debug, Clone, Copy)]
pub struct Choice {
    choices: &'static [&'static str],
}

pub const fn choice(choices: &'static [&'static str]) -> Field<Choice, String> {
    Field::required(Choice { choices })
}

impl Kind for Choice {
    type Value = String;

    fn parse(&self, value: &Value) -> Result<String, Vec<Issue>> {
        let text = python_str(value);
        if self.choices.contains(&text.as_str()) {
            Ok(text)
        } else {
            Err(vec![Issue::new(
                "invalid_choice",
                format!("\"{text}\" is not a valid choice."),
            )])
        }
    }

    fn spec(&self) -> Spec {
        Spec {
            choices: Some(self.choices),
            ..spec("ChoiceField")
        }
    }
}

/// Python's `str()` of a JSON value: text as is, containers as their `repr`.
fn python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => python_repr(other),
    }
}

fn python_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(number) => python_number(number),
        Value::String(text) => format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'")),
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(python_repr).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!(
                    "{}: {}",
                    python_repr(&Value::String(k.clone())),
                    python_repr(v)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// A UUID, as `uuid.UUID(hex=...)` reads text (braces, `urn:uuid:` and dashes
/// anywhere are fine) or `uuid.UUID(int=...)` reads an integer.
#[derive(Debug, Clone, Copy)]
pub struct UuidKind;

pub const fn uuid() -> Field<UuidKind, uuid::Uuid> {
    Field::required(UuidKind)
}

impl Kind for UuidKind {
    type Value = uuid::Uuid;

    fn parse(&self, value: &Value) -> Result<uuid::Uuid, Vec<Issue>> {
        let invalid = || vec![Issue::new("invalid", "Must be a valid UUID.")];
        match value {
            Value::String(text) => {
                let hex = text.replace("urn:", "").replace("uuid:", "");
                let hex = hex.trim_matches(['{', '}']).replace('-', "");
                if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(invalid());
                }
                u128::from_str_radix(&hex, 16)
                    .map(uuid::Uuid::from_u128)
                    .map_err(|_| invalid())
            }
            Value::Number(n) if n.is_u64() => n
                .as_u64()
                .map(|i| uuid::Uuid::from_u128(u128::from(i)))
                .ok_or_else(invalid),
            _ => Err(invalid()),
        }
    }

    fn spec(&self) -> Spec {
        spec("UUIDField")
    }
}

/// A date as Django's `parse_date` reads it: ISO 8601 (`YYYY-MM-DD`,
/// `YYYYMMDD`, `YYYY-Www-D`) or `YYYY-M-D`.
#[derive(Debug, Clone, Copy)]
pub struct DateKind;

pub const fn date() -> Field<DateKind, chrono::NaiveDate> {
    Field::required(DateKind)
}

fn parse_date(text: &str) -> Option<chrono::NaiveDate> {
    use chrono::NaiveDate;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let ymd = |y: &str, m: &str, d: &str| {
        NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
    };
    let week = |y: &str, w: &str, d: &str| {
        let weekday = chrono::Weekday::try_from(d.parse::<u8>().ok()?.checked_sub(1)?).ok()?;
        NaiveDate::from_isoywd_opt(y.parse().ok()?, w.parse().ok()?, weekday)
    };
    let parts: Vec<&str> = text.split('-').collect();
    match parts.as_slice() {
        [y, w, d] if y.len() == 4 && w.len() == 3 && w.starts_with('W') && d.len() == 1 => {
            week(y, &w[1..], d)
        }
        [y, m, d]
            if y.len() == 4
                && digits(y)
                && (1..=2).contains(&m.len())
                && digits(m)
                && (1..=2).contains(&d.len())
                && digits(d) =>
        {
            ymd(y, m, d)
        }
        [compact] if compact.len() == 8 && digits(compact) => {
            ymd(&compact[..4], &compact[4..6], &compact[6..])
        }
        [compact] if compact.len() == 8 && compact.as_bytes()[4] == b'W' => {
            week(&compact[..4], &compact[5..7], &compact[7..])
        }
        _ => None,
    }
}

impl Kind for DateKind {
    type Value = chrono::NaiveDate;

    fn parse(&self, value: &Value) -> Result<chrono::NaiveDate, Vec<Issue>> {
        match value {
            Value::String(text) => parse_date(text),
            _ => None,
        }
        .ok_or_else(|| {
            vec![Issue::new(
                "invalid",
                "Date has wrong format. Use one of these formats instead: YYYY-MM-DD.",
            )]
        })
    }

    fn spec(&self) -> Spec {
        spec("DateField")
    }
}

/// A decimal with DRF's precision rules, held as its quantized text
/// (`"2.50"`), the way a `NUMERIC` column takes it.
#[derive(Debug, Clone, Copy)]
pub struct DecimalKind {
    max_digits: Option<u32>,
    decimal_places: Option<u32>,
    min_value: Option<i128>,
    max_value: Option<i128>,
}

pub const fn decimal(max_digits: u32, decimal_places: u32) -> Field<DecimalKind, String> {
    Field::required(DecimalKind {
        max_digits: Some(max_digits),
        decimal_places: Some(decimal_places),
        min_value: None,
        max_value: None,
    })
}

impl<T> Field<DecimalKind, T> {
    pub const fn min_value(mut self, min: i128) -> Self {
        self.kind.min_value = Some(min);
        self
    }
    pub const fn max_value(mut self, max: i128) -> Self {
        self.kind.max_value = Some(max);
        self
    }
}

/// `decimal.Decimal(text)` for finite numbers: sign, digits and exponent.
fn decimal_tuple(text: &str) -> Option<(bool, String, i64)> {
    let (negative, rest) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(at) => (&rest[..at], rest[at + 1..].parse::<i64>().ok()?),
        None => (rest, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    if !whole
        .bytes()
        .chain(fraction.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let exponent = exponent - i64::try_from(fraction.len()).ok()?;
    Some((negative, digits.to_owned(), exponent))
}

impl Kind for DecimalKind {
    type Value = String;

    fn parse(&self, value: &Value) -> Result<String, Vec<Issue>> {
        let invalid = || vec![Issue::new("invalid", "A valid number is required.")];
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => python_number(number),
            _ => return Err(invalid()),
        };
        let text = python_strip(&text);
        if text.chars().count() > MAX_STRING_LENGTH {
            return Err(vec![Issue::new(
                "max_string_length",
                "String value too large.",
            )]);
        }
        let (negative, digits, exponent) = decimal_tuple(text).ok_or_else(invalid)?;
        // DRF's validate_precision on the tuple Decimal gives.
        let count = i64::try_from(digits.len()).unwrap_or(i64::MAX);
        let (total, whole, places) = if exponent >= 0 {
            (count + exponent, count + exponent, 0)
        } else if count > -exponent {
            (count, count + exponent, -exponent)
        } else {
            (-exponent, 0, -exponent)
        };
        if let Some(max) = self.max_digits.filter(|m| total > i64::from(*m)) {
            return Err(vec![Issue::new(
                "max_digits",
                format!("Ensure that there are no more than {max} digits in total."),
            )]);
        }
        if let Some(max) = self.decimal_places.filter(|m| places > i64::from(*m)) {
            return Err(vec![Issue::new(
                "max_decimal_places",
                format!("Ensure that there are no more than {max} decimal places."),
            )]);
        }
        if let (Some(md), Some(dp)) = (self.max_digits, self.decimal_places) {
            let max_whole = i64::from(md) - i64::from(dp);
            if whole > max_whole {
                return Err(vec![Issue::new(
                    "max_whole_digits",
                    format!(
                        "Ensure that there are no more than {max_whole} digits before the decimal point."
                    ),
                )]);
            }
        }
        // Quantize to the field's places: the digits only gain zeros here.
        let places_wanted = i64::from(self.decimal_places.unwrap_or(0));
        let shift = usize::try_from(exponent + places_wanted).unwrap_or(0);
        let scaled = format!("{digits}{}", "0".repeat(shift));
        let places_wanted = usize::try_from(places_wanted).unwrap_or(0);
        let padded = format!("{scaled:0>width$}", width = places_wanted + 1);
        let (int_part, frac_part) = padded.split_at(padded.len() - places_wanted);
        let sign = if negative { "-" } else { "" };
        let quantized = if places_wanted == 0 {
            format!("{sign}{int_part}")
        } else {
            format!("{sign}{int_part}.{frac_part}")
        };
        let integer_part: i128 = int_part.parse().unwrap_or(i128::MAX);
        let has_fraction = frac_part.bytes().any(|b| b != b'0');
        let mut issues = Vec::new();
        if let Some(max) = self.max_value {
            let above = if negative {
                false
            } else {
                integer_part > max || (integer_part == max && has_fraction)
            };
            if above {
                issues.push(Issue::new(
                    "max_value",
                    format!("Ensure this value is less than or equal to {max}."),
                ));
            }
        }
        if let Some(min) = self.min_value {
            let signed = if negative {
                -integer_part
            } else {
                integer_part
            };
            let below = signed < min || (negative && signed == min && has_fraction);
            if below {
                issues.push(Issue::new(
                    "min_value",
                    format!("Ensure this value is greater than or equal to {min}."),
                ));
            }
        }
        if issues.is_empty() {
            Ok(quantized)
        } else {
            Err(issues)
        }
    }

    fn spec(&self) -> Spec {
        Spec {
            min_value: self.min_value,
            max_value: self.max_value,
            ..spec("DecimalField")
        }
    }
}

/// A list of one kind of item, as DRF's `ListField(child=...)`: a string or an
/// object is not a list, and each bad item is reported under its index.
#[derive(Debug, Clone, Copy)]
pub struct List<K> {
    child: K,
}

pub const fn list<K: Kind>(child: Field<K, K::Value>) -> Field<List<K>, Vec<K::Value>> {
    Field::required(List { child: child.kind })
}

impl<K: Kind> Kind for List<K> {
    type Value = Vec<K::Value>;

    fn parse(&self, value: &Value) -> Result<Vec<K::Value>, Vec<Issue>> {
        let Value::Array(items) = value else {
            let kind = match value {
                Value::String(_) => "str",
                Value::Object(_) => "dict",
                Value::Bool(_) => "bool",
                Value::Number(n) if n.is_f64() => "float",
                _ => "int",
            };
            return Err(vec![Issue::new(
                "not_a_list",
                format!("Expected a list of items but got type \"{kind}\"."),
            )]);
        };
        let mut parsed = Vec::with_capacity(items.len());
        let mut bad = Map::new();
        for (i, item) in items.iter().enumerate() {
            let result = match item {
                Value::Null => Err(vec![Issue::new("null", "This field may not be null.")]),
                item => self.child.parse(item),
            };
            match result {
                Ok(v) => parsed.push(v),
                Err(issues) => {
                    let messages = issues
                        .into_iter()
                        .map(|i| Value::String(i.message))
                        .collect();
                    bad.insert(i.to_string(), Value::Array(messages));
                }
            }
        }
        if bad.is_empty() {
            return Ok(parsed);
        }
        Err(vec![Issue {
            code: "invalid_item",
            message: "Some items are not valid.".into(),
            detail: Some(Value::Object(bad)),
        }])
    }

    fn spec(&self) -> Spec {
        spec("ListField")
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
    fn blank_text_is_a_value_when_allowed() {
        let notes = || char().max_length(3).allow_blank();
        assert_eq!(parse(notes(), json!("")), Ok(String::new()));
        assert_eq!(parse(notes(), json!("   ")), Ok(String::new()));
        assert_eq!(parse(notes(), json!(" ab ")), Ok("ab".into()));
        assert_eq!(parse(notes(), json!("abcd")), Err(vec!["max_length"]));
        assert!(notes().spec().allow_blank);
    }

    /// Each case is what DRF 3.16's `ChoiceField` answers for the same input.
    #[test]
    fn choice_follows_drf() {
        const STATUSES: &[&str] = &["draft", "in-progress", "1"];
        let status = || choice(STATUSES);
        assert_eq!(parse(status(), json!("draft")), Ok("draft".into()));
        assert_eq!(parse(status(), json!(1)), Ok("1".into()));
        assert_eq!(parse(status(), json!("1")), Ok("1".into()));
        assert_eq!(parse(status(), json!(null)), Err(vec!["null"]));
        let message = |value: Value| {
            let raw = json!({ "f": value });
            let mut issues = Issues::default();
            status().take("f", raw.as_object().unwrap(), &mut issues);
            issues.drf()["f"][0].as_str().unwrap().to_owned()
        };
        for (value, shown) in [
            (json!("Draft"), "Draft"),
            (json!(" draft"), " draft"),
            (json!(""), ""),
            (json!(true), "True"),
            (json!(1.0), "1.0"),
            (json!([1]), "[1]"),
            (json!({"a": 1}), "{'a': 1}"),
        ] {
            assert_eq!(
                message(value),
                format!("\"{shown}\" is not a valid choice.")
            );
        }
        assert_eq!(status().spec().choices, Some(STATUSES));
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

    /// Each expectation is what DRF 3.16 gave for the same value.
    #[test]
    fn uuid_date_decimal_and_list_follow_drf() {
        let one = "00000000-0000-4000-8000-000000000001";
        let msgs = |field: &str, raw: Value| {
            let raw = json!({ field: raw });
            let raw = raw.as_object().unwrap();
            let mut issues = Issues::default();
            match field {
                "u" => uuid()
                    .take("u", raw, &mut issues)
                    .map(|v| json!(v.to_string())),
                "d" => date()
                    .take("d", raw, &mut issues)
                    .map(|v| json!(v.to_string())),
                "dec" => decimal(5, 2)
                    .min_value(0)
                    .take("dec", raw, &mut issues)
                    .map(|v| json!(v)),
                _ => list(uuid())
                    .take("l", raw, &mut issues)
                    .map(|v| json!(v.len())),
            }
            .unwrap_or_else(|| issues.drf()[field].clone())
        };
        let wrong_date =
            json!(["Date has wrong format. Use one of these formats instead: YYYY-MM-DD."]);
        for (input, out) in [
            (json!("nope"), json!(["Must be a valid UUID."])),
            (json!(12), json!("00000000-0000-0000-0000-00000000000c")),
            (json!(format!("{{{one}}}")), json!(one)),
            (json!(format!("urn:uuid:{one}")), json!(one)),
            (json!("00000000000040008000000000000001"), json!(one)),
            (json!("0000-00000000-4000-8000-000000000001"), json!(one)),
            (json!(1.0), json!(["Must be a valid UUID."])),
        ] {
            assert_eq!(msgs("u", input.clone()), out, "uuid {input}");
        }
        for (input, out) in [
            (json!("2026-13-01"), wrong_date.clone()),
            (json!("2026-1-5"), json!("2026-01-05")),
            (json!("20261202"), json!("2026-12-02")),
            (json!("2026-W49-3"), json!("2026-12-02")),
            (json!("2026-12-02T10:00"), wrong_date.clone()),
            (json!(""), wrong_date.clone()),
            (json!(20_261_202), wrong_date.clone()),
        ] {
            assert_eq!(msgs("d", input.clone()), out, "date {input}");
        }
        for (input, out) in [
            (json!("abc"), json!(["A valid number is required."])),
            (
                json!("1234.5"),
                json!(["Ensure that there are no more than 3 digits before the decimal point."]),
            ),
            (
                json!("1.234"),
                json!(["Ensure that there are no more than 2 decimal places."]),
            ),
            (
                json!("12.300"),
                json!(["Ensure that there are no more than 2 decimal places."]),
            ),
            (
                json!(-1),
                json!(["Ensure this value is greater than or equal to 0."]),
            ),
            (json!("1e2"), json!("100.00")),
            (json!(2.5), json!("2.50")),
            (json!(".5"), json!("0.50")),
            (json!("5."), json!("5.00")),
            (json!(" 12.30 "), json!("12.30")),
            (json!("-0"), json!("-0.00")),
            (json!(true), json!(["A valid number is required."])),
            (json!("Infinity"), json!(["A valid number is required."])),
            (json!("NaN"), json!(["A valid number is required."])),
            (
                json!("99999"),
                json!(["Ensure that there are no more than 3 digits before the decimal point."]),
            ),
        ] {
            assert_eq!(msgs("dec", input.clone()), out, "decimal {input}");
        }
        for (input, out) in [
            (
                json!("x"),
                json!(["Expected a list of items but got type \"str\"."]),
            ),
            (
                json!({"a": 1}),
                json!(["Expected a list of items but got type \"dict\"."]),
            ),
            (json!(null), json!(["This field may not be null."])),
            (json!([]), json!(0)),
            (json!([one, 1]), json!(2)),
            (json!([one, "bad"]), json!({"1": ["Must be a valid UUID."]})),
            (
                json!([1, "x", null]),
                json!({"1": ["Must be a valid UUID."], "2": ["This field may not be null."]}),
            ),
        ] {
            assert_eq!(msgs("l", input.clone()), out, "list {input}");
        }
    }

    #[test]
    fn nullable_fields_tell_absent_from_null() {
        let raw = json!({ "a": null, "b": "2026-12-02" });
        let raw = raw.as_object().unwrap();
        let mut issues = Issues::default();
        assert_eq!(
            date().optional_nullable().take("a", raw, &mut issues),
            Some(Some(None))
        );
        assert_eq!(
            date().optional_nullable().take("z", raw, &mut issues),
            Some(None)
        );
        assert_eq!(
            date().optional_nullable().take("b", raw, &mut issues),
            Some(Some(chrono::NaiveDate::from_ymd_opt(2026, 12, 2)))
        );
        assert_eq!(date().nullable().take("a", raw, &mut issues), Some(None));
        assert!(issues.is_empty());
        assert_eq!(date().nullable().take("z", raw, &mut issues), None);
        assert_eq!(issues.drf(), json!({ "z": ["This field is required."] }));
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

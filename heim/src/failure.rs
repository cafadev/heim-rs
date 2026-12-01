//! Declared business failures. Codes are checked when the crate compiles.

/// Codes the runtime owns: no feature may declare them.
pub const RESERVED: [&str; 2] = ["INVALID_INPUT", "PERMISSION_DENIED"];

/// A feature's business failures: usually an enum written with [`failures!`](crate::failures).
pub trait Failure: Copy + Eq + Send + Sync + 'static {
    /// Every failure, in declaration order.
    const ALL: &'static [Self];
    fn code(self) -> &'static str;
    fn message(self) -> &'static str;
}

/// The failure type of a feature that cannot fail for business reasons. It has no values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoFailure {}

impl Failure for NoFailure {
    const ALL: &'static [Self] = &[];
    fn code(self) -> &'static str {
        match self {}
    }
    fn message(self) -> &'static str {
        match self {}
    }
}

/// An uppercase identifier: `[A-Z][A-Z0-9_]*`.
pub const fn valid_code(code: &str) -> bool {
    let bytes = code.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_uppercase() {
        return false;
    }
    let mut i = 1;
    while i < bytes.len() {
        let b = bytes[i];
        if !(b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') {
            return false;
        }
        i += 1;
    }
    true
}

pub(crate) const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Panics (a compile error in const context) on a bad, duplicate or reserved code, or an empty message.
pub const fn check(entries: &[(&str, &str)]) {
    let mut i = 0;
    while i < entries.len() {
        let (code, message) = entries[i];
        assert!(
            valid_code(code),
            "Failure code must be an uppercase identifier."
        );
        assert!(!message.is_empty(), "Failure message must be nonempty.");
        assert!(
            !same(code, RESERVED[0]) && !same(code, RESERVED[1]),
            "Failure code is reserved by the runtime."
        );
        let mut j = i + 1;
        while j < entries.len() {
            assert!(!same(code, entries[j].0), "Duplicate failure code.");
            j += 1;
        }
        i += 1;
    }
}

/// Declares a failure enum. Codes are validated at compile time.
///
/// ```
/// heim::failures! {
///     pub enum TodoFailure {
///         NotFound = ("TODO_NOT_FOUND", "Todo not found."),
///     }
/// }
/// ```
#[macro_export]
macro_rules! failures {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($variant:ident = ($code:literal, $message:literal)),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        $vis enum $name { $($variant),+ }

        const _: () = $crate::failure::check(&[$(($code, $message)),+]);

        impl $crate::Failure for $name {
            const ALL: &'static [Self] = &[$(Self::$variant),+];
            fn code(self) -> &'static str {
                match self { $(Self::$variant => $code),+ }
            }
            fn message(self) -> &'static str {
                match self { $(Self::$variant => $message),+ }
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_uppercase_identifiers() {
        assert!(valid_code("TODO_NOT_FOUND"));
        assert!(valid_code("A1"));
        assert!(!valid_code(""));
        assert!(!valid_code("todo"));
        assert!(!valid_code("1A"));
        assert!(!valid_code("A-B"));
    }

    #[test]
    #[should_panic(expected = "Duplicate failure code.")]
    fn duplicate_codes_are_rejected() {
        check(&[("A", "x"), ("A", "y")]);
    }

    #[test]
    #[should_panic(expected = "reserved")]
    fn runtime_codes_are_reserved() {
        check(&[("INVALID_INPUT", "x")]);
    }

    #[test]
    #[should_panic(expected = "nonempty")]
    fn messages_are_required() {
        check(&[("A", "")]);
    }
}

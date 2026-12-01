//! A feature's contract as JSON-ready data. Inspection text and snapshots both read this, so
//! they cannot contradict each other. Deterministic: no file names, lines or addresses.

use serde_json::{Value, json};

use crate::failure::Failure;
use crate::feature::{Effects, Feature, INVALID_INPUT, PERMISSION_DENIED};
use crate::input::Inputs;

pub const SCHEMA_VERSION: u32 = 1;

pub fn schema<F: Feature>() -> Value {
    let endpoint = F::EXPOSE;
    let inputs: Vec<Value> = F::Inputs::describe()
        .into_iter()
        .map(|(name, spec)| {
            let mut field = json!(spec);
            field["name"] = json!(name);
            field
        })
        .collect();
    let mut failures: Vec<Value> = F::Failure::ALL
        .iter()
        .map(|&failure| {
            let rule = F::RULES.iter().find(|r| r.failure == failure);
            let mut entry = json!({
                "code": failure.code(),
                "message": failure.message(),
                "source": if rule.is_some() { "rule" } else { "execute" },
            });
            if let Some(rule) = rule {
                entry["rule"] = json!(rule.name);
            }
            if let Some(endpoint) = endpoint {
                entry["status"] = json!((endpoint.errors)(failure).status());
            }
            entry
        })
        .collect();
    for ((code, message), status) in [(INVALID_INPUT, 400), (PERMISSION_DENIED, 403)] {
        let mut entry = json!({"code": code, "message": message, "source": "runtime"});
        if endpoint.is_some() {
            entry["status"] = json!(status);
        }
        failures.push(entry);
    }
    json!({
        "schema_version": SCHEMA_VERSION,
        "feature": std::any::type_name::<F>(),
        "endpoint": endpoint.map(|e| json!({"method": e.method.as_str(), "path": e.path, "status": e.status})),
        "inputs": inputs,
        // ponytail: the Output's type name, not its fields; a derive macro could list them.
        "output": std::any::type_name::<F::Output>(),
        "authorization": {"authenticated": true, "permissions": F::PERMISSIONS},
        "rules": F::RULES.iter().map(|r| json!({"name": r.name, "failure": r.failure.code()})).collect::<Vec<_>>(),
        "writes": F::WRITES.iter().map(|w| w.label()).collect::<Vec<_>>(),
        "effects": F::Effects::NAMES,
        "transaction": {"mode": "atomic", "database": "default"},
        "failures": failures,
    })
}

fn list(value: &Value, each: impl Fn(&Value) -> String) -> Vec<String> {
    let items: Vec<String> = value
        .as_array()
        .map(|a| a.iter().map(each).collect())
        .unwrap_or_default();
    if items.is_empty() {
        vec!["none".to_owned()]
    } else {
        items
    }
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// The contract as text for a reviewer, one section per line group, read from [`schema`].
pub fn inspect(schema: &Value) -> String {
    let endpoint = match &schema["endpoint"] {
        Value::Null => "none (Rust only)".to_owned(),
        e => format!(
            "{} {} -> {}",
            text(&e["method"]),
            text(&e["path"]),
            e["status"]
        ),
    };
    let inputs = list(&schema["inputs"], |f| {
        let mut parts = vec![
            text(&f["type"]),
            if f["required"] == true {
                "required"
            } else {
                "optional"
            }
            .to_owned(),
        ];
        for limit in ["min_length", "max_length", "min_value", "max_value"] {
            if !f[limit].is_null() {
                parts.push(format!("{limit}={}", f[limit]));
            }
        }
        format!("{}: {}", text(&f["name"]), parts.join(", "))
    });
    let permissions = list(&schema["authorization"]["permissions"], text).join(", ");
    let rules = list(&schema["rules"], |r| {
        format!("{} -> {}", text(&r["name"]), text(&r["failure"]))
    });
    let failures = list(&schema["failures"], |f| {
        let source = match &f["rule"] {
            Value::Null => text(&f["source"]),
            rule => format!("rule {}", text(rule)),
        };
        let status = if f["status"].is_null() {
            String::new()
        } else {
            format!(" -> {}", f["status"])
        };
        format!(
            "{} \"{}\" from {source}{status}",
            text(&f["code"]),
            text(&f["message"])
        )
    });
    let sections = [
        ("endpoint", vec![endpoint]),
        ("inputs", inputs),
        ("output", vec![text(&schema["output"])]),
        (
            "authorization",
            vec![format!(
                "authenticated and active; permissions: {permissions}"
            )],
        ),
        ("rules", rules),
        ("writes", list(&schema["writes"], text)),
        ("effects", list(&schema["effects"], text)),
        ("transaction", vec!["atomic, default database".to_owned()]),
        ("failures", failures),
    ];
    let mut out = format!("{}\n", text(&schema["feature"]));
    for (title, lines) in sections {
        for (i, line) in lines.iter().enumerate() {
            out += &format!("  {:<14}{line}\n", if i == 0 { title } else { "" });
        }
    }
    out
}

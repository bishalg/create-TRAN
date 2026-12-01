// Verifies: REQ-CON-010
//! A client reads only declared fields (spec 034): every `reads` path of every client manifest in
//! `fixtures/contract/clients/<platform>/` (the client in this tree and each released one) names a
//! field `rust_core::contract::V1` declares for that route and status, with the declared JSON type.
//! The replay (`client_replay_test.rs`) proves today's server sends what a client reads; this proves
//! the declaration promises it, so a field cannot be dropped from the declaration while a kept
//! client still reads it.
//!
//! How a read is matched:
//!
//! - a dotted path through objects and arrays (`user.role`, `components[].name`) is the declared
//!   field there ([`field_at`]);
//! - the JSON type must be the field's (`number` for an integer); a scalar (`bool | number |
//!   string`) takes any of those three; `null` is allowed only for a `nullable` field;
//! - a read into a map (`flags.notify_me`) names a free key: the map field must be declared (it is
//!   then an object) and the type read must be the map's item type. Whether that key is sent is the
//!   replay's business, not the declaration's;
//! - a `2xx` reads the body declared for that status (none for a `204`: nothing may be read), any
//!   other declared status reads the error envelope, and an undeclared status or route is refused.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use rust_core::contract::V1;
use serde::Deserialize;

fn clients_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contract/clients")
}

#[derive(Deserialize)]
struct ClientFile {
    requests: Vec<Request>,
}

#[derive(Deserialize)]
struct Request {
    name: String,
    method: String,
    path: String,
    status: u16,
    reads: BTreeMap<String, String>,
}

/// Every manifest, `<platform>/<file>.json`, sorted.
fn manifests() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(clients_dir())
        .unwrap()
        .map(|platform| platform.unwrap().path())
        .filter(|path| path.is_dir())
        .flat_map(|dir| fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()))
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
}

fn matches_template(template: &str, path: &str) -> bool {
    let t_parts: Vec<&str> = template.split('/').collect();
    let p_parts: Vec<&str> = path.split('/').collect();
    if t_parts.len() != p_parts.len() {
        return false;
    }
    t_parts
        .iter()
        .zip(p_parts.iter())
        .all(|(t, p)| (t.starts_with('{') && t.ends_with('}')) || t == p)
}

/// Why each read of `reads` on `method path` answering `status` is not declared; empty: all are.
fn undeclared_reads(
    method: &str,
    path: &str,
    status: u16,
    reads: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut problems = Vec::new();
    let op = match V1.operations.iter().find(|op| {
        op.method.as_str() == method
            && (op.template() == path || matches_template(&op.template(), path))
    }) {
        Some(op) => op,
        None => return vec![format!("{method} {path} is not declared in V1")],
    };

    let shape = if (200..300).contains(&status) {
        let Some(success) = op.successes.iter().find(|s| s.status == status) else {
            return vec![format!(
                "status {status} is not declared for {method} {path}"
            )];
        };
        match success.body {
            Some(shape) => Some(shape),
            None => {
                if !reads.is_empty() {
                    return vec![format!("{method} {path} {status} has no body")];
                }
                return Vec::new();
            }
        }
    } else {
        let Some(_) = op.failures.iter().find(|f| f.status == status) else {
            return vec![format!(
                "status {status} is not declared for {method} {path}"
            )];
        };
        Some(V1.envelope)
    };

    let Some(shape) = shape else {
        return Vec::new();
    };

    for (field_path, expected_type) in reads {
        if let Some(field) = rust_core::contract::field_at(shape, field_path) {
            if expected_type == "null" {
                if field.presence != rust_core::contract::Presence::Nullable {
                    problems.push(format!("{field_path}: not nullable"));
                }
            } else if field.ty == rust_core::contract::Type::Scalar {
                if !["boolean", "number", "string"].contains(&expected_type.as_str()) {
                    problems.push(format!(
                        "{field_path}: scalar field cannot be {expected_type}"
                    ));
                }
            } else if field.ty.json_type() != expected_type {
                problems.push(format!(
                    "{field_path}: expected {expected_type}, declared {}",
                    field.ty.json_type()
                ));
            }
        } else {
            let mut is_map = false;
            if let Some((root, _)) = field_path.split_once('.') {
                if let Some(field) = shape.field(root) {
                    if let rust_core::contract::Type::Map(val_ty) = field.ty {
                        is_map = true;
                        if val_ty == &rust_core::contract::Type::Scalar {
                            if !["boolean", "number", "string"].contains(&expected_type.as_str()) {
                                problems.push(format!(
                                    "{field_path}: scalar map item cannot be {expected_type}"
                                ));
                            }
                        } else if val_ty.json_type() != expected_type {
                            problems.push(format!(
                                "{field_path}: expected {expected_type}, map has {}",
                                val_ty.json_type()
                            ));
                        }
                    }
                }
            }
            if !is_map {
                problems.push(format!("{field_path} is not declared"));
            }
        }
    }

    problems
}

fn reads(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(path, kind)| (path.to_string(), kind.to_string()))
        .collect()
}

#[test]
fn a_read_the_declaration_backs_is_accepted() {
    for (method, path, status, pairs) in [
        ("GET", "/api/v1/auth/session", 200, vec![("role", "string")]),
        (
            "POST",
            "/api/v1/auth/session",
            201,
            vec![("refresh_token", "string"), ("user.user_id", "string")],
        ),
        (
            "GET",
            "/api/health",
            200,
            vec![("components[].uptime_seconds", "number")],
        ),
        (
            "GET",
            "/api/v1/config",
            200,
            vec![
                ("client.minimum_version", "null"),
                ("client.minimum_version", "string"),
                ("flags", "object"),
                ("flags.notify_me", "boolean"),
            ],
        ),
        (
            "GET",
            "/api/v1/vote/countries/NP",
            404,
            vec![("code", "string")],
        ),
        ("DELETE", "/api/v1/devices/{installation_id}", 204, vec![]),
    ] {
        let found = undeclared_reads(method, path, status, &reads(&pairs));
        assert!(found.is_empty(), "{method} {path} {status}: {found:?}");
    }
}

#[test]
fn a_read_the_declaration_does_not_back_is_refused() {
    for (method, path, status, pairs, expected) in [
        (
            "GET",
            "/api/v1/auth/session",
            200,
            vec![("nickname", "string")],
            "nickname",
        ),
        (
            "GET",
            "/api/v1/auth/session",
            200,
            vec![("role", "number")],
            "role",
        ),
        (
            "GET",
            "/api/v1/auth/session",
            200,
            vec![("role", "null")],
            "role",
        ),
        (
            "GET",
            "/api/v1/config",
            200,
            vec![("flags.notify_me", "object")],
            "flags.notify_me",
        ),
        (
            "GET",
            "/api/v1/config",
            200,
            vec![("client.nope.deeper", "string")],
            "client.nope.deeper",
        ),
        (
            "POST",
            "/api/v1/auth/sign-out",
            204,
            vec![("user_id", "string")],
            "no body",
        ),
        ("GET", "/api/v1/auth/session", 418, vec![], "status 418"),
        ("GET", "/api/v1/nope", 200, vec![], "GET /api/v1/nope"),
    ] {
        let found = undeclared_reads(method, path, status, &reads(&pairs));
        assert!(
            found.len() == 1 && found[0].contains(expected),
            "{method} {path} {status} {pairs:?}: expected one problem naming {expected}, got {found:?}"
        );
    }
}

#[test]
fn every_client_reads_only_declared_fields() {
    let files = manifests();
    assert!(files.len() >= 3, "a manifest per platform at least");
    let mut problems = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path).unwrap();
        let file: ClientFile =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let client = path
            .strip_prefix(clients_dir())
            .unwrap()
            .display()
            .to_string();
        for request in &file.requests {
            for problem in undeclared_reads(
                &request.method,
                &request.path,
                request.status,
                &request.reads,
            ) {
                problems.push(format!("{client} › {}: {problem}", request.name));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "clients read what the declaration does not promise (declare it in \
         crates/rust-core/src/contract/v1, or stop reading it):\n  {}",
        problems.join("\n  ")
    );
}

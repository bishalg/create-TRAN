// Verifies: REQ-VER-002 REQ-API-011 REQ-CON-001 REQ-CON-006 REQ-CON-007 REQ-CON-008
//! The contract of API version 1 (spec 028, spec 034), held against the real router (every
//! middleware, in process):
//!
//! - **Snapshots** (ADR-0030's "the generated files are the snapshots"): every route, its successes
//!   and representative errors, normalised and written to `fixtures/contract/v1/`, with the route
//!   list and the request fields rendered from the declaration (`rust_core::contract::V1`). The
//!   test fails when regenerating would change a file; `pnpm contract:snapshots` rewrites them
//!   after an additive change. `pnpm contract:check` compares them with the last release.
//! - **The declaration** (ADR-0053): every served route is declared once, every live answer
//!   matches its declared shape, every declared success is exercised, and every request shape is
//!   probed for what the server accepts and refuses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod support;

use std::fs;
use std::path::PathBuf;

use api::config::AppConfig;
use api::routes::table::{find, ROUTES};
use api::state::AppState;
use axum::http::{Method, StatusCode};
use rust_core::compat::HEALTH_PATH;
use rust_core::contract::{
    self as declared, request_fields, validate, validate_answer, validate_failure, Operation,
    Presence, Type, V1,
};
use serde_json::{json, Value};
use support::contract::{normalise, normalise_cookie, run, Answer, Auth, Call};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/contract/v1")
}

/// The route `call` reaches, as its template (`GET /api/v1/vote/countries/{code}`); a path no
/// route fits is named as it is.
fn route_of(call: &Call) -> String {
    let method = Method::from_bytes(call.method.as_bytes()).unwrap();
    match find(&ROUTES, &method, &call.path) {
        Some(route) => format!("{} {}", call.method, route.template()),
        None => format!("{} {}", call.method, call.path),
    }
}

/// Set to `write` by `pnpm contract:snapshots`.
fn writing() -> bool {
    std::env::var("TRAN_CONTRACT_SNAPSHOTS").as_deref() == Ok("write")
}

/// Compares `value` with the committed file, or writes it.
fn snapshot(name: &str, value: &Value) -> Option<String> {
    let path = root().join(name);
    let rendered = format!("{}\n", serde_json::to_string_pretty(value).unwrap());
    if writing() {
        fs::create_dir_all(root()).unwrap();
        fs::write(&path, rendered).unwrap();
        return None;
    }
    let committed = fs::read_to_string(&path).unwrap_or_default();
    (committed != rendered).then(|| name.to_string())
}

const DEVICE: &str = r#"{"platform": "ios", "push_token": "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90", "environment": "sandbox", "locale": "ne-NP", "app_version": "1.4.0"}"#;

/// `(case, request)`: every route's success, then representative errors.
fn cases() -> Vec<(&'static str, Value)> {
    let device: Value = serde_json::from_str(DEVICE).unwrap();
    vec![
        ("health", json!({ "method": "GET", "path": HEALTH_PATH })),
        (
            "stack info",
            json!({ "method": "GET", "path": "/api/v1/tran/info" }),
        ),
        (
            "config",
            json!({ "method": "GET", "path": "/api/v1/config" }),
        ),
        (
            "countries",
            json!({ "method": "GET", "path": "/api/v1/vote/countries" }),
        ),
        (
            "one country",
            json!({ "method": "GET", "path": "/api/v1/vote/countries/BR" }),
        ),
        (
            "an unsupported country",
            json!({ "method": "GET", "path": "/api/v1/vote/countries/XX" }),
        ),
        (
            "a malformed country",
            json!({ "method": "GET", "path": "/api/v1/vote/countries/USA" }),
        ),
        (
            "eligible",
            json!({ "method": "POST", "path": "/api/v1/vote/eligibility", "headers": { "x-debug-country": "NP" }, "body": { "age": 20 } }),
        ),
        (
            "eligible by birthdate",
            json!({ "method": "POST", "path": "/api/v1/vote/eligibility", "body": { "age": 0, "birthdate": "2000-01-01" } }),
        ),
        (
            "an age out of range",
            json!({ "method": "POST", "path": "/api/v1/vote/eligibility", "body": { "age": 151 } }),
        ),
        (
            "an unreadable body",
            json!({ "method": "POST", "path": "/api/v1/vote/eligibility", "raw_body": "{\"age\": " }),
        ),
        (
            "sign in, body transport",
            json!({ "method": "POST", "path": "/api/v1/auth/session", "body": { "role": "citizen_voter", "transport": "body" } }),
        ),
        (
            "sign in, cookie transport",
            json!({ "method": "POST", "path": "/api/v1/auth/session", "body": { "role": "election_auditor", "transport": "cookie" } }),
        ),
        (
            "sign in as an unknown role",
            json!({ "method": "POST", "path": "/api/v1/auth/session", "body": { "role": "root", "transport": "body" } }),
        ),
        (
            "who am I",
            json!({ "method": "GET", "path": "/api/v1/auth/session", "auth": "bearer" }),
        ),
        (
            "who am I without a session",
            json!({ "method": "GET", "path": "/api/v1/auth/session" }),
        ),
        (
            "refresh, cookie transport",
            json!({ "method": "POST", "path": "/api/v1/auth/refresh", "auth": "cookie" }),
        ),
        (
            "refresh without a token",
            json!({ "method": "POST", "path": "/api/v1/auth/refresh" }),
        ),
        (
            "sign out",
            json!({ "method": "POST", "path": "/api/v1/auth/sign-out", "auth": "cookie" }),
        ),
        (
            "delete the account",
            json!({ "method": "DELETE", "path": "/api/v1/account", "auth": "bearer" }),
        ),
        (
            "delete the account without a session",
            json!({ "method": "DELETE", "path": "/api/v1/account" }),
        ),
        (
            "register a device",
            json!({ "method": "PUT", "path": "/api/v1/devices/{installation_id}", "auth": "bearer", "body": device }),
        ),
        (
            "register a device with a bad id",
            json!({ "method": "PUT", "path": "/api/v1/devices/not-a-uuid", "auth": "bearer", "body": device }),
        ),
        (
            "unregister a device",
            json!({ "method": "DELETE", "path": "/api/v1/devices/{installation_id}", "auth": "bearer" }),
        ),
        (
            "an unknown route",
            json!({ "method": "GET", "path": "/api/v1/nope" }),
        ),
        (
            "an unknown version",
            json!({ "method": "GET", "path": "/api/v2/tran/info" }),
        ),
        (
            "a method the route does not take",
            json!({ "method": "PATCH", "path": "/api/v1/vote/eligibility" }),
        ),
        (
            "a client below the minimum",
            json!({ "method": "GET", "path": "/api/v1/tran/info", "headers": { "x-tran-client": "web/0.0.1" } }),
        ),
        (
            "a client below the recommended version",
            json!({ "method": "GET", "path": "/api/v1/vote/countries/NP", "headers": { "x-tran-client": "ios/1.0.0" } }),
        ),
    ]
}

/// The thresholds the last two cases meet.
fn state() -> AppState {
    AppState::from_config(&AppConfig::from_lookup(|key| match key {
        "CLIENT_MIN_VERSION_WEB" => Some("0.1.0".into()),
        "CLIENT_RECOMMENDED_VERSION_IOS" => Some("1.1.0".into()),
        _ => None,
    }))
}

/// Every route the router serves, as `GET /api/v1/vote/countries/{code}`: `GET /api/health`,
/// then the route table in order.
fn served_routes() -> Vec<String> {
    std::iter::once(format!("GET {HEALTH_PATH}"))
        .chain(
            ROUTES
                .iter()
                .map(|r| format!("{} {}", r.verb.as_str(), r.template())),
        )
        .collect()
}

/// Every case of [`cases`], run against the router: `(case, request, answer)`.
async fn answered() -> Vec<(&'static str, Call, Answer)> {
    let mut out = Vec::new();
    for (name, request) in cases() {
        let call: Call = serde_json::from_value(request).unwrap();
        let answer = run(&state(), &call).await;
        out.push((name, call, answer));
    }
    out
}

#[tokio::test]
async fn the_v1_snapshots_match_the_router() {
    let mut answers = Vec::new();
    for (name, call, answer) in answered().await {
        let mut entry = json!({
            "case": name,
            "route": route_of(&call),
            "status": answer.status.as_u16(),
            "body": normalise(&answer.json),
        });
        if let Some(cookie) = &answer.set_cookie {
            entry["set_cookie"] = json!(normalise_cookie(cookie));
        }
        if !answer.headers.is_empty() {
            entry["headers"] = json!(answer.headers);
        }
        answers.push(entry);
    }

    let stale: Vec<String> = [
        snapshot("routes.json", &json!(served_routes())),
        snapshot("requests.json", &request_fields(&V1)),
        snapshot("responses.json", &Value::Array(answers)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if writing() {
        eprintln!("contract: wrote fixtures/contract/v1");
    }
    assert!(
        stale.is_empty(),
        "fixtures/contract/v1 is stale ({}): run `pnpm contract:snapshots`, read the diff, and keep it \
         additive (a break needs /api/v2, docs/API_VERSIONING.md)",
        stale.join(", ")
    );
}

// Verifies: REQ-CON-001
#[test]
fn every_route_is_declared_once() {
    let served = served_routes();
    let declared: Vec<String> = V1.operations.iter().map(Operation::key).collect();
    let mut problems = Vec::new();
    for route in &served {
        let times = declared.iter().filter(|key| *key == route).count();
        if times != 1 {
            problems.push(format!("{route} is served and declared {times} times"));
        }
    }
    for key in declared.iter().filter(|key| !served.contains(key)) {
        problems.push(format!(
            "{key} is declared but the router does not serve it"
        ));
    }
    assert!(
        problems.is_empty(),
        "the declaration (rust_core::contract::V1) and the router disagree:\n  {}",
        problems.join("\n  ")
    );
}

// Verifies: REQ-CON-006
#[tokio::test]
async fn every_answer_matches_its_declared_shape() {
    let mut problems = Vec::new();
    for (name, call, answer) in answered().await {
        let route = route_of(&call);
        let status = answer.status.as_u16();
        let (method, template) = route.split_once(' ').unwrap();
        let violations = match declared::operation(&V1, method, template) {
            Some(op) => validate_answer(&V1, op, status, &answer.json),
            None if status >= 400 => validate_failure(&V1, &answer.json),
            None => vec![format!("status {status} on a route no operation declares")],
        };
        problems.extend(
            violations
                .into_iter()
                .map(|violation| format!("{name} ({route}, {status}): {violation}")),
        );
    }
    assert!(
        problems.is_empty(),
        "live answers depart from the declaration:\n  {}",
        problems.join("\n  ")
    );
}

// Verifies: REQ-CON-007
#[tokio::test]
async fn every_declared_success_is_exercised() {
    let answered: Vec<(String, u16)> = answered()
        .await
        .into_iter()
        .map(|(_, call, answer)| (route_of(&call), answer.status.as_u16()))
        .collect();
    let mut missing = Vec::new();
    for op in V1.operations {
        for success in op
            .successes
            .iter()
            .filter(|s| (200..300).contains(&s.status))
        {
            if !answered.contains(&(op.key(), success.status)) {
                missing.push(format!("{} {}", op.key(), success.status));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "no case answers these declared successes; add one to `cases()`:\n  {}",
        missing.join("\n  ")
    );
}

#[tokio::test]
async fn every_route_has_a_successful_snapshot() {
    let answered = answered().await;
    for route in served_routes() {
        let found = answered
            .iter()
            .any(|(_, call, answer)| route_of(call) == route && answer.status.is_success());
        assert!(found, "{route} has no successful case");
    }
}

// ---------------------------------------------------------------------------------------------
// What the server accepts (REQ-CON-008)
// ---------------------------------------------------------------------------------------------

/// A body `op` accepts, with every field its shape declares (optional ones too, so leaving each
/// out is a probe of its own). The one hand-written part of the probes: a valid push token or role
/// cannot be derived from a type; [`the_declared_requests_match_what_the_server_accepts`] checks it
/// against the declaration first.
fn valid_body(op: &Operation) -> Value {
    match op.id {
        "checkVoteEligibility" => json!({ "age": 20, "birthdate": "2000-01-01" }),
        "signIn" => json!({ "role": "citizen_voter", "transport": "body" }),
        "refresh" | "signOut" => json!({ "refresh_token": "never-issued" }),
        "registerDevice" => {
            let mut body: Value = serde_json::from_str(DEVICE).unwrap();
            body["marketing"] = json!(false);
            body
        }
        other => panic!("{other} reads a body: add a valid one to `valid_body`"),
    }
}

/// A value whose JSON type is not `ty`'s.
fn wrong_type(ty: &Type) -> Value {
    match ty.json_type() {
        "string" => json!(7),
        "scalar" => json!([]),
        _ => json!("seven"),
    }
}

/// One request a probe sends, and whether the declaration says the server refuses it with `400`.
struct Probe {
    what: String,
    body: Value,
    refused: bool,
}

/// Every probe of the spec's table for `op`'s request shape, derived from the declaration.
fn probes(op: &Operation) -> Vec<Probe> {
    let request = op.request.unwrap();
    let valid = valid_body(op);
    let mut out = vec![Probe {
        what: "the valid body".into(),
        body: valid.clone(),
        refused: false,
    }];
    let mut push = |what: String, body: Value, refused: bool| {
        out.push(Probe {
            what,
            body,
            refused,
        })
    };
    for field in request.shape.fields {
        let name = field.name;
        let with = |value: Value| {
            let mut body = valid.clone();
            body[name] = value;
            body
        };
        let mut without = valid.clone();
        without.as_object_mut().unwrap().remove(name);
        let required = field.presence != Presence::Optional;
        push(format!("without {name}"), without, required);
        push(
            format!("{name} of the wrong type"),
            with(wrong_type(&field.ty)),
            true,
        );
        match field.ty {
            Type::Closed(_) => push(
                format!("{name} outside its closed list"),
                with(json!("not-one-of-them")),
                true,
            ),
            Type::Integer { min, max } => {
                if let Some(min) = min {
                    push(format!("{name} = {}", min - 1), with(json!(min - 1)), true);
                }
                if let Some(max) = max {
                    push(format!("{name} = {}", max + 1), with(json!(max + 1)), true);
                }
            }
            Type::String {
                format: Some(format),
                ..
            } => {
                let text = format!("not a {}", format.as_str());
                assert!(!format.matches(&text), "{text} must not be a {format:?}");
                push(
                    format!("{name} not a {}", format.as_str()),
                    with(json!(text)),
                    true,
                );
            }
            _ => {}
        }
    }
    if request.shape.closed {
        let mut body = valid.clone();
        body["undeclared"] = json!(true);
        push("an undeclared field on a closed shape".into(), body, true);
    }
    // A body that may be left out is read leniently: one the server cannot read is ignored, so no
    // probe is refused, and sending none at all is a probe too.
    if !request.required {
        push("no body".into(), Value::Null, false);
        for probe in &mut out {
            probe.refused = false;
        }
    }
    out
}

/// Sends `body` (`null`: none) to `op`, signed in when `bearer`.
async fn send(op: &Operation, body: Value, bearer: bool) -> StatusCode {
    let call = Call {
        method: op.method.as_str().into(),
        path: op.template(),
        auth: bearer.then_some(Auth::Bearer),
        headers: Default::default(),
        body,
        raw_body: None,
    };
    run(&state(), &call).await.status
}

/// The declaration says what the server does: each probe of the spec's table is answered `400`
/// exactly when the declaration refuses it (never, for a body that may be left out), and a bearer
/// operation is `401` without a token.
// Verifies: REQ-CON-008
#[tokio::test]
async fn the_declared_requests_match_what_the_server_accepts() {
    let mut problems = Vec::new();
    for op in V1.operations {
        let bearer = op.auth == declared::Auth::Bearer;
        if let Some(request) = op.request {
            let valid = validate(request.shape, &valid_body(op));
            assert!(
                valid.is_empty(),
                "{}: the valid body is not: {valid:?}",
                op.key()
            );
            for probe in probes(op) {
                let status = send(op, probe.body, bearer).await;
                if (status == StatusCode::BAD_REQUEST) != probe.refused {
                    let expected = if probe.refused { "400" } else { "not 400" };
                    problems.push(format!(
                        "{}: {} answered {status}, expected {expected}",
                        op.key(),
                        probe.what
                    ));
                }
            }
        }
        if bearer {
            let body = op.request.map(|_| valid_body(op)).unwrap_or(Value::Null);
            let status = send(op, body, false).await;
            if status != StatusCode::UNAUTHORIZED {
                problems.push(format!(
                    "{}: without Authorization answered {status}, expected 401",
                    op.key()
                ));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "the server and the declared requests disagree:\n  {}",
        problems.join("\n  ")
    );
}

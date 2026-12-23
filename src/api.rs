//! HTTP on the loopback interface: the UI, its API and live feed, and MCP.
use crate::{
    context,
    engine::{Engine, Scope},
    mcp,
    model::*,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, Request, State, WebSocketUpgrade, ws},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(RustEmbed)]
#[folder = "ui/dist"]
#[allow_missing = true]
struct Ui;

type S = State<Arc<Engine>>;

/// Own host name, so that the login cookie is never sent to other local servers.
pub const HOST: &str = "rolica.localhost";
const COOKIE: &str = "rolica";

struct Fail(StatusCode, String);
impl<E: Into<anyhow::Error>> From<E> for Fail {
    fn from(e: E) -> Self {
        Fail(StatusCode::BAD_REQUEST, format!("{:#}", e.into()))
    }
}
impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
type R = Result<Json<Value>, Fail>;
fn done() -> R {
    Ok(Json(json!({"ok":true})))
}

pub fn router(e: Arc<Engine>) -> Router {
    let api = Router::new()
        .route("/api/state", get(state))
        .route("/api/ticket", post(ticket))
        .route("/api/shutdown", post(shutdown))
        .route("/api/chat", post(chat))
        .route("/api/projects", post(add_project))
        .route("/api/projects/{id}", post(edit_project))
        .route("/api/projects/{id}/missions", get(older_missions))
        .route("/api/projects/{id}/context", get(project_context))
        .route("/api/projects/{id}/leader/stop", post(stop_leader))
        .route("/api/projects/{id}/leader/release", post(release_leader))
        .route("/api/missions/{id}/{action}", post(mission_action))
        .route("/api/missions/{id}/diff", get(mission_diff))
        .route("/api/tasks/{id}/diff", get(task_diff))
        .route("/api/runs/{id}/log", get(run_log))
        .route("/api/questions/{id}", post(answer))
        .route("/api/proposals/{id}", post(proposal))
        .route("/api/harness/{name}/retry", post(retry_harness))
        .route("/api/app-context", post(set_app_context))
        .route("/ws", get(feed))
        .route_layer(middleware::from_fn_with_state(e.clone(), user_only));
    Router::new()
        .merge(api)
        .route("/mcp", post(mcp_post).fallback(|| async { StatusCode::METHOD_NOT_ALLOWED }))
        .route("/login", get(login))
        .route("/api/health", get(|| async { Json(json!({"app":"rolica","version":env!("CARGO_PKG_VERSION")})) }))
        .fallback(ui)
        .layer(middleware::from_fn_with_state(e.clone(), local_only))
        .layer(axum::extract::DefaultBodyLimit::max(4 << 20))
        .with_state(e)
}

fn port(e: &Engine) -> &str {
    e.base_url.rsplit(':').next().unwrap_or("")
}

/// Refuse other sites that point a browser at this port (DNS rebinding, cross-site requests).
async fn local_only(State(e): State<Arc<Engine>>, req: Request, next: Next) -> Response {
    if !from_here(port(&e), req.headers()) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    let mut r = next.run(req).await;
    let hd = r.headers_mut();
    for (k, v) in [
        (
            "content-security-policy",
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
    ] {
        hd.insert(k, v.parse().expect("static header"));
    }
    r
}

fn from_here(port: &str, headers: &HeaderMap) -> bool {
    let h = |n: header::HeaderName| headers.get(n).and_then(|v| v.to_str().ok()).unwrap_or("");
    let (host, origin) = (h(header::HOST), h(header::ORIGIN));
    [HOST, "127.0.0.1", "localhost"].iter().any(|n| host == format!("{n}:{port}")) && (origin.is_empty() || origin == format!("http://{HOST}:{port}"))
}

fn session_value(e: &Engine) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(format!("ui-session:{}", e.user_token)))
}

fn bearer(h: &HeaderMap) -> &str {
    h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("")
}

fn has_session(e: &Engine, h: &HeaderMap) -> bool {
    let want = session_value(e);
    h.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).any(|c| {
        use sha2::{Digest, Sha256};
        c.trim().strip_prefix(&format!("{COOKIE}=")).is_some_and(|v| Sha256::digest(v) == Sha256::digest(&want))
    })
}

async fn user_only(State(e): State<Arc<Engine>>, req: Request, next: Next) -> Response {
    let ok = has_session(&e, req.headers()) || e.scope(bearer(req.headers())) == Some(Scope::User);
    if !ok {
        return Fail(StatusCode::UNAUTHORIZED, "Mở Rolica bằng lệnh `rolica` để đăng nhập vào cửa sổ này.".into()).into_response();
    }
    next.run(req).await
}

/// One-time link, so that the long-lived token never shows up in a URL or history.
async fn ticket(State(e): S) -> R {
    let t = crate::engine::random_token();
    let mut g = e.tickets.lock().unwrap();
    g.retain(|_, at| at.elapsed() < Duration::from_secs(120));
    g.insert(t.clone(), Instant::now());
    Ok(Json(json!({"url":format!("http://{HOST}:{}/login?ticket={t}", port(&e))})))
}

async fn login(State(e): S, Query(q): Query<HashMap<String, String>>) -> Response {
    let ok = q.get("ticket").and_then(|t| e.tickets.lock().unwrap().remove(t)).is_some_and(|at| at.elapsed() < Duration::from_secs(120));
    if !ok {
        return (StatusCode::UNAUTHORIZED, "Liên kết đã hết hạn. Chạy lại lệnh `rolica`.").into_response();
    }
    let cookie = format!("{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000", session_value(&e));
    ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
}

async fn ui(req: Request) -> Response {
    if req.method() != Method::GET {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if path == "index.html" && Ui::get(path).is_none() {
        return (StatusCode::NOT_FOUND, "This build has no UI. Run `npm ci && npm run build` in ui/, then build Rolica again.").into_response();
    }
    let Some(f) = Ui::get(path) else { return (StatusCode::NOT_FOUND, "not found").into_response() };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    ([(header::CONTENT_TYPE, mime.as_ref()), (header::CACHE_CONTROL, cache)], Body::from(f.data)).into_response()
}

/// How many missions the page gets at a time, besides the open ones.
const PAGE: usize = 30;

/// Split off the newest missions before the one called `before`. The second value is where the next page starts.
fn page_of(mut all: Vec<Mission>, before: Option<&str>) -> (Vec<Mission>, Option<String>) {
    let end = before.and_then(|b| all.iter().position(|m| m.id == b)).unwrap_or(all.len());
    let start = end.saturating_sub(PAGE);
    let next = (start > 0).then(|| all[start].id.clone());
    let mut n = 0;
    all.retain(|m| {
        n += 1;
        (start < n && n <= end) || (before.is_none() && m.status.is_open())
    });
    (all, next)
}

fn work_of(e: &Engine, missions: &[Mission]) -> anyhow::Result<(Vec<Task>, Vec<Run>)> {
    let (mut tasks, mut runs) = (vec![], vec![]);
    for m in missions {
        tasks.extend(e.db.list::<Task>(&m.project, &m.id)?);
        runs.extend(e.db.list::<Run>(&m.project, &m.id)?);
    }
    Ok((tasks, runs))
}

async fn state(State(e): S) -> R {
    let (roles, role_errors) = e.roles.all();
    let projects = e.db.list::<Project>("", "")?;
    // Work of the leader belongs to no mission; the page only needs what it does now.
    let mut runs: Vec<Run> = vec![];
    let (mut missions, mut messages, mut older) = (vec![], vec![], HashMap::new());
    for p in &projects {
        let (page, next) = page_of(e.db.list::<Mission>(&p.id, "")?, None);
        missions.extend(page);
        messages.extend(e.db.newest::<Message>(&p.id, 500)?);
        runs.extend(e.db.newest::<Run>(&p.id, 200)?.into_iter().filter(|r| r.mission.is_empty()));
        older.insert(p.id.clone(), next);
    }
    let (tasks, work) = work_of(&e, &missions)?;
    runs.extend(work);
    Ok(Json(json!({
        "version":env!("CARGO_PKG_VERSION"),"sandboxed":e.sandboxed,"max_agents":e.cfg.max_agents,"now":now(),
        "project":projects,"mission":missions,"older":older,"task":tasks,
        "run":runs,"message":messages,"question":e.db.list::<Question>("", "")?,"proposal":e.db.list::<Proposal>("", "")?,
        "harness":e.db.list::<HarnessState>("", "")?,"roles":roles,"role_errors":role_errors,
        "app_context":e.app_context(),"config_dir":e.paths.config,
    })))
}

async fn older_missions(State(e): S, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> R {
    let (missions, next) = page_of(e.db.list::<Mission>(&id, "")?, Some(q.get("before").map_or("", String::as_str)));
    let (tasks, runs) = work_of(&e, &missions)?;
    Ok(Json(json!({"mission":missions,"task":tasks,"run":runs,"older":next})))
}

async fn shutdown(State(e): S) -> R {
    tokio::spawn(async move {
        e.shutdown().await;
        std::process::exit(0);
    });
    done()
}

#[derive(Deserialize)]
struct Chat {
    project: String,
    text: String,
}
async fn chat(State(e): S, Json(b): Json<Chat>) -> R {
    e.user_says(&b.project, &b.text)?;
    done()
}

async fn add_project(State(e): S, Json(b): Json<Value>) -> R {
    let path = b["path"].as_str().unwrap_or("").trim();
    let path = match path.strip_prefix("~/") {
        Some(p) => e.paths.home.join(p),
        None => path.into(),
    };
    Ok(Json(json!(e.add_project(&path).await?)))
}

async fn edit_project(State(e): S, Path(id): Path<String>, Json(b): Json<Value>) -> R {
    let list = |k: &str| {
        b[k].as_array().map(|a| a.iter().filter_map(|s| s.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>())
    };
    let p = e.db.update::<Project>(&id, |p| {
        if let Some(n) = b["name"].as_str().map(str::trim).filter(|n| !n.is_empty()) {
            p.name = n.into();
        }
        if let Some(v) = list("checks") {
            p.checks = v;
        }
        if let Some(v) = list("setup") {
            p.setup = v;
        }
        if let Some(v) = list("links") {
            p.links = v.into_iter().filter(|l| !l.starts_with('/') && !l.split('/').any(|c| c == "..")).collect();
        }
        if let Some(v) = b["archived"].as_bool() {
            p.archived = v;
        }
    })?;
    Ok(Json(json!(p)))
}

async fn project_context(State(e): S, Path(id): Path<String>) -> R {
    let p = e.project(&id)?;
    let notes = context::load(&e.mission_repo(&p), &format!("refs/heads/{}", p.base_branch)).await?;
    Ok(Json(json!({"notes":notes})))
}

async fn stop_leader(State(e): S, Path(id): Path<String>) -> R {
    e.stop_runs(|l| l.project == id && l.task.is_empty());
    done()
}
async fn release_leader(State(e): S, Path(id): Path<String>) -> R {
    e.release_lead(&id, "Bạn đã giao lại dự án cho leader tích hợp.")?;
    done()
}

async fn mission_action(State(e): S, Path((id, action)): Path<(String, String)>, Json(b): Json<Value>) -> R {
    let text = b["text"].as_str().unwrap_or("");
    match action.as_str() {
        "approve" => e.approve_plan(&id, b["version"].as_u64().unwrap_or(0) as u32).await?,
        "reject" => e.reject_plan(&id, b["version"].as_u64(), text)?,
        "pause" => e.pause(&id, true)?,
        "resume" => e.pause(&id, false)?,
        "cancel" => e.cancel_mission(&id).await?,
        "changes" => e.request_changes(&id, text, b["comments"].as_array().map(Vec::as_slice).unwrap_or(&[]))?,
        "merge" => return Ok(Json(json!({"result":e.merge(&id, b["commit"].as_str().unwrap_or("")).await?}))),
        _ => return Err(Fail(StatusCode::NOT_FOUND, "unknown action".into())),
    }
    done()
}

async fn mission_diff(State(e): S, Path(id): Path<String>) -> R {
    let m = e.db.get::<Mission>(&id)?;
    let p = e.project(&m.project)?;
    let d = e.mission_diff(&p, &m).await?;
    Ok(Json(json!({"commit":m.review_commit,"diff":crate::harness::clip(&d, 3_000_000),"cut":d.len() > 3_000_000})))
}
async fn task_diff(State(e): S, Path(id): Path<String>) -> R {
    let t = e.db.get::<Task>(&id)?;
    let p = e.project(&t.project)?;
    Ok(Json(json!({"diff":crate::harness::clip(&e.task_diff(&p, &t).await?, 1_000_000)})))
}

async fn run_log(State(e): S, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> R {
    let before = q.get("before").and_then(|b| b.parse().ok()).unwrap_or(i64::MAX);
    Ok(Json(json!({"entries":e.db.logs(&id, before, 300)?})))
}

async fn answer(State(e): S, Path(id): Path<String>, Json(b): Json<Value>) -> R {
    e.answer(&id, b["text"].as_str().unwrap_or(""))?;
    done()
}
async fn proposal(State(e): S, Path(id): Path<String>, Json(b): Json<Value>) -> R {
    e.decide_proposal(&id, b["accept"].as_bool().unwrap_or(false))?;
    done()
}
async fn retry_harness(State(e): S, Path(name): Path<String>) -> R {
    e.probe_all().await;
    e.retry_harness(&name)?;
    done()
}
async fn set_app_context(State(e): S, Json(b): Json<Value>) -> R {
    crate::config::write_private(&e.paths.app_context(), b["text"].as_str().unwrap_or("").as_bytes())?;
    e.db.publish(json!({"type":"roles"}));
    done()
}

async fn feed(State(e): S, up: WebSocketUpgrade) -> Response {
    let rx = e.db.feed.subscribe();
    up.on_upgrade(move |s| pump(s, rx))
}

async fn pump(mut s: ws::WebSocket, mut rx: tokio::sync::broadcast::Receiver<String>) {
    use tokio::sync::broadcast::error::RecvError;
    let mut beat = tokio::time::interval(Duration::from_secs(20));
    loop {
        tokio::select! {
            m = rx.recv() => {
                let text = match m {
                    Ok(t) => t,
                    // A slow window missed something; it reloads the full state.
                    Err(RecvError::Lagged(_)) => json!({"type":"resync"}).to_string(),
                    Err(RecvError::Closed) => return,
                };
                if s.send(ws::Message::Text(text.into())).await.is_err() { return; }
            }
            _ = beat.tick() => if s.send(ws::Message::Ping(Default::default())).await.is_err() { return; },
            m = s.recv() => if !matches!(m, Some(Ok(_))) { return; },
        }
    }
}

async fn mcp_post(State(e): S, h: HeaderMap, Json(b): Json<Value>) -> Response {
    let scope = match e.scope(bearer(&h)) {
        Some(s) if s != Scope::User => s,
        _ => return StatusCode::UNAUTHORIZED.into_response(),
    };
    let cwd = h.get("x-rolica-cwd").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    match mcp::handle(&e, &scope, &cwd, b).await {
        Some(v) => Json(v).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_missions_come_in_pages_and_open_ones_always() {
        let all: Vec<Mission> = (0..PAGE * 2 + 5)
            .map(|i| {
                serde_json::from_value(json!({
                    "id":format!("m{i}"),"project":"p","title":"","goal":"","branch":"","base_commit":"","worktree":"",
                    "status":if i == 2 { "running" } else { "merged" },"created":now(),"updated":now(),
                }))
                .unwrap()
            })
            .collect();
        let ids = |m: &[Mission]| m.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        let (first, next) = page_of(all.clone(), None);
        assert_eq!((first.len(), first[0].id.as_str(), next.as_deref()), (PAGE + 1, "m2", Some("m35")));
        let (second, next) = page_of(all.clone(), next.as_deref());
        assert_eq!((ids(&second)[0].as_str(), ids(&second)[PAGE - 1].as_str(), next.as_deref()), ("m5", "m34", Some("m5")));
        let (last, next) = page_of(all, next.as_deref());
        assert_eq!((ids(&last), next), (vec!["m0".into(), "m1".into(), "m2".into(), "m3".into(), "m4".into()], None));
    }
}

//! HTTP on the loopback interface: the UI, its API and live feed, and MCP.
use crate::{
    actions::{self, recent, work_of},
    engine::{Engine, Scope},
    hooks::Use,
    lang, mcp,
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
pub const NAME: &str = "rolica.localhost";
/// The same where the system does not know such names. Chrome and Firefox do not ask it, but Safari does.
pub const NUMBER: &str = "[::1]";
const COOKIE: &str = "rolica";

struct Fail(StatusCode, String);
impl<E: Into<anyhow::Error>> From<E> for Fail {
    fn from(e: E) -> Self {
        Fail(StatusCode::BAD_REQUEST, crate::plain::error(&e.into()))
    }
}
impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":lang::local(&self.1)}))).into_response()
    }
}
type R = Result<Json<Value>, Fail>;
fn done() -> R {
    Ok(Json(json!({"ok":true})))
}
/// An answer for the page or the terminal, with its texts in the user's language.
fn shown(mut v: Value) -> R {
    lang::show_all(&mut v, &lang::current());
    Ok(Json(v))
}

pub fn router(e: Arc<Engine>) -> Router {
    let api = Router::new()
        .route("/api/state", get(state))
        .route("/api/ticket", post(ticket))
        .route("/api/shutdown", post(shutdown))
        .route("/api/do/{action}", post(act))
        .route("/api/attach", post(attach).layer(axum::extract::DefaultBodyLimit::disable()))
        .route("/ws", get(feed))
        .route_layer(middleware::from_fn_with_state(e.clone(), user_only));
    Router::new()
        .merge(api)
        .route("/mcp", post(mcp_post).fallback(|| async { StatusCode::METHOD_NOT_ALLOWED }))
        .route("/gate/{name}", post(gate).delete(|| async { StatusCode::OK }).fallback(|| async { StatusCode::METHOD_NOT_ALLOWED }))
        .route("/hook/claude/{event}", post(claude_hook))
        .route("/oauth/callback", get(signed_in))
        .route("/view/{token}/{*path}", get(view))
        .route("/login", get(login))
        .route("/words", get(words))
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
    let mut heads = req.headers().clone();
    if req.uri().path().starts_with("/view/") {
        heads.remove(header::ORIGIN); // its address is the secret
    }
    if !from_here(&e.host, port(&e), &heads) {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    }
    let mut r = next.run(req).await;
    let hd = r.headers_mut();
    for (k, v) in [
        (
            "content-security-policy",
            "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; frame-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
    ] {
        if !hd.contains_key(k) {
            hd.insert(k, v.parse().expect("static header"));
        }
    }
    r
}

fn from_here(name: &str, port: &str, headers: &HeaderMap) -> bool {
    let h = |n: header::HeaderName| headers.get(n).and_then(|v| v.to_str().ok()).unwrap_or("");
    let (host, origin) = (h(header::HOST), h(header::ORIGIN));
    [name, "127.0.0.1", "localhost"].iter().any(|n| host == format!("{n}:{port}")) && (origin.is_empty() || origin == format!("http://{name}:{port}"))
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
        return Fail(StatusCode::UNAUTHORIZED, tr!("Open Rolica with the command `rolica` to sign in to this window.").into()).into_response();
    }
    next.run(req).await
}

/// One-time link, so that the long-lived token never shows up in a URL or history.
async fn ticket(State(e): S) -> R {
    let t = crate::engine::random_token();
    let mut g = e.tickets.lock().unwrap();
    g.retain(|_, at| at.elapsed() < Duration::from_secs(120));
    g.insert(t.clone(), Instant::now());
    Ok(Json(json!({"url":format!("http://{}:{}/login?ticket={t}", e.host, port(&e))})))
}

async fn login(State(e): S, Query(q): Query<HashMap<String, String>>) -> Response {
    let ok = q.get("ticket").and_then(|t| e.tickets.lock().unwrap().remove(t)).is_some_and(|at| at.elapsed() < Duration::from_secs(120));
    if !ok {
        return (StatusCode::UNAUTHORIZED, lang::local(tr!("This link has expired. Run `rolica` again."))).into_response();
    }
    let cookie = format!("{COOKIE}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000", session_value(&e));
    ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
}

/// The page's texts and how it looks. It asks before anybody has signed in, and nothing here is private.
async fn words(State(e): S, Query(q): Query<HashMap<String, String>>) -> Response {
    let code = q.get("of").filter(|c| lang::known(c)).unwrap_or(&e.cfg.language).clone();
    let none = lang::Words::new();
    let words = lang::catalog(&code).unwrap_or(&none);
    Json(json!({"code":code,"words":words,"all":lang::LANGUAGES,"text_size":e.cfg.text_size,"font":e.cfg.font})).into_response()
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

async fn state(State(e): S) -> R {
    let (roles, role_errors) = e.roles.all();
    let projects = e.db.list::<Project>("", "")?;
    // Work of the leader belongs to no mission; the page only needs what it does now.
    let mut runs: Vec<Run> = vec![];
    let (mut missions, mut messages) = (vec![], vec![]);
    for p in &projects {
        missions.extend(recent(e.db.list(&p.id, "")?));
        messages.extend(e.db.newest::<Message>(&p.id, 500)?);
        runs.extend(e.db.newest::<Run>(&p.id, 200)?.into_iter().filter(|r| r.mission.is_empty()));
    }
    let mut notes: Vec<Note> = vec![];
    for m in &missions {
        notes.extend(e.notes(&m.id, &m.project));
    }
    let (tasks, work) = work_of(&e, &missions)?;
    runs.extend(work);
    let mut chats = e.db.list::<Chat>("", "")?;
    // Those that were put away are only fetched when somebody looks for them.
    chats.retain(|c| c.archived.is_none());
    shown(json!({
        "version":env!("CARGO_PKG_VERSION"),"sandboxed":e.strength.writes,"strength":e.strength,"blocked":e.may_run().is_err(),"os":crate::os::NAME,"max_agents":e.cfg.max_agents,"now":now(),
        "project":projects,"chat":chats,"mission":missions,"task":tasks,
        "run":runs,"message":messages,"question":e.db.list::<Question>("", "")?,"proposal":e.db.list::<Proposal>("", "")?,
        "harness":e.db.list::<HarnessState>("", "")?,"tokens":e.used_tokens()?,"roles":roles.iter().map(|r| e.role_for_user(r)).collect::<Vec<_>>(),"role_errors":role_errors,
        "note":notes,"languages":lang::LANGUAGES,"home":e.paths.home,"new_home":e.home_folder(),
    }))
}

/// A file the page brings: written down as it arrives, and handed over with the next message.
async fn attach(State(e): S, Query(q): Query<HashMap<String, String>>, body: Body) -> R {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    const MOST: u64 = 500 << 20;
    let path = e.place_for(q.get("name").map_or("", String::as_str))?;
    let written = async {
        let mut file = tokio::fs::File::create(&path).await?;
        let (mut size, mut parts) = (0, body.into_data_stream());
        while let Some(part) = parts.next().await {
            let part = part?;
            size += part.len() as u64;
            anyhow::ensure!(size <= MOST, tr!("this file is larger than 500 MB; tell the leader where it lies instead"));
            file.write_all(&part).await?;
        }
        file.flush().await?;
        anyhow::Ok(size)
    };
    let size = match written.await {
        Ok(size) => size,
        Err(e) => {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(e.into());
        }
    };
    Ok(Json(json!({"path":path,"name":path.file_name().map(|n| n.to_string_lossy()),"size":size})))
}

async fn shutdown(State(e): S) -> R {
    tokio::spawn(async move {
        e.shutdown().await;
        // Whoever asked should still get the answer: with nothing running, this is quicker than sending it.
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::process::exit(0);
    });
    done()
}

/// Everything the window can do goes through here; see `actions`.
async fn act(State(e): S, Path(name): Path<String>, Json(b): Json<Value>) -> R {
    shown(actions::run(&e, &name, &b).await?)
}

/// A result file as it is, so that the page can show pictures, documents and web pages. The address
/// holds a secret for one mission, because a page that agents made is kept apart from this one and
/// gets none of its rights: `sandbox` gives it an origin of its own that no route here accepts.
async fn view(State(e): S, Path((token, path)): Path<(String, String)>, Query(q): Query<HashMap<String, String>>) -> Response {
    let found = e.previews.lock().unwrap().iter().find(|v| v.0 == token).cloned();
    let Some((_, mission, project)) = found else { return (StatusCode::NOT_FOUND, "not found").into_response() };
    let path = if path.is_empty() || path.ends_with('/') { format!("{path}index.html") } else { path };
    let data = match e.result_file(&mission, &project, &path, q.contains_key("old")).await {
        Ok(d) => d,
        Err(er) => return Fail::from(er).into_response(),
    };
    let mime = mime_guess::from_path(&path).first_or_octet_stream();
    let name: String =
        path.rsplit('/').next().unwrap_or("").chars().map(|c| if c.is_ascii_alphanumeric() || "._- ".contains(c) { c } else { '_' }).collect();
    let how = if q.contains_key("save") { "attachment" } else { "inline" };
    let mime = if mime.type_() == "text" { format!("{}; charset=utf-8", mime.essence_str()) } else { mime.to_string() };
    let policy =
        "sandbox allow-scripts; default-src 'self' https: data: blob: 'unsafe-inline' 'unsafe-eval'; frame-ancestors 'self'; form-action 'none'";
    let policy = if mime == "application/pdf" { "default-src 'self'; frame-ancestors 'self'" } else { policy };
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CONTENT_DISPOSITION, format!("{how}; filename=\"{name}\"")),
            (header::CACHE_CONTROL, "no-store".into()),
            (header::CONTENT_SECURITY_POLICY, policy.into()),
            // Fonts and scripts of such a page are fetched by a page without an origin.
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".into()),
        ],
        data,
    )
        .into_response()
}

/// One message from an agent to one of its MCP servers.
async fn gate(State(e): S, Path(name): Path<String>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    let Some(kit) = e.kit(bearer(&h)) else { return StatusCode::UNAUTHORIZED.into_response() };
    match e.gate(&kit, &name, b).await {
        Some(mut v) => {
            lang::show_all(&mut v, lang::ENGLISH);
            Json(v).into_response()
        }
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// The hooks of Claude Code, and of the others, which can speak like it: they ask before each tool
/// and tell after it.
async fn claude_hook(State(e): S, Path(event): Path<String>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    let Some(kit) = e.kit(bearer(&h)) else { return StatusCode::UNAUTHORIZED.into_response() };
    let mut u = Use::named(b["tool_name"].as_str().unwrap_or(""), &b["tool_input"]);
    // These two may ask once more, through the protocol, and put a server's name in front of its tools.
    let asks_again = match kit.cli.as_str() {
        "copilot" => Some('-'),
        "opencode" => Some('_'),
        _ => None,
    };
    if let Some(sep) = asks_again {
        let names = kit.servers.keys().map(String::as_str).chain(["rolica"]);
        if let Some(t) = names.filter_map(|s| Some(format!("mcp:{s}/{}", u.tool.strip_prefix(&format!("{s}{sep}"))?))).next() {
            u.tool = t;
        }
    }
    // What goes to a server is judged on its way there.
    let served = u.tool.starts_with("mcp:");
    let mut out = json!({"hookEventName":event});
    if event == "PreToolUse" {
        if served {
            // Helpers have the same connections as the agent that they work for, but not its place in the team.
            if b["agent_id"].is_string() && u.tool == "mcp:rolica/submit_report" {
                out["permissionDecision"] = json!("deny");
                out["permissionDecisionReason"] = json!("Only the agent that you work for hands in the report. Give your result back to it.");
            }
        } else if let Some(why) = e.may_use_tool(&kit, &u).await {
            let _ = e.db.log(&kit.run, "notice", &tr!("refused: {0}: {1}", u.plain(&kit.cwd), why), Value::Null);
            out["permissionDecision"] = json!("deny");
            out["permissionDecisionReason"] = json!(lang::english(&why));
        } else if let Some(call) = b["tool_use_id"].as_str().filter(|_| asks_again.is_some()) {
            kit.judged.lock().unwrap().insert(call.into());
        }
    } else if kit.cli == "claude" || !served {
        let ok = b["hook_event_name"] != "PostToolUseFailure" && !matches!(b["tool_result"]["result_type"].as_str(), Some(r) if r != "success");
        let text = match [&b["tool_response"], &b["tool_result"]["text_result_for_llm"]].into_iter().find(|v| !v.is_null()) {
            Some(Value::String(s)) => s.clone(),
            v => v.map(Value::to_string).unwrap_or_default(),
        };
        let mut more = e.was_used(&kit, &u, ok, &text).await;
        more.extend(e.news_for(&kit.task));
        if !more.is_empty() {
            out["additionalContext"] = json!(lang::english(&more.join("\n\n")));
        }
    }
    Json(json!({"hookSpecificOutput":out})).into_response()
}

/// Where the sign-in page of an MCP server sends the browser back to.
async fn signed_in(State(e): S, Query(q): Query<HashMap<String, String>>) -> Response {
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    let (store, state, code) = (e.roles.store.clone(), get("state"), get("code"));
    let r = match q.get("error") {
        Some(er) => Err(anyhow::anyhow!("{er} {}", get("error_description"))),
        None => tokio::task::spawn_blocking(move || crate::oauth::finish(&store, &state, &code)).await.unwrap_or_else(|e| Err(e.into())),
    };
    if let Ok(name) = &r {
        let what = if e.roles.store.has(crate::store::What::Mcp, name) { crate::store::What::Mcp } else { crate::store::What::Plugin };
        e.check_soon(what, &e.roles.store.owner(name), "", true);
    }
    e.db.publish(json!({"type":"roles"}));
    let text = match r {
        Ok(name) => tr!("Signed in to {0}. You can close this page and go back to Rolica.", name),
        Err(er) => tr!("Not signed in: {0}", format!("{:#}", er)),
    };
    let safe = lang::local(&text).replace('&', "&amp;").replace('<', "&lt;");
    axum::response::Html(format!("<!doctype html><html translate=no><meta charset=utf-8><meta name=google content=notranslate><title>Rolica</title><body style=\"font:20px system-ui;display:grid;place-items:center;height:90vh;text-align:center\"><p>{safe}</p>")).into_response()
}

async fn feed(State(e): S, up: WebSocketUpgrade) -> Response {
    let rx = e.db.feed.subscribe();
    up.on_upgrade(move |s| pump(e, s, rx))
}

/// Counts a window that is on screen, for as long as it says so and is connected.
struct Eyes(Arc<Engine>, bool);
impl Eyes {
    fn set(&mut self, on: bool) {
        use std::sync::atomic::Ordering::Relaxed;
        if on != self.1 {
            self.1 = on;
            if on {
                self.0.watching.fetch_add(1, Relaxed)
            } else {
                self.0.watching.fetch_sub(1, Relaxed)
            };
        }
    }
}
impl Drop for Eyes {
    fn drop(&mut self) {
        self.set(false);
    }
}

/// An event with its texts in the user's language. Most hold none.
fn in_words(event: String) -> String {
    if !event.contains("\\u0002") {
        return event;
    }
    serde_json::from_str(&event).map_or(event, |mut v| {
        lang::show_all(&mut v, &lang::current());
        v.to_string()
    })
}

async fn pump(e: Arc<Engine>, mut s: ws::WebSocket, mut rx: tokio::sync::broadcast::Receiver<String>) {
    use tokio::sync::broadcast::error::RecvError;
    let mut eyes = Eyes(e, false);
    let mut beat = tokio::time::interval(Duration::from_secs(20));
    loop {
        tokio::select! {
            m = rx.recv() => {
                let text = match m {
                    Ok(t) => in_words(t),
                    // A slow window missed something; it reloads the full state.
                    Err(RecvError::Lagged(_)) => json!({"type":"resync"}).to_string(),
                    Err(RecvError::Closed) => return,
                };
                if s.send(ws::Message::Text(text.into())).await.is_err() { return; }
            }
            _ = beat.tick() => if s.send(ws::Message::Ping(Default::default())).await.is_err() { return; },
            m = s.recv() => match m {
                Some(Ok(ws::Message::Text(t))) => eyes.set(t.as_str() == "visible"),
                Some(Ok(_)) => {}
                _ => return,
            },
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
        Some(mut v) => {
            lang::show_all(&mut v, lang::ENGLISH);
            Json(v).into_response()
        }
        None => StatusCode::ACCEPTED.into_response(),
    }
}

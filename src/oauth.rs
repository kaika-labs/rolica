//! Signing in to remote MCP servers (OAuth 2.1 with PKCE, as the MCP specification asks for).
//! The user signs in on the service's own page; Rolica only keeps the token it gets back.
use crate::{
    engine::random_token,
    store::{Store, Values},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

const KEY: &str = "oauth";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Login {
    client: String,
    #[serde(default)]
    secret: String,
    token_url: String,
    resource: String,
    access: String,
    #[serde(default)]
    refresh: String,
    /// Unix seconds; 0 when the service did not say.
    #[serde(default)]
    expires: i64,
}

struct Pending {
    name: String,
    verifier: String,
    back: String,
    login: Login,
    since: Instant,
}
static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Default::default);

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).http_status_as_error(false).max_redirects(3).build().into()
}

pub fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn form(v: &[(&str, &str)]) -> String {
    v.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&")
}

/// Only encrypted addresses, except on this very machine.
fn safe(url: &str) -> Result<&str> {
    let host = url.split('/').nth(2).unwrap_or("").split(':').next().unwrap_or("");
    ensure!(
        url.starts_with("https://") || url.starts_with("http://") && ["127.0.0.1", "localhost"].contains(&host),
        tr!("the sign-in address is not safe: {0}", url)
    );
    Ok(url)
}

fn get(url: &str) -> Option<Value> {
    let mut r = agent().get(safe(url).ok()?).header("accept", "application/json").call().ok()?;
    r.status().is_success().then(|| r.body_mut().read_json().ok()).flatten()
}

/// Scheme and host, and the path.
fn split(url: &str) -> (String, String) {
    let i = url.find("://").map(|i| i + 3).unwrap_or(0);
    let cut = url[i..].find('/').map(|j| i + j).unwrap_or(url.len());
    (url[..cut].into(), url[cut..].split(['?', '#']).next().unwrap_or("").trim_end_matches('/').into())
}

pub fn has(store: &Store, name: &str) -> bool {
    store.values(name).contains_key(KEY)
}
pub fn forget(store: &Store, name: &str) -> Result<()> {
    store.set_values(name, &Values::from([(KEY.into(), String::new())]))
}

/// Start a sign-in. Returns the page the user has to open.
pub fn begin(store: &Store, name: &str, base: &str) -> Result<String> {
    let mut def = store.server(name)?.0;
    ensure!(!def.url.is_empty(), tr!("{0} runs on this computer, so it needs no sign-in", name));
    def.url = crate::gate::fill(&def.url, &store.values(&store.owner(name)), &[])?;
    let (origin, path) = split(safe(&def.url)?);
    let r = agent()
        .post(&def.url)
        .header("accept", "application/json, text/event-stream")
        .send_json(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"rolica","version":"1"}}}))?;
    let hint = r.headers().get("www-authenticate").and_then(|h| h.to_str().ok()).unwrap_or("").to_string();
    let part = |k: &str| hint.split_once(&format!("{k}=\"")).and_then(|(_, r)| r.split_once('"')).map(|(v, _)| v.to_string());
    let about = part("resource_metadata")
        .and_then(|u| get(&u))
        .or_else(|| get(&format!("{origin}/.well-known/oauth-protected-resource{path}")))
        .or_else(|| get(&format!("{origin}/.well-known/oauth-protected-resource")))
        .unwrap_or_default();
    let issuer = about["authorization_servers"][0].as_str().unwrap_or(&origin).trim_end_matches('/').to_string();
    let (io, ip) = split(safe(&issuer)?);
    let server = [
        format!("{io}/.well-known/oauth-authorization-server{ip}"),
        format!("{io}/.well-known/openid-configuration{ip}"),
        format!("{issuer}/.well-known/openid-configuration"),
    ]
    .iter()
    .find_map(|u| get(u))
    .unwrap_or_else(|| json!({"authorization_endpoint":format!("{io}/authorize"),"token_endpoint":format!("{io}/token"),"registration_endpoint":format!("{io}/register")}));
    let url = |k: &str| -> Result<String> { Ok(safe(server[k].as_str().with_context(|| tr!("the service does not tell its {0}", k))?)?.to_string()) };
    let back = format!("{base}/oauth/callback");
    let own = store.values(name);
    let scope = part("scope")
        .unwrap_or_else(|| about["scopes_supported"].as_array().into_iter().flatten().filter_map(|s| s.as_str()).collect::<Vec<_>>().join(" "));
    let (client, secret) = match own.get("oauth_client_id") {
        Some(id) => (id.clone(), own.get("oauth_client_secret").cloned().unwrap_or_default()),
        None => {
            let to = url("registration_endpoint")
                .context(tr!("this service takes no automatic registration; create an OAuth app there and enter oauth_client_id"))?;
            let mut r = agent().post(&to).send_json(json!({
                "client_name":"Rolica","redirect_uris":[back],"grant_types":["authorization_code","refresh_token"],"response_types":["code"],
                "token_endpoint_auth_method":"none","scope":scope
            }))?;
            let v: Value = r.body_mut().read_json().unwrap_or_default();
            ensure!(
                r.status().is_success(),
                tr!("the service refused the registration: {0}", v["error_description"].as_str().unwrap_or(r.status().as_str()))
            );
            (v["client_id"].as_str().context(tr!("the service returned no client_id"))?.into(), v["client_secret"].as_str().unwrap_or("").into())
        }
    };
    let (verifier, state) = (random_token(), random_token());
    let resource = about["resource"].as_str().unwrap_or(&def.url).to_string();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    let page = url("authorization_endpoint")?;
    let login = Login { client: client.clone(), secret, token_url: url("token_endpoint")?, resource: resource.clone(), ..Default::default() };
    let mut all = PENDING.lock().unwrap();
    all.retain(|_, p| p.since.elapsed() < Duration::from_secs(900));
    all.insert(state.clone(), Pending { name: name.into(), verifier, back: back.clone(), login, since: Instant::now() });
    let q = form(&[
        ("response_type", "code"),
        ("client_id", &client),
        ("redirect_uri", &back),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("state", &state),
        ("scope", &scope),
        ("resource", &resource),
    ]);
    Ok(format!("{page}{}{q}", if page.contains('?') { '&' } else { '?' }))
}

fn ask(login: &mut Login, fields: &[(&str, &str)]) -> Result<()> {
    let mut all = fields.to_vec();
    let (client, secret, resource) = (login.client.clone(), login.secret.clone(), login.resource.clone());
    all.extend([("client_id", client.as_str()), ("client_secret", &secret), ("resource", &resource)]);
    let mut r = agent()
        .post(safe(&login.token_url)?)
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .send(form(&all))?;
    let v: Value = r.body_mut().read_json().unwrap_or_default();
    login.access = v["access_token"]
        .as_str()
        .with_context(|| tr!("the service refused: {0}", v["error_description"].as_str().or(v["error"].as_str()).unwrap_or(r.status().as_str())))?
        .into();
    if let Some(t) = v["refresh_token"].as_str() {
        login.refresh = t.into();
    }
    login.expires = v["expires_in"].as_i64().map_or(0, |s| crate::model::now().as_second() + s);
    Ok(())
}

fn keep(store: &Store, name: &str, l: &Login) -> Result<()> {
    store.set_values(name, &Values::from([(KEY.into(), serde_json::to_string(l)?)]))
}

/// The service sent the user back. Returns the server's name.
pub fn finish(store: &Store, state: &str, code: &str) -> Result<String> {
    let mut p = PENDING.lock().unwrap().remove(state).context(tr!("this sign-in has expired, please begin again"))?;
    ask(&mut p.login, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &p.back), ("code_verifier", &p.verifier)])?;
    keep(store, &p.name, &p.login)?;
    Ok(p.name)
}

/// The current token, renewed when it has run out. `None` when nobody signed in.
pub fn token(store: &Store, name: &str, renew: bool) -> Result<Option<String>> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner()); // a refresh token often works only once
    let Some(text) = store.values(name).remove(KEY) else { return Ok(None) };
    let mut l: Login = serde_json::from_str(&text)?;
    let old = l.expires > 0 && l.expires < crate::model::now().as_second() + 60;
    if (old || renew) && !l.refresh.is_empty() {
        let refresh = l.refresh.clone();
        ask(&mut l, &[("grant_type", "refresh_token"), ("refresh_token", &refresh)])
            .context(tr!("the sign-in of the MCP server has ended, please sign in again"))?;
        keep(store, name, &l)?;
    }
    Ok(Some(l.access))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses() {
        assert_eq!(split("https://a.b/c/d?x=1"), ("https://a.b".into(), "/c/d".into()));
        assert_eq!(split("https://a.b"), ("https://a.b".into(), String::new()));
        assert!(safe("https://a.b/x").is_ok() && safe("http://127.0.0.1:9/x").is_ok());
        assert!(safe("http://a.b").is_err() && safe("http://localhost.evil.com/").is_err() && safe("file:///etc").is_err());
        assert_eq!(form(&[("a", "b c"), ("d", "")]), "a=b%20c");
    }
}

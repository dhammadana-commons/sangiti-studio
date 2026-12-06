//! Supabase from the browser: auth (OAuth redirect or emailed link, with token refresh) and
//! PostgREST reads and writes as the signed-in scholar. Row-level security in Saṅgīti
//! decides what each request may do; the studio only shows or hides buttons to match.

use base64::Engine;
use gloo_net::http::{Request, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wasm_bindgen::JsValue;

#[derive(Clone, Debug)]
pub struct Config {
    pub url: String,
    pub key: String,
    pub providers: Vec<(String, String)>,
    pub email: bool,
}

/// Reads `window.COLOPHON` (config.js), so providers can change without a rebuild.
pub fn config() -> Config {
    let get = |o: &JsValue, k: &str| js_sys::Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED);
    let w = web_sys::window().expect("window");
    let c = get(&w, "COLOPHON");
    let s = |k: &str| get(&c, k).as_string().unwrap_or_default();
    let providers = js_sys::Array::from(&get(&c, "providers"))
        .iter()
        .filter_map(|p| Some((get(&p, "id").as_string()?, get(&p, "label").as_string()?)))
        .collect();
    Config { url: s("url").trim_end_matches('/').to_string(), key: s("key"), providers, email: get(&c, "email").as_bool().unwrap_or(false) }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: f64,
    pub user_id: String,
    pub email: Option<String>,
    pub name: Option<String>,
    /// The ORCID iD, when the account signed in with ORCID (its `sub` claim).
    #[serde(default)]
    pub orcid: Option<String>,
}

const SESSION_KEY: &str = "colophon:session";

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}
pub fn load_session() -> Option<Session> {
    serde_json::from_str(&storage()?.get_item(SESSION_KEY).ok()??).ok()
}
pub fn save_session(s: Option<&Session>) {
    if let Some(st) = storage() {
        let _ = match s {
            Some(s) => st.set_item(SESSION_KEY, &serde_json::to_string(s).unwrap_or_default()),
            None => st.remove_item(SESSION_KEY),
        };
    }
}

fn now() -> f64 {
    js_sys::Date::now() / 1000.0
}

/// Claims from an access token (no verification here: Supabase verifies on every request).
fn claims(jwt: &str) -> Value {
    let part = jwt.split('.').nth(1).unwrap_or("");
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(part.trim_end_matches('='))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}

fn session_from(access: &str, refresh: &str, expires_in: f64) -> Session {
    let c = claims(access);
    let meta = &c["user_metadata"];
    let given = [meta["given_name"].as_str(), meta["family_name"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let name = ["full_name", "name", "preferred_username"].iter().find_map(|k| meta[*k].as_str()).map(str::to_string)
        .or_else(|| Some(given).filter(|g| !g.is_empty()));
    let orcid = (meta["iss"].as_str().is_some_and(|i| i.trim_end_matches('/') == "https://orcid.org"))
        .then(|| meta["sub"].as_str().map(str::to_string))
        .flatten();
    Session {
        access_token: access.into(),
        refresh_token: refresh.into(),
        expires_at: c["exp"].as_f64().unwrap_or(now() + expires_in),
        user_id: c["sub"].as_str().unwrap_or_default().into(),
        email: c["email"].as_str().filter(|e| !e.is_empty()).map(str::to_string),
        name,
        orcid,
    }
}

/// After an OAuth or emailed-link sign-in, Supabase returns to the studio with the tokens in
/// the URL fragment. Take them, and clean the address bar.
pub fn session_from_url() -> Result<Option<Session>, String> {
    let w = web_sys::window().ok_or("no window")?;
    let hash = w.location().hash().unwrap_or_default();
    let params: Vec<(String, String)> = hash
        .trim_start_matches('#')
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), js_sys::decode_uri_component(&v.replace('+', " ")).ok().and_then(|s| s.as_string()).unwrap_or_default()))
        .collect();
    let get = |k: &str| params.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    if let Some(err) = get("error_description").or_else(|| get("error")) {
        clear_hash();
        return Err(err);
    }
    let (Some(a), Some(r)) = (get("access_token"), get("refresh_token")) else { return Ok(None) };
    let s = session_from(&a, &r, get("expires_in").and_then(|e| e.parse().ok()).unwrap_or(3600.0));
    save_session(Some(&s));
    clear_hash();
    Ok(Some(s))
}

fn clear_hash() {
    if let Some(w) = web_sys::window() {
        let path = w.location().pathname().unwrap_or_default();
        let _ = w.history().map(|h| h.replace_state_with_url(&JsValue::NULL, "", Some(&path)));
    }
}

fn here() -> String {
    let l = web_sys::window().unwrap().location();
    format!("{}{}", l.origin().unwrap_or_default(), l.pathname().unwrap_or_default())
}

pub fn sign_in_url(cfg: &Config, provider: &str) -> String {
    let enc = |s: &str| String::from(js_sys::encode_uri_component(s));
    format!("{}/auth/v1/authorize?provider={}&redirect_to={}", cfg.url, enc(provider), enc(&here()))
}

pub async fn email_link(cfg: &Config, email: &str) -> Result<(), String> {
    let enc = String::from(js_sys::encode_uri_component(&here()));
    let r = Request::post(&format!("{}/auth/v1/otp?redirect_to={enc}", cfg.url))
        .header("apikey", &cfg.key)
        .json(&serde_json::json!({ "email": email, "create_user": true }))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if r.ok() { Ok(()) } else { Err(error_text(r).await) }
}

pub async fn sign_out(cfg: &Config, s: &Session) {
    let _ = Request::post(&format!("{}/auth/v1/logout", cfg.url))
        .header("apikey", &cfg.key)
        .header("Authorization", &format!("Bearer {}", s.access_token))
        .send()
        .await;
    save_session(None);
}

/// A fresh session: refreshed a minute before it expires.
pub async fn fresh(cfg: &Config) -> Option<Session> {
    let s = load_session()?;
    if s.expires_at - now() > 60.0 {
        return Some(s);
    }
    let r = Request::post(&format!("{}/auth/v1/token?grant_type=refresh_token", cfg.url))
        .header("apikey", &cfg.key)
        .json(&serde_json::json!({ "refresh_token": s.refresh_token }))
        .ok()?
        .send()
        .await
        .ok()?;
    if !r.ok() {
        save_session(None);
        return None;
    }
    let v: Value = r.json().await.ok()?;
    let mut n = session_from(v["access_token"].as_str()?, v["refresh_token"].as_str()?, v["expires_in"].as_f64().unwrap_or(3600.0));
    if n.name.is_none() {
        n.name = s.name;
    }
    if n.orcid.is_none() {
        n.orcid = s.orcid;
    }
    save_session(Some(&n));
    Some(n)
}

async fn error_text(r: gloo_net::http::Response) -> String {
    let status = r.status();
    let body: Value = r.json().await.unwrap_or(Value::Null);
    let msg = ["message", "msg", "error_description", "error"].iter().find_map(|k| body[*k].as_str()).unwrap_or("request failed");
    format!("{msg} ({status})")
}

/// PostgREST as the signed-in scholar (or anonymously).
pub struct Db {
    pub cfg: Config,
}

impl Db {
    async fn auth(&self, b: RequestBuilder) -> RequestBuilder {
        let token = fresh(&self.cfg).await.map(|s| s.access_token).unwrap_or_else(|| self.cfg.key.clone());
        b.header("apikey", &self.cfg.key).header("Authorization", &format!("Bearer {token}"))
    }
    fn url(&self, path: &str) -> String {
        format!("{}/rest/v1/{}", self.cfg.url, path)
    }
    pub async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        let r = self.auth(Request::get(&self.url(path))).await.send().await.map_err(|e| e.to_string())?;
        if !r.ok() {
            return Err(error_text(r).await);
        }
        r.json().await.map_err(|e| e.to_string())
    }
    /// Every row of a query, page by page. PostgREST caps one response (Supabase: 1000 rows),
    /// so a single `get` silently drops the rest. `path` must carry an `order=` for stable pages.
    /// Stops at the first empty page, so a lower server cap still pages correctly.
    pub async fn get_all<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<Vec<T>, String> {
        const PAGE: usize = 1000;
        let mut out = Vec::new();
        loop {
            let page: Vec<T> = self.get(&format!("{path}&limit={PAGE}&offset={}", out.len())).await?;
            let n = page.len();
            out.extend(page);
            if n == 0 {
                return Ok(out);
            }
        }
    }
    pub async fn post(&self, path: &str, body: &Value) -> Result<(), String> {
        let r = self.auth(Request::post(&self.url(path))).await.header("Prefer", "return=minimal").json(body).map_err(|e| e.to_string())?.send().await.map_err(|e| e.to_string())?;
        if r.ok() { Ok(()) } else { Err(error_text(r).await) }
    }
    /// A database function (PostgREST `rpc/`), as the signed-in scholar.
    pub async fn rpc<T: serde::de::DeserializeOwned>(&self, name: &str, args: &Value) -> Result<T, String> {
        let r = self.auth(Request::post(&self.url(&format!("rpc/{name}")))).await.json(args).map_err(|e| e.to_string())?.send().await.map_err(|e| e.to_string())?;
        if !r.ok() {
            return Err(error_text(r).await);
        }
        r.json().await.map_err(|e| e.to_string())
    }
    /// PATCH, returning how many rows changed (0 means the policies didn't allow it).
    pub async fn patch(&self, path: &str, body: &Value) -> Result<usize, String> {
        let r = self.auth(Request::patch(&self.url(path))).await.header("Prefer", "return=representation").json(body).map_err(|e| e.to_string())?.send().await.map_err(|e| e.to_string())?;
        if !r.ok() {
            return Err(error_text(r).await);
        }
        let v: Value = r.json().await.map_err(|e| e.to_string())?;
        Ok(v.as_array().map(|a| a.len()).unwrap_or(0))
    }
}

pub fn enc(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

use crate::db::{now_utc_iso, session_expiry_iso, AthleteRow, SessionRow};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use url::Url;
use wasm_bindgen::JsValue;
use worker::{D1Database, Env, Fetch, Headers, Method, Request, RequestInit, Response, Result};

type HmacSha256 = Hmac<Sha256>;

pub const SESSION_COOKIE_HTTPS: &str = "__Host-ft_session";
pub const SESSION_COOKIE_HTTP: &str = "ft_session";
const OIDC_STATE_COOKIE: &str = "ft_oidc_state";

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub sub: String,
    pub username: String,
    pub display_name: String,
    pub groups: Vec<String>,
    pub is_player: bool,
    pub is_organizer: bool,
    pub athlete: Option<AthleteRow>,
    pub is_dev_mode: bool,
}

#[derive(Debug, Deserialize)]
struct OidcDiscovery {
    authorization_endpoint: String,
    token_endpoint: String,
    userinfo_endpoint: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OidcTokenResponse {
    access_token: Option<String>,
    id_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct IdTokenClaims {
    sub: String,
    aud: Option<serde_json::Value>,
    exp: Option<i64>,
    nonce: Option<String>,
    preferred_username: Option<String>,
    name: Option<String>,
    #[serde(default)]
    groups: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct UserInfoClaims {
    sub: Option<String>,
    preferred_username: Option<String>,
    name: Option<String>,
    #[serde(default)]
    groups: Vec<String>,
}

#[derive(Debug, serde::Serialize, Deserialize)]
struct OidcStatePayload {
    state: String,
    nonce: String,
    code_verifier: String,
    exp: i64,
}

pub fn env_str(env: &Env, key: &str) -> Option<String> {
    env.var(key)
        .ok()
        .map(|v| v.to_string())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            env.secret(key)
                .ok()
                .map(|v| v.to_string())
                .filter(|s| !s.trim().is_empty())
        })
}

pub fn is_local_dev(req: &Request, env: &Env) -> bool {
    let mode = env_str(env, "AUTH_MODE").unwrap_or_default();
    if mode != "dev" {
        return false;
    }
    match req.url() {
        Ok(u) => matches!(u.host_str(), Some("localhost" | "127.0.0.1")),
        Err(_) => false,
    }
}

pub fn is_https_request(req: &Request) -> bool {
    if let Ok(u) = req.url() {
        if u.scheme() == "https" {
            return true;
        }
    }
    req.headers()
        .get("x-forwarded-proto")
        .ok()
        .flatten()
        .map(|v| v.eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

fn session_secret(env: &Env) -> Result<Vec<u8>> {
    let s = env_str(env, "SESSION_SECRET")
        .ok_or_else(|| worker::Error::RustError("SESSION_SECRET is not configured".into()))?;
    Ok(s.into_bytes())
}

pub fn wrapped_share_secret(env: &Env) -> Option<Vec<u8>> {
    env_str(env, "SESSION_SECRET").map(String::into_bytes)
}

pub fn sign_wrapped_share_token(
    secret: &[u8],
    edition_id: i64,
    athlete_id: i64,
) -> std::result::Result<String, String> {
    let mut mac =
        HmacSha256::new_from_slice(secret).map_err(|e| format!("HMAC init failed: {e}"))?;
    let msg = format!("wshare:{edition_id}:{athlete_id}");
    mac.update(msg.as_bytes());
    let full = mac.finalize().into_bytes();
    let sig = URL_SAFE_NO_PAD.encode(&full[..16]);
    Ok(format!("{athlete_id}.{sig}"))
}

pub fn verify_wrapped_share_token(secret: &[u8], edition_id: i64, token: &str) -> Option<i64> {
    let (aid_str, sig_str) = token.trim().split_once('.')?;
    let athlete_id: i64 = aid_str.parse().ok()?;
    let provided = URL_SAFE_NO_PAD.decode(sig_str).ok()?;
    if provided.len() != 16 {
        return None;
    }
    let mut mac = HmacSha256::new_from_slice(secret).ok()?;
    let msg = format!("wshare:{edition_id}:{athlete_id}");
    mac.update(msg.as_bytes());
    let expected = mac.finalize().into_bytes();
    // Constant-time comparison on the 16-byte MAC prefix
    let mut diff = 0u8;
    for (a, b) in expected[..16].iter().zip(provided.iter()) {
        diff |= a ^ b;
    }
    if diff == 0 {
        Some(athlete_id)
    } else {
        None
    }
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

fn random_token(bytes_len: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes_len];
    getrandom::getrandom(&mut buf)
        .map_err(|e| worker::Error::RustError(format!("RNG failed: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

fn sign_payload(secret: &[u8], data: &str) -> Result<String> {
    let mut mac = HmacSha256::new_from_slice(secret)
        .map_err(|e| worker::Error::RustError(format!("HMAC init failed: {e}")))?;
    mac.update(data.as_bytes());
    let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    Ok(format!("{data}.{sig}"))
}

fn verify_signed_payload(secret: &[u8], signed: &str) -> Option<String> {
    let (data, sig) = signed.rsplit_once('.')?;
    let mut mac = HmacSha256::new_from_slice(secret).ok()?;
    mac.update(data.as_bytes());
    let sig_bytes = URL_SAFE_NO_PAD.decode(sig).ok()?;
    mac.verify_slice(&sig_bytes).ok()?;
    Some(data.to_string())
}

fn parse_cookie_header(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for part in raw.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                map.insert(key.to_string(), v.trim().to_string());
            }
        }
    }
    map
}

pub fn parse_cookies(req: &Request) -> HashMap<String, String> {
    if let Ok(Some(raw)) = req.headers().get("cookie") {
        parse_cookie_header(&raw)
    } else {
        HashMap::new()
    }
}

fn cookie_header(name: &str, value: &str, max_age_secs: i64, secure: bool) -> String {
    let mut parts = vec![
        format!("{name}={value}"),
        "Path=/".to_string(),
        "HttpOnly".to_string(),
        "SameSite=Lax".to_string(),
        format!("Max-Age={max_age_secs}"),
    ];
    if secure {
        parts.push("Secure".to_string());
    }
    parts.join("; ")
}

pub fn is_htmx(req: &Request) -> bool {
    req.headers()
        .get("HX-Request")
        .ok()
        .flatten()
        .map(|v| v == "true")
        .unwrap_or(false)
}

pub fn unauthenticated_response(req: &Request) -> Result<Response> {
    if is_htmx(req) {
        let headers = Headers::new();
        headers.set("HX-Redirect", "/login")?;
        return Ok(Response::empty()?.with_headers(headers).with_status(200));
    }
    if req.path().starts_with("/api/") {
        return Response::error("Unauthorized", 401);
    }
    let origin_url = req.url()?;
    let port = origin_url
        .port()
        .map(|p| format!(":{p}"))
        .unwrap_or_default();
    let login_url = Url::parse(&format!(
        "{}://{}{}/login",
        origin_url.scheme(),
        origin_url.host_str().unwrap_or("fitness.plamper.org"),
        port
    ))
    .map_err(|e| worker::Error::RustError(e.to_string()))?;
    Response::redirect(login_url)
}

fn group_matches(claim: &str, expected: &str) -> bool {
    if claim.eq_ignore_ascii_case(expected) {
        return true;
    }
    if !expected.contains('@') {
        if let Some((short, _domain)) = claim.split_once('@') {
            return short.eq_ignore_ascii_case(expected);
        }
    }
    false
}

pub async fn resolve_session_user(
    req: &Request,
    env: &Env,
    db: &D1Database,
) -> Result<Option<AuthUser>> {
    let cookies = parse_cookies(req);
    let raw_token = cookies
        .get(SESSION_COOKIE_HTTPS)
        .or_else(|| cookies.get(SESSION_COOKIE_HTTP));

    let Some(token) = raw_token else {
        return Ok(None);
    };
    let id_hash = sha256_hex(token);
    let now = now_utc_iso();

    let rows = db
        .prepare(
            "SELECT id_hash, kanidm_sub, kanidm_username, display_name, groups_json, expires_at \
             FROM sessions WHERE id_hash = ?1 AND expires_at > ?2 LIMIT 1",
        )
        .bind(&[JsValue::from_str(&id_hash), JsValue::from_str(&now)])?
        .all()
        .await?
        .results::<SessionRow>()?;

    let Some(sess) = rows.into_iter().next() else {
        return Ok(None);
    };

    let groups: Vec<String> = serde_json::from_str(&sess.groups_json).unwrap_or_default();
    let players_group =
        env_str(env, "KANIDM_PLAYERS_GROUP").unwrap_or_else(|| "fitness_tournament_players".into());
    let organizers_group = env_str(env, "KANIDM_ORGANIZERS_GROUP")
        .unwrap_or_else(|| "fitness_tournament_organizers".into());

    let is_organizer = groups.iter().any(|g| group_matches(g, &organizers_group));
    let is_player = is_organizer || groups.iter().any(|g| group_matches(g, &players_group));

    let athlete = find_athlete_for_identity(db, &sess.kanidm_sub, &sess.kanidm_username).await?;

    Ok(Some(AuthUser {
        sub: sess.kanidm_sub,
        username: sess.kanidm_username,
        display_name: sess.display_name,
        groups,
        is_player,
        is_organizer,
        athlete,
        is_dev_mode: is_local_dev(req, env),
    }))
}

async fn find_athlete_for_identity(
    db: &D1Database,
    sub: &str,
    username: &str,
) -> Result<Option<AthleteRow>> {
    let by_sub = db
        .prepare(
            "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, best_streak, repairable_streak, repair_expires_date, created_at \
             FROM athletes WHERE kanidm_sub = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_str(sub)])?
        .all()
        .await?
        .results::<AthleteRow>()?;
    if let Some(a) = by_sub.into_iter().next() {
        return Ok(Some(a));
    }

    // Fallback: match pre-assigned kanidm_username and bind kanidm_sub on first login
    let by_uname = db
        .prepare(
            "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, best_streak, repairable_streak, repair_expires_date, created_at \
             FROM athletes WHERE LOWER(kanidm_username) = LOWER(?1) LIMIT 1",
        )
        .bind(&[JsValue::from_str(username)])?
        .all()
        .await?
        .results::<AthleteRow>()?;

    if let Some(mut a) = by_uname.into_iter().next() {
        if a.kanidm_sub.is_none() {
            db.prepare("UPDATE athletes SET kanidm_sub = ?1 WHERE id = ?2")
                .bind(&[JsValue::from_str(sub), JsValue::from_f64(a.id as f64)])?
                .run()
                .await?;
            a.kanidm_sub = Some(sub.to_string());
        }
        return Ok(Some(a));
    }

    Ok(None)
}

async fn fetch_discovery(issuer: &str) -> Result<OidcDiscovery> {
    let base = issuer.trim_end_matches('/');
    let url = format!("{base}/.well-known/openid-configuration");
    let mut resp =
        Fetch::Url(Url::parse(&url).map_err(|e| worker::Error::RustError(e.to_string()))?)
            .send()
            .await?;
    if resp.status_code() >= 400 {
        return Err(worker::Error::RustError(format!(
            "OIDC discovery failed ({})",
            resp.status_code()
        )));
    }
    resp.json::<OidcDiscovery>().await
}

fn callback_url(req: &Request, env: &Env) -> Result<String> {
    if let Some(origin) = env_str(env, "SITE_ORIGIN") {
        if !is_local_dev(req, env) {
            return Ok(format!("{}/auth/callback", origin.trim_end_matches('/')));
        }
    }
    let u = req.url()?;
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    Ok(format!(
        "{}://{}{}/auth/callback",
        u.scheme(),
        u.host_str().unwrap_or("localhost"),
        port
    ))
}

pub async fn handle_oidc_login(req: Request, env: Env) -> Result<Response> {
    let issuer = env_str(&env, "KANIDM_ISSUER_URL")
        .ok_or_else(|| worker::Error::RustError("KANIDM_ISSUER_URL is not configured".into()))?;
    let client_id = env_str(&env, "KANIDM_CLIENT_ID")
        .ok_or_else(|| worker::Error::RustError("KANIDM_CLIENT_ID is not configured".into()))?;
    let secret = session_secret(&env)?;
    let discovery = fetch_discovery(&issuer).await?;

    let state = random_token(24)?;
    let nonce = random_token(24)?;
    let code_verifier = random_token(32)?;
    let mut hasher = Sha256::new();
    hasher.update(code_verifier.as_bytes());
    let code_challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());

    let payload = OidcStatePayload {
        state: state.clone(),
        nonce: nonce.clone(),
        code_verifier,
        exp: chrono::Utc::now().timestamp() + 600,
    };
    let encoded_payload = URL_SAFE_NO_PAD.encode(
        serde_json::to_string(&payload)
            .map_err(|e| worker::Error::RustError(e.to_string()))?
            .as_bytes(),
    );
    let signed_state_cookie = sign_payload(&secret, &encoded_payload)?;

    let mut auth_url = Url::parse(&discovery.authorization_endpoint)
        .map_err(|e| worker::Error::RustError(e.to_string()))?;
    let redirect_uri = callback_url(&req, &env)?;
    auth_url
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("scope", "openid profile email groups")
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &code_challenge)
        .append_pair("code_challenge_method", "S256");

    let headers = Headers::new();
    let secure = is_https_request(&req);
    headers.append(
        "Set-Cookie",
        &cookie_header(OIDC_STATE_COOKIE, &signed_state_cookie, 600, secure),
    )?;
    headers.set("Location", auth_url.as_str())?;
    Ok(Response::empty()?.with_headers(headers).with_status(302))
}

pub async fn handle_oidc_callback(req: Request, env: Env, db: &D1Database) -> Result<Response> {
    let url = req.url()?;
    let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
    if let Some(err) = params.get("error") {
        return Response::error(format!("OIDC error: {err}"), 400);
    }
    let code = params
        .get("code")
        .ok_or_else(|| worker::Error::RustError("Missing authorization code".into()))?;
    let state = params
        .get("state")
        .ok_or_else(|| worker::Error::RustError("Missing OIDC state".into()))?;

    let cookies = parse_cookies(&req);
    let raw_state_cookie = cookies
        .get(OIDC_STATE_COOKIE)
        .ok_or_else(|| worker::Error::RustError("Missing OIDC state cookie".into()))?;
    let secret = session_secret(&env)?;
    let encoded_payload = verify_signed_payload(&secret, raw_state_cookie)
        .ok_or_else(|| worker::Error::RustError("Invalid OIDC state cookie signature".into()))?;
    let payload_bytes = URL_SAFE_NO_PAD
        .decode(encoded_payload)
        .map_err(|e| worker::Error::RustError(e.to_string()))?;
    let state_payload: OidcStatePayload = serde_json::from_slice(&payload_bytes)
        .map_err(|e| worker::Error::RustError(e.to_string()))?;

    if state_payload.state != *state || chrono::Utc::now().timestamp() > state_payload.exp {
        return Response::error("Invalid or expired OIDC state", 400);
    }

    let issuer = env_str(&env, "KANIDM_ISSUER_URL")
        .ok_or_else(|| worker::Error::RustError("KANIDM_ISSUER_URL missing".into()))?;
    let client_id = env_str(&env, "KANIDM_CLIENT_ID")
        .ok_or_else(|| worker::Error::RustError("KANIDM_CLIENT_ID missing".into()))?;
    let client_secret = env_str(&env, "KANIDM_CLIENT_SECRET");
    let discovery = fetch_discovery(&issuer).await?;
    let redirect_uri = callback_url(&req, &env)?;

    // Exchange code for tokens
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("grant_type", "authorization_code")
        .append_pair("code", code)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("client_id", &client_id)
        .append_pair("code_verifier", &state_payload.code_verifier);
    if let Some(ref cs) = client_secret {
        form.append_pair("client_secret", cs);
    }
    let body_str = form.finish();

    let token_headers = Headers::new();
    token_headers.set("Content-Type", "application/x-www-form-urlencoded")?;
    let init = RequestInit {
        method: Method::Post,
        headers: token_headers,
        body: Some(JsValue::from_str(&body_str)),
        ..Default::default()
    };
    let token_req = Request::new_with_init(&discovery.token_endpoint, &init)?;
    let mut token_resp = Fetch::Request(token_req).send().await?;
    if token_resp.status_code() >= 400 {
        let err_txt = token_resp.text().await.unwrap_or_default();
        return Response::error(format!("Token exchange failed: {err_txt}"), 502);
    }
    let tokens: OidcTokenResponse = token_resp.json().await?;
    let id_token = tokens
        .id_token
        .ok_or_else(|| worker::Error::RustError("Missing id_token from Kanidm".into()))?;

    // Decode ID token payload (received directly over TLS from Kanidm's token endpoint)
    let jwt_parts: Vec<&str> = id_token.split('.').collect();
    if jwt_parts.len() != 3 {
        return Response::error("Malformed id_token JWT", 502);
    }
    let claims_bytes = URL_SAFE_NO_PAD
        .decode(jwt_parts[1])
        .map_err(|e| worker::Error::RustError(e.to_string()))?;
    let claims: IdTokenClaims = serde_json::from_slice(&claims_bytes)
        .map_err(|e| worker::Error::RustError(e.to_string()))?;

    if let Err(msg) = validate_id_token_claims(
        &claims,
        &state_payload.nonce,
        &client_id,
        chrono::Utc::now().timestamp(),
    ) {
        return Response::error(msg, 400);
    }

    let mut groups = claims.groups;
    let mut username = claims
        .preferred_username
        .unwrap_or_else(|| claims.sub.clone());
    let mut display_name = claims.name.unwrap_or_else(|| username.clone());
    let sub = claims.sub;

    // Fetch userinfo endpoint to gather full Kanidm groups claim if omitted from id_token
    if let (Some(ui_url), Some(access_token)) = (discovery.userinfo_endpoint, tokens.access_token) {
        let ui_headers = Headers::new();
        ui_headers.set("Authorization", &format!("Bearer {access_token}"))?;
        let ui_init = RequestInit {
            method: Method::Get,
            headers: ui_headers,
            ..Default::default()
        };
        if let Ok(ui_req) = Request::new_with_init(&ui_url, &ui_init) {
            if let Ok(mut ui_resp) = Fetch::Request(ui_req).send().await {
                if ui_resp.status_code() < 400 {
                    if let Ok(ui) = ui_resp.json::<UserInfoClaims>().await {
                        if let Some(u_sub) = ui.sub {
                            if u_sub != sub {
                                return Response::error("OIDC userinfo sub mismatch", 400);
                            }
                        }
                        if let Some(u) = ui.preferred_username {
                            username = u;
                        }
                        if let Some(n) = ui.name {
                            display_name = n;
                        }
                        for g in ui.groups {
                            if !groups.contains(&g) {
                                groups.push(g);
                            }
                        }
                    }
                }
            }
        }
    }

    let raw_session_token = create_session(db, &sub, &username, &display_name, &groups).await?;
    let secure = is_https_request(&req);
    let cookie_name = if secure {
        SESSION_COOKIE_HTTPS
    } else {
        SESSION_COOKIE_HTTP
    };

    let headers = Headers::new();
    headers.append(
        "Set-Cookie",
        &cookie_header(cookie_name, &raw_session_token, 14 * 86400, secure),
    )?;
    headers.append(
        "Set-Cookie",
        &cookie_header(OIDC_STATE_COOKIE, "", 0, secure),
    )?;
    headers.set("Location", "/")?;
    Ok(Response::empty()?.with_headers(headers).with_status(302))
}

pub async fn create_session(
    db: &D1Database,
    sub: &str,
    username: &str,
    display_name: &str,
    groups: &[String],
) -> Result<String> {
    let raw_token = random_token(32)?;
    let id_hash = sha256_hex(&raw_token);
    let groups_json =
        serde_json::to_string(groups).map_err(|e| worker::Error::RustError(e.to_string()))?;
    let exp = session_expiry_iso(14);

    db.prepare(
        "INSERT INTO sessions (id_hash, kanidm_sub, kanidm_username, display_name, groups_json, expires_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(&[
        JsValue::from_str(&id_hash),
        JsValue::from_str(sub),
        JsValue::from_str(username),
        JsValue::from_str(display_name),
        JsValue::from_str(&groups_json),
        JsValue::from_str(&exp),
    ])?
    .run()
    .await?;

    Ok(raw_token)
}

pub async fn handle_logout(req: Request, db: &D1Database) -> Result<Response> {
    let cookies = parse_cookies(&req);
    if let Some(tok) = cookies
        .get(SESSION_COOKIE_HTTPS)
        .or_else(|| cookies.get(SESSION_COOKIE_HTTP))
    {
        let id_hash = sha256_hex(tok);
        let _ = db
            .prepare("DELETE FROM sessions WHERE id_hash = ?1")
            .bind(&[JsValue::from_str(&id_hash)])?
            .run()
            .await;
    }

    let secure = is_https_request(&req);
    let headers = Headers::new();
    headers.append(
        "Set-Cookie",
        &cookie_header(SESSION_COOKIE_HTTPS, "", 0, true),
    )?;
    headers.append(
        "Set-Cookie",
        &cookie_header(SESSION_COOKIE_HTTP, "", 0, secure),
    )?;
    headers.set("Location", "/login")?;
    Ok(Response::empty()?.with_headers(headers).with_status(302))
}

pub async fn handle_dev_login(mut req: Request, env: Env, db: &D1Database) -> Result<Response> {
    if !is_local_dev(&req, &env) {
        return Response::error("Forbidden: dev login only allowed on localhost", 403);
    }

    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let athlete_id: i64 = form
        .get("athlete_id")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let role = form.get("role").map(String::as_str).unwrap_or("organizer");

    let rows = db
        .prepare(
            "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, best_streak, repairable_streak, repair_expires_date, created_at \
             FROM athletes WHERE id = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_f64(athlete_id as f64)])?
        .all()
        .await?
        .results::<AthleteRow>()?;
    let athlete = rows
        .into_iter()
        .next()
        .ok_or_else(|| worker::Error::RustError("Unknown athlete_id".into()))?;

    let sub = format!("dev-athlete-{}", athlete.id);
    let uname = athlete
        .kanidm_username
        .clone()
        .unwrap_or_else(|| athlete.display_name.to_lowercase().replace(' ', "_"));
    if athlete.kanidm_sub.as_deref() != Some(&sub) {
        db.prepare("UPDATE athletes SET kanidm_sub = ?1 WHERE id = ?2")
            .bind(&[
                JsValue::from_str(&sub),
                JsValue::from_f64(athlete.id as f64),
            ])?
            .run()
            .await?;
    }

    let players_group = env_str(&env, "KANIDM_PLAYERS_GROUP")
        .unwrap_or_else(|| "fitness_tournament_players".into());
    let organizers_group = env_str(&env, "KANIDM_ORGANIZERS_GROUP")
        .unwrap_or_else(|| "fitness_tournament_organizers".into());
    let mut groups = vec![players_group];
    if role == "organizer" {
        groups.push(organizers_group);
    }

    let raw_token = create_session(db, &sub, &uname, &athlete.display_name, &groups).await?;
    let secure = is_https_request(&req);
    let cookie_name = if secure {
        SESSION_COOKIE_HTTPS
    } else {
        SESSION_COOKIE_HTTP
    };

    let headers = Headers::new();
    headers.append(
        "Set-Cookie",
        &cookie_header(cookie_name, &raw_token, 14 * 86400, secure),
    )?;
    headers.set("Location", "/")?;
    Ok(Response::empty()?.with_headers(headers).with_status(302))
}

fn validate_id_token_claims(
    claims: &IdTokenClaims,
    expected_nonce: &str,
    client_id: &str,
    now_ts: i64,
) -> std::result::Result<(), &'static str> {
    if claims.nonce.as_deref() != Some(expected_nonce) {
        return Err("OIDC nonce mismatch");
    }
    if let Some(exp) = claims.exp {
        if now_ts > exp {
            return Err("Expired id_token");
        }
    }
    if let Some(ref aud) = claims.aud {
        let aud_ok = match aud {
            serde_json::Value::String(s) => s == client_id,
            serde_json::Value::Array(arr) => arr.iter().any(|v| v.as_str() == Some(client_id)),
            _ => false,
        };
        if !aud_ok {
            return Err("OIDC audience mismatch");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_claims() -> IdTokenClaims {
        IdTokenClaims {
            sub: "user-123".to_string(),
            aud: Some(serde_json::json!("fitness-app")),
            exp: Some(2_000_000_000),
            nonce: Some("nonce-abc".to_string()),
            preferred_username: Some("felix".to_string()),
            name: Some("Felix".to_string()),
            groups: vec!["fitness_tournament_players".to_string()],
        }
    }

    #[test]
    fn test_sha256_hex_known_vector() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn test_sign_and_verify_payload_roundtrip_and_tampering() {
        let secret = b"super-secret-signing-key";
        let signed = sign_payload(secret, "payload.data").unwrap();
        assert_eq!(
            verify_signed_payload(secret, &signed).as_deref(),
            Some("payload.data")
        );

        // Wrong secret rejected
        assert!(verify_signed_payload(b"wrong-key", &signed).is_none());
        // Tampered payload rejected
        let tampered_payload = format!("x{signed}");
        assert!(verify_signed_payload(secret, &tampered_payload).is_none());
        // Tampered signature rejected
        let tampered_sig = format!("{signed}A");
        assert!(verify_signed_payload(secret, &tampered_sig).is_none());
        // Malformed inputs rejected
        assert!(verify_signed_payload(secret, "no-dot-here").is_none());
        assert!(verify_signed_payload(secret, "").is_none());
    }

    #[test]
    fn test_parse_cookie_header_cases() {
        let parsed = parse_cookie_header(
            " __Host-ft_session=abc=def== ; ft_oidc_state=xyz ; malformed ; =emptykey ; theme=dark ",
        );
        assert_eq!(
            parsed.get("__Host-ft_session").map(String::as_str),
            Some("abc=def==")
        );
        assert_eq!(parsed.get("ft_oidc_state").map(String::as_str), Some("xyz"));
        assert_eq!(parsed.get("theme").map(String::as_str), Some("dark"));
        assert!(!parsed.contains_key("malformed"));
        assert!(!parsed.contains_key(""));
        assert!(parse_cookie_header("").is_empty());
    }

    #[test]
    fn test_cookie_header_attributes() {
        let https_cookie = cookie_header(SESSION_COOKIE_HTTPS, "tok123", 1209600, true);
        assert_eq!(
            https_cookie,
            "__Host-ft_session=tok123; Path=/; HttpOnly; SameSite=Lax; Max-Age=1209600; Secure"
        );

        let http_clear = cookie_header(SESSION_COOKIE_HTTP, "", 0, false);
        assert_eq!(
            http_clear,
            "ft_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"
        );
    }

    #[test]
    fn test_group_matches_short_and_qualified_names() {
        assert!(group_matches(
            "fitness_tournament_players",
            "fitness_tournament_players"
        ));
        assert!(group_matches(
            "FITNESS_TOURNAMENT_PLAYERS",
            "fitness_tournament_players"
        ));
        assert!(group_matches(
            "fitness_tournament_players@idm.plamper.org",
            "fitness_tournament_players"
        ));
        // Explicit domain in expected requires full match
        assert!(group_matches(
            "fitness_tournament_players@idm.plamper.org",
            "fitness_tournament_players@idm.plamper.org"
        ));
        assert!(!group_matches(
            "fitness_tournament_players@other.example.org",
            "fitness_tournament_players@idm.plamper.org"
        ));
        // Prefix/substring must not match
        assert!(!group_matches(
            "fitness_tournament_players_extra",
            "fitness_tournament_players"
        ));
    }

    #[test]
    fn test_validate_id_token_claims_variants() {
        let base = sample_claims();
        assert!(validate_id_token_claims(&base, "nonce-abc", "fitness-app", 1_900_000_000).is_ok());

        // Array audience containing client_id
        let mut array_aud = sample_claims();
        array_aud.aud = Some(serde_json::json!(["other", "fitness-app"]));
        assert!(
            validate_id_token_claims(&array_aud, "nonce-abc", "fitness-app", 1_900_000_000).is_ok()
        );

        // Nonce mismatch or missing nonce
        assert_eq!(
            validate_id_token_claims(&base, "wrong-nonce", "fitness-app", 1_900_000_000),
            Err("OIDC nonce mismatch")
        );
        let mut no_nonce = sample_claims();
        no_nonce.nonce = None;
        assert_eq!(
            validate_id_token_claims(&no_nonce, "nonce-abc", "fitness-app", 1_900_000_000),
            Err("OIDC nonce mismatch")
        );

        // Expired token
        assert_eq!(
            validate_id_token_claims(&base, "nonce-abc", "fitness-app", 2_000_000_001),
            Err("Expired id_token")
        );

        // Audience mismatch & invalid aud type
        assert_eq!(
            validate_id_token_claims(&base, "nonce-abc", "different-client", 1_900_000_000),
            Err("OIDC audience mismatch")
        );
        let mut bad_aud = sample_claims();
        bad_aud.aud = Some(serde_json::json!(42));
        assert_eq!(
            validate_id_token_claims(&bad_aud, "nonce-abc", "fitness-app", 1_900_000_000),
            Err("OIDC audience mismatch")
        );
    }

    #[test]
    fn test_wrapped_share_token_roundtrip_and_isolation() {
        let secret = b"super-secret-key";
        let tok = sign_wrapped_share_token(secret, 7, 4).unwrap();
        assert!(tok.starts_with("4."));
        assert_eq!(verify_wrapped_share_token(secret, 7, &tok), Some(4));
        // Wrong edition ID must fail
        assert_eq!(verify_wrapped_share_token(secret, 8, &tok), None);
        // Wrong secret must fail
        assert_eq!(verify_wrapped_share_token(b"other-secret", 7, &tok), None);
        // Tampered athlete ID must fail
        let tampered = tok.replacen("4.", "1.", 1);
        assert_eq!(verify_wrapped_share_token(secret, 7, &tampered), None);
        // Malformed tokens must fail
        assert_eq!(verify_wrapped_share_token(secret, 7, "4"), None);
        assert_eq!(verify_wrapped_share_token(secret, 7, "abc.def"), None);
    }
}

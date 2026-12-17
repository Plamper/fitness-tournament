use crate::auth;
use std::fmt;
use url::Url;
use wasm_bindgen::JsValue;
use worker::{Env, Fetch, Headers, Method, Request, RequestInit};

#[derive(Debug, Clone)]
pub struct KanidmProvisionResult {
    pub username: String,
    pub created_person: bool,
    pub is_mock: bool,
}

#[derive(Debug)]
pub enum KanidmAdminError {
    NotConfigured(String),
    Validation(String),
    ApiError {
        status: u16,
        step: &'static str,
        body: String,
    },
    Worker(worker::Error),
}

impl From<worker::Error> for KanidmAdminError {
    fn from(err: worker::Error) -> Self {
        Self::Worker(err)
    }
}

impl fmt::Display for KanidmAdminError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured(msg) | Self::Validation(msg) => f.write_str(msg),
            Self::ApiError { status, step, body } => {
                let snippet = body.trim();
                let snippet = if snippet.len() > 240 {
                    &snippet[..240]
                } else {
                    snippet
                };
                if snippet.is_empty() {
                    write!(f, "Kanidm API error at {step} (HTTP {status}).")
                } else {
                    write!(f, "Kanidm API error at {step} (HTTP {status}): {snippet}")
                }
            }
            Self::Worker(err) => write!(f, "Kanidm request failed: {err}"),
        }
    }
}

/// Resolve the Kanidm server origin from `KANIDM_BASE_URL` or `KANIDM_ISSUER_URL`.
pub fn resolve_kanidm_base_url(env: &Env) -> Option<String> {
    if let Some(base) = auth::env_str(env, "KANIDM_BASE_URL") {
        let trimmed = base.trim().trim_end_matches('/').to_string();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    let issuer = auth::env_str(env, "KANIDM_ISSUER_URL")?;
    let parsed = Url::parse(issuer.trim()).ok()?;
    let host = parsed.host_str()?;
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}://{}{}", parsed.scheme(), host, port))
}

/// Return whether Kanidm onboarding can execute (real credentials or localhost dev mock).
pub fn is_provisioner_configured(local_dev: bool, env: &Env) -> bool {
    local_dev
        || (resolve_kanidm_base_url(env).is_some()
            && auth::env_str(env, "KANIDM_PROVISIONER_TOKEN").is_some())
}

pub fn validate_email(email: &str) -> bool {
    let trimmed = email.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return false;
    }
    domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

/// Derive a Kanidm-safe lowercase username from explicit input, email local part, or display name.
pub fn derive_kanidm_username(raw_username: &str, email: &str, display_name: &str) -> String {
    let source = if !raw_username.trim().is_empty() {
        raw_username.trim()
    } else if let Some((local, _)) = email.trim().split_once('@') {
        if !local.is_empty() {
            local
        } else {
            display_name.trim()
        }
    } else {
        display_name.trim()
    };

    let mut out = String::with_capacity(source.len());
    let mut prev_underscore = false;
    for ch in source.chars() {
        let lc = ch.to_ascii_lowercase();
        if lc.is_ascii_alphanumeric() || lc == '-' {
            out.push(lc);
            prev_underscore = false;
        } else if (lc == '_' || lc == '.' || lc == '+' || lc.is_whitespace()) && !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }

    let trimmed = out.trim_matches(|c| c == '_' || c == '-');
    trimmed.chars().take(63).collect()
}

pub fn is_valid_username(username: &str) -> bool {
    let len = username.len();
    if !(2..=63).contains(&len) {
        return false;
    }
    let mut chars = username.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn encode_path_segment(segment: &str) -> String {
    url::form_urlencoded::byte_serialize(segment.as_bytes()).collect()
}

async fn send_kanidm_request(
    method: Method,
    url: &str,
    token: &str,
    json_body: Option<String>,
) -> Result<(u16, String), KanidmAdminError> {
    let headers = Headers::new();
    headers.set("Authorization", &format!("Bearer {token}"))?;
    headers.set("Accept", "application/json")?;
    if json_body.is_some() {
        headers.set("Content-Type", "application/json")?;
    }

    let init = RequestInit {
        method,
        headers,
        body: json_body.map(|s| JsValue::from_str(&s)),
        ..Default::default()
    };
    let req = Request::new_with_init(url, &init)?;
    let mut resp = Fetch::Request(req).send().await?;
    let status = resp.status_code();
    let body = resp.text().await.unwrap_or_default();
    Ok((status, body))
}

fn is_duplicate_person_error(status: u16, body: &str) -> bool {
    if status != 409 && status != 400 {
        return false;
    }
    let lower = body.to_ascii_lowercase();
    let mentions_identity = lower.contains("name") || lower.contains("spn");
    let mentions_conflict =
        lower.contains("duplicate") || lower.contains("conflict") || lower.contains("exists");
    mentions_identity && mentions_conflict && !lower.contains("mail")
}

/// Provision a friend in Kanidm 1.12.1 and add them to `fitness_tournament_players`.
///
/// Uses `POST /v1/person` (setting `mail` at creation time under `idm_people_on_boarding`)
/// and `POST /v1/group/{players_group}/_attr/member` (under `entry_managed_by`).
pub async fn provision_player(
    local_dev: bool,
    env: &Env,
    username: &str,
    display_name: &str,
    email: &str,
) -> Result<KanidmProvisionResult, KanidmAdminError> {
    let username = username.trim();
    let display_name = display_name.trim();
    let email = email.trim();

    if !is_valid_username(username) {
        return Err(KanidmAdminError::Validation(
            "Kanidm username must be 2–63 lowercase ASCII characters (a-z, 0-9, _, -) starting with a letter or digit.".into(),
        ));
    }
    if display_name.is_empty() {
        return Err(KanidmAdminError::Validation(
            "Display name is required.".into(),
        ));
    }
    if !validate_email(email) {
        return Err(KanidmAdminError::Validation(
            "Please enter a valid email address.".into(),
        ));
    }

    let token = auth::env_str(env, "KANIDM_PROVISIONER_TOKEN");
    if local_dev && token.is_none() {
        return Ok(KanidmProvisionResult {
            username: username.to_string(),
            created_person: true,
            is_mock: true,
        });
    }

    let base_url = resolve_kanidm_base_url(env).ok_or_else(|| {
        KanidmAdminError::NotConfigured(
            "KANIDM_BASE_URL (or KANIDM_ISSUER_URL) is not configured.".into(),
        )
    })?;
    let token = token.ok_or_else(|| {
        KanidmAdminError::NotConfigured("KANIDM_PROVISIONER_TOKEN secret is not configured.".into())
    })?;
    let players_group = auth::env_str(env, "KANIDM_PLAYERS_GROUP")
        .unwrap_or_else(|| "fitness_tournament_players".into());

    let encoded_user = encode_path_segment(username);
    let encoded_group = encode_path_segment(&players_group);

    // Step A: Check whether person already exists (or is visible) in Kanidm
    let lookup_url = format!("{base_url}/v1/person/{encoded_user}");
    let (lookup_status, lookup_body) =
        send_kanidm_request(Method::Get, &lookup_url, &token, None).await?;
    let mut person_exists = match lookup_status {
        200 => {
            let trimmed = lookup_body.trim();
            trimmed != "null" && trimmed.starts_with('{')
        }
        404 => false,
        status => {
            return Err(KanidmAdminError::ApiError {
                status,
                step: "lookup_person",
                body: lookup_body,
            });
        }
    };

    // Step B: Create person atomically with mail attribute if not found
    let mut created_person = false;
    if !person_exists {
        let create_url = format!("{base_url}/v1/person");
        let payload = serde_json::json!({
            "attrs": {
                "name": [username],
                "displayname": [display_name],
                "mail": [email],
            }
        });
        let (create_status, create_body) =
            send_kanidm_request(Method::Post, &create_url, &token, Some(payload.to_string()))
                .await?;
        match create_status {
            200 | 201 => {
                created_person = true;
            }
            status if is_duplicate_person_error(status, &create_body) => {
                // Account already exists (e.g. hidden from lookup_person); proceed to group add.
                person_exists = true;
                let _ = person_exists;
            }
            status => {
                return Err(KanidmAdminError::ApiError {
                    status,
                    step: "create_person",
                    body: create_body,
                });
            }
        }
    }

    // Step C: Add username to fitness_tournament_players
    let group_url = format!("{base_url}/v1/group/{encoded_group}/_attr/member");
    let group_payload = serde_json::json!([username]).to_string();
    let (group_status, group_body) =
        send_kanidm_request(Method::Post, &group_url, &token, Some(group_payload)).await?;
    if group_status != 200 && group_status != 201 {
        return Err(KanidmAdminError::ApiError {
            status: group_status,
            step: "add_group_member",
            body: group_body,
        });
    }

    Ok(KanidmProvisionResult {
        username: username.to_string(),
        created_person,
        is_mock: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_email() {
        assert!(validate_email("alice@example.com"));
        assert!(validate_email("  alice.smith+fit@sub.example.org  "));
        assert!(!validate_email(""));
        assert!(!validate_email("   "));
        assert!(!validate_email("alice example@example.com"));
        assert!(!validate_email("no-at-symbol.com"));
        assert!(!validate_email("@example.com"));
        assert!(!validate_email("alice@"));
        assert!(!validate_email("alice@a@b.com"));
        assert!(!validate_email("alice@localhost"));
        assert!(!validate_email("alice@.example.com"));
        assert!(!validate_email("alice@example.com."));
    }

    #[test]
    fn test_derive_kanidm_username() {
        // Explicit username has priority
        assert_eq!(
            derive_kanidm_username("  Felix-P.123  ", "other@example.com", "Ignored Name"),
            "felix-p_123"
        );
        // Falls back to email local part when raw username is blank
        assert_eq!(
            derive_kanidm_username("   ", "Anna.Marie+test@example.org", "Anna"),
            "anna_marie_test"
        );
        // Falls back to display name when email has no local part
        assert_eq!(
            derive_kanidm_username("", "@example.org", "  Max   Mustermann! "),
            "max_mustermann"
        );
        // Collapses repeated punctuation/whitespace and trims edge separators
        assert_eq!(
            derive_kanidm_username("--__Alice...Bob__--", "", ""),
            "alice_bob"
        );
        // Truncates to 63 chars
        let long_name = "a".repeat(80);
        assert_eq!(derive_kanidm_username(&long_name, "", "").len(), 63);
    }

    #[test]
    fn test_is_valid_username() {
        assert!(is_valid_username("ab"));
        assert!(is_valid_username("0user_name-1"));
        assert!(is_valid_username(&"a".repeat(63)));

        assert!(!is_valid_username("a"));
        assert!(!is_valid_username(&"a".repeat(64)));
        assert!(!is_valid_username("_leading"));
        assert!(!is_valid_username("-leading"));
        assert!(!is_valid_username("Upper"));
        assert!(!is_valid_username("has space"));
        assert!(!is_valid_username("has.dot"));
        assert!(!is_valid_username("ünicode"));
    }

    #[test]
    fn test_is_duplicate_person_error() {
        assert!(is_duplicate_person_error(
            409,
            r#"{"duplicate": "name already exists"}"#
        ));
        assert!(is_duplicate_person_error(
            400,
            "SPN conflict while creating person"
        ));
        // Mail conflicts must NOT be treated as existing-person conflicts
        assert!(!is_duplicate_person_error(
            409,
            "duplicate mail and name conflict"
        ));
        // Other HTTP status codes ignored
        assert!(!is_duplicate_person_error(500, "duplicate name exists"));
        assert!(!is_duplicate_person_error(404, "name exists"));
    }

    #[test]
    fn test_kanidm_admin_error_display() {
        assert_eq!(
            KanidmAdminError::Validation("bad input".into()).to_string(),
            "bad input"
        );
        assert_eq!(
            KanidmAdminError::ApiError {
                status: 403,
                step: "create_person",
                body: "   ".into(),
            }
            .to_string(),
            "Kanidm API error at create_person (HTTP 403)."
        );
        let long_body = "x".repeat(300);
        let rendered = KanidmAdminError::ApiError {
            status: 500,
            step: "lookup_person",
            body: long_body,
        }
        .to_string();
        assert!(rendered.starts_with("Kanidm API error at lookup_person (HTTP 500): "));
        assert_eq!(
            rendered.len(),
            "Kanidm API error at lookup_person (HTTP 500): ".len() + 240
        );
    }
}

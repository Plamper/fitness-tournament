use crate::auth::env_str;
use crate::db::{fmt_rounded, now_utc_iso, opt_str_js};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Timelike, Utc};
use chrono_tz::Europe::Berlin;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::HashMap;
use url::Url;
use wasm_bindgen::JsValue;
use worker::{D1Database, Env, Result};

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
type HmacSha256 = Hmac<Sha256>;

pub const PUSH_QUEUE_BINDING: &str = "PUSH_QUEUE";
const MAX_QUEUE_BATCH_SIZE: usize = 100;
const OVERTAKE_NOTIFICATION_TTL_SECS: u32 = 3 * 3600;
pub const SNIPER_MAX_GAP_POINTS: f64 = 500.0;
pub const SNIPER_NOTIFICATION_TTL_SECS: u32 = 30 * 60;
pub const PEER_NUDGE_START_HOUR_BERLIN: u32 = 15;
pub const PEER_NUDGE_NOTIFICATION_TTL_SECS: u32 = 4 * 3600;
const SCORE_EPS: f64 = 1e-6;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
const RECORD_SIZE: u32 = 4096;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PushJob {
    pub subscription_id: i64,
    pub athlete_id: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub title: String,
    pub body: String,
    pub url: String,
    pub tag: String,
    pub ttl_secs: u32,
    pub urgency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PushSubscriptionRow {
    pub id: i64,
    pub athlete_id: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

#[derive(Debug, Clone)]
pub struct VapidConfig {
    pub public_key: String,
    #[allow(dead_code)]
    pub private_key: String,
    #[allow(dead_code)]
    pub subject: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    Sent,
    Gone,
    Retry,
    PermanentFailure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationCopy {
    pub title: String,
    pub body: String,
    pub url: String,
    pub tag: String,
    pub urgency: &'static str,
    pub badge: Option<u32>,
}

pub fn load_vapid_config(env: &Env) -> Option<VapidConfig> {
    let public_key = env_str(env, "VAPID_PUBLIC_KEY")?;
    let private_key = env_str(env, "VAPID_PRIVATE_KEY")?;
    let subject = env_str(env, "VAPID_SUBJECT")
        .or_else(|| env_str(env, "SITE_ORIGIN"))
        .unwrap_or_else(|| "https://fitness.plamper.org".to_string());
    if build_vapid_jwk(&public_key, &private_key).is_err() {
        return None;
    }
    Some(VapidConfig {
        public_key,
        private_key,
        subject,
    })
}

pub fn vapid_public_key_if_configured(env: &Env) -> Option<String> {
    load_vapid_config(env).map(|c| c.public_key)
}

pub fn classify_push_status(status: u16) -> DeliveryOutcome {
    match status {
        200..=299 => DeliveryOutcome::Sent,
        404 | 410 => DeliveryOutcome::Gone,
        408 | 425 | 429 | 500..=599 => DeliveryOutcome::Retry,
        _ => DeliveryOutcome::PermanentFailure,
    }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn extract_push_audience(endpoint: &str) -> std::result::Result<String, String> {
    let url = Url::parse(endpoint).map_err(|e| format!("Invalid push endpoint URL: {e}"))?;
    let scheme = url.scheme();
    if scheme != "https" && scheme != "http" {
        return Err(format!("Unsupported push endpoint scheme: {scheme}"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| "Push endpoint missing host".to_string())?;
    match url.port() {
        Some(port) => Ok(format!("{scheme}://{host}:{port}")),
        None => Ok(format!("{scheme}://{host}")),
    }
}

pub fn decode_b64url(input: &str) -> std::result::Result<Vec<u8>, String> {
    let trimmed = input.trim().trim_end_matches('=');
    URL_SAFE_NO_PAD
        .decode(trimmed.as_bytes())
        .map_err(|e| format!("Invalid base64url: {e}"))
}

pub fn build_vapid_jwk(
    pub_b64url: &str,
    priv_b64url: &str,
) -> std::result::Result<serde_json::Value, String> {
    let pub_bytes = decode_b64url(pub_b64url)?;
    if pub_bytes.len() != 65 || pub_bytes[0] != 0x04 {
        return Err(format!(
            "VAPID_PUBLIC_KEY must be a 65-byte uncompressed P-256 point (got {} bytes)",
            pub_bytes.len()
        ));
    }
    let priv_bytes = decode_b64url(priv_b64url)?;
    if priv_bytes.len() != 32 {
        return Err(format!(
            "VAPID_PRIVATE_KEY must be a 32-byte raw P-256 scalar (got {} bytes)",
            priv_bytes.len()
        ));
    }
    let x = URL_SAFE_NO_PAD.encode(&pub_bytes[1..33]);
    let y = URL_SAFE_NO_PAD.encode(&pub_bytes[33..65]);
    let d = URL_SAFE_NO_PAD.encode(&priv_bytes);

    Ok(serde_json::json!({
        "kty": "EC",
        "crv": "P-256",
        "x": x,
        "y": y,
        "d": d,
        "ext": true
    }))
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn build_vapid_signing_input(aud: &str, sub: &str, exp: i64) -> String {
    let header = URL_SAFE_NO_PAD.encode(r#"{"typ":"JWT","alg":"ES256"}"#);
    let claims_json = serde_json::json!({
        "aud": aud,
        "exp": exp,
        "sub": sub,
    })
    .to_string();
    let claims = URL_SAFE_NO_PAD.encode(claims_json.as_bytes());
    format!("{header}.{claims}")
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key size");
    for part in parts {
        mac.update(part);
    }
    let out = mac.finalize().into_bytes();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

/// Derive `(CEK (16B), NONCE (12B))` per RFC 8291 Section 3.3 & 3.4 (`aes128gcm`).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn derive_aes128gcm_keys(
    ecdh_secret: &[u8],
    auth_secret: &[u8],
    ua_public: &[u8],
    as_public: &[u8],
    salt: &[u8; 16],
) -> ([u8; 16], [u8; 12]) {
    // 1. PRK_key = HMAC-SHA-256(auth_secret, ecdh_secret)
    let prk_key = hmac_sha256(auth_secret, &[ecdh_secret]);

    // 2. key_info = "WebPush: info" || 0x00 || ua_public || as_public
    // 3. IKM = HKDF-Expand(PRK_key, key_info, 32) = HMAC-SHA-256(PRK_key, key_info || 0x01)
    let ikm = hmac_sha256(
        &prk_key,
        &[b"WebPush: info\x00", ua_public, as_public, &[0x01]],
    );

    // 4. PRK = HMAC-SHA-256(salt, IKM)
    let prk = hmac_sha256(salt, &[&ikm]);

    // 5. CEK = HMAC-SHA-256(PRK, "Content-Encoding: aes128gcm\0" || 0x01)[..16]
    let cek_full = hmac_sha256(&prk, &[b"Content-Encoding: aes128gcm\x00", &[0x01]]);
    let mut cek = [0u8; 16];
    cek.copy_from_slice(&cek_full[..16]);

    // 6. NONCE = HMAC-SHA-256(PRK, "Content-Encoding: nonce\0" || 0x01)[..12]
    let nonce_full = hmac_sha256(&prk, &[b"Content-Encoding: nonce\x00", &[0x01]]);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&nonce_full[..12]);

    (cek, nonce)
}

/// Format RFC 8188 / RFC 8291 `aes128gcm` HTTP body:
/// `salt (16) || rs (4, u32 BE = 4096) || idlen (1, u8 = 65) || as_public (65) || ciphertext`.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn format_aes128gcm_body(
    salt: &[u8; 16],
    as_public: &[u8],
    ciphertext: &[u8],
) -> std::result::Result<Vec<u8>, String> {
    if as_public.len() != 65 {
        return Err(format!(
            "Ephemeral public key must be 65 bytes (got {})",
            as_public.len()
        ));
    }
    let mut body = Vec::with_capacity(16 + 4 + 1 + 65 + ciphertext.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(as_public.len() as u8);
    body.extend_from_slice(as_public);
    body.extend_from_slice(ciphertext);
    Ok(body)
}

// ---------------------------------------------------------------------------
// Rotating Notification Copy Builders (Deterministic by date + athlete_id)
// ---------------------------------------------------------------------------

fn variant_index(tournament_date: &str, athlete_id: i64, salt: u64, len: usize) -> usize {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ salt;
    for b in tournament_date.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^= (athlete_id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = h.wrapping_mul(0x0100_0000_01b3);
    (h as usize) % len
}

const ACTIVE_STREAK_TEMPLATES: &[(&str, &str)] = &[
    (
        "Protect your {streak}-day streak!",
        "2.5h left until midnight — you're at {pts}/{goal} pts ({rem} to go).",
    ),
    (
        "Streak check: {streak} days on the line",
        "Only {rem} pts left before midnight to lock in day #{next_streak}!",
    ),
    (
        "21:30 bell! Keep the {streak}-day flame lit",
        "You've got {pts} pts so far. Knock out {rem} more before 00:00.",
    ),
    (
        "Don't let a {streak}-day streak slip away",
        "{rem} pts stand between you and day #{next_streak}. Midnight cutoff!",
    ),
    (
        "Late-night reps save streaks",
        "Currently at {pts}/{goal} pts. {rem} pts before midnight keeps your {streak}-day streak alive.",
    ),
    (
        "{rem} pts to save your {streak}-day streak",
        "The daily win is locked, but the streak clock runs until midnight. Go get it!",
    ),
    (
        "Crunch time for your {streak}-day streak",
        "You're {rem} pts shy of {goal}. A few quick sets before midnight and you're golden.",
    ),
    (
        "Keep the {streak}-day fire burning",
        "{pts} pts logged today — {rem} more before 00:00 keeps the streak rolling.",
    ),
    (
        "Final 2.5 hours — {streak} days at stake",
        "Log {rem} more pts before midnight to hit {goal} and extend to {next_streak} days.",
    ),
    (
        "Your {streak}-day streak is calling",
        "Still need {rem} pts (at {pts}/{goal}). Quick set or daily quest before midnight?",
    ),
    (
        "Tick-tock: {streak}-day streak alert",
        "Midnight is 2.5h away! Add {rem} pts to turn {streak} days into {next_streak}.",
    ),
    (
        "Don't break the chain ({streak} days)",
        "You're at {pts}/{goal} pts — just {rem} more before 00:00 keeps it unbroken.",
    ),
];

const FRESH_GOAL_TEMPLATES: &[(&str, &str)] = &[
    (
        "2.5 hours left for today's {goal} pts!",
        "You're at {pts} pts — {rem} more before midnight starts a fresh streak.",
    ),
    (
        "Start a new streak tonight",
        "{rem} pts left before 00:00 to hit today's {goal} pt goal.",
    ),
    (
        "Evening check-in: {rem} pts to go",
        "You've logged {pts}/{goal} pts today. Still plenty of time before midnight!",
    ),
    (
        "Day 1 starts before midnight",
        "Knock out {rem} pts in the next 2.5 hours to lock in today's goal.",
    ),
    (
        "Don't end today on {pts} pts!",
        "Just {rem} pts away from {goal} — finish strong before 00:00.",
    ),
    (
        "21:30 nudge: {goal} pts still in reach",
        "Currently {pts}/{goal} pts. Grab {rem} more before midnight to get on the board!",
    ),
    (
        "Time for a quick evening session?",
        "{rem} pts left for today's goal (now at {pts} pts). Midnight is the deadline.",
    ),
    (
        "Last call for today's streak",
        "Log {rem} more pts before 00:00 to claim your {goal} pt daily goal.",
    ),
    (
        "Light the spark before midnight",
        "At {pts}/{goal} pts — {rem} more kicks off a brand new streak!",
    ),
    (
        "2.5h on the clock!",
        "You need {rem} pts to cross {goal} today. Even a fast set or quest counts!",
    ),
    (
        "Still time to hit {goal} tonight",
        "You're {rem} pts out (at {pts} pts). Squeeze in a quick round before 00:00!",
    ),
    (
        "Midnight goal reminder",
        "{pts}/{goal} pts logged so far — {rem} more gets today's checkmark.",
    ),
];

const WINNER_SOLO_TEMPLATES: &[(&str, &str)] = &[
    (
        "You won today! 👑",
        "You took the 21:30 win with {pts} pts. Nice work!",
    ),
    (
        "Crown secured! 👑",
        "Top of the board at 21:30 with {pts} pts — another win in the books.",
    ),
    (
        "Daily champion! 👑",
        "Nobody caught your {pts} pts by 21:30. Enjoy the W!",
    ),
    (
        "21:30 winner: You! 👑",
        "Locked in today's win with {pts} pts — and your {goal} pt goal is done.",
    ),
    (
        "Victory lap! 👑",
        "You led the pack at 21:30 with {pts} pts. Today's crown is yours!",
    ),
    (
        "Top scorer at 21:30! 👑",
        "{pts} pts was enough to take today's crown. Well earned!",
    ),
];

const WINNER_TIE_TEMPLATES: &[(&str, &str)] = &[
    (
        "You tied for today's win! 👑",
        "Shared the 21:30 crown with {co_winners} at {pts} pts!",
    ),
    (
        "Co-champion at 21:30! 👑",
        "You and {co_winners} deadlocked at {pts} pts — you both take the win!",
    ),
    (
        "Shared crown today! 👑",
        "Neck and neck with {co_winners} at {pts} pts by 21:30. Win locked in!",
    ),
];

const WINNER_SUB_GOAL_TEMPLATES: &[(&str, &str)] = &[
    (
        "You won today — now save your streak! 👑",
        "You took the 21:30 win with {pts} pts! Log {rem} more before midnight to hit {goal}.",
    ),
    (
        "Crown claimed, {rem} pts left for your streak 👑",
        "You led at 21:30 with {pts} pts — finish {rem} more before 00:00 to lock in {goal}.",
    ),
    (
        "21:30 Winner! Finish the job before midnight 👑",
        "Win secured at {pts} pts, still {rem} pts shy of your daily {goal} pt goal.",
    ),
    (
        "You took the W at {pts} pts! 👑",
        "Don't stop now — {rem} more pts before midnight seals your daily streak too.",
    ),
];

fn fill_template(
    tpl: &str,
    pts: &str,
    goal: &str,
    rem: &str,
    streak: i64,
    co_winners: &str,
) -> String {
    tpl.replace("{pts}", pts)
        .replace("{goal}", goal)
        .replace("{rem}", rem)
        .replace("{streak}", &streak.to_string())
        .replace("{next_streak}", &(streak + 1).to_string())
        .replace("{co_winners}", co_winners)
}

const WRAPPED_LAUNCH_TEMPLATES: &[(&str, &str)] = &[(
    "{title} is ready!",
    "Tap to unwrap your tournament highlights, top exercises, streaks & squad awards.",
)];

pub const MAX_NOTIFICATION_VARIANTS: usize = 30;
pub const MAX_NOTIFICATION_TITLE_CHARS: usize = 200;
pub const MAX_NOTIFICATION_BODY_CHARS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotificationKind {
    ActiveStreak,
    FreshGoal,
    WinnerSolo,
    WinnerTie,
    WinnerSubGoal,
    Overtake,
    Sniper,
    PeerNudge,
    WrappedLaunch,
}

impl NotificationKind {
    pub const ALL: &'static [NotificationKind] = &[
        NotificationKind::ActiveStreak,
        NotificationKind::FreshGoal,
        NotificationKind::WinnerSolo,
        NotificationKind::WinnerTie,
        NotificationKind::WinnerSubGoal,
        NotificationKind::Overtake,
        NotificationKind::Sniper,
        NotificationKind::PeerNudge,
        NotificationKind::WrappedLaunch,
    ];

    pub fn key(self) -> &'static str {
        match self {
            NotificationKind::ActiveStreak => "active_streak",
            NotificationKind::FreshGoal => "fresh_goal",
            NotificationKind::WinnerSolo => "winner_solo",
            NotificationKind::WinnerTie => "winner_tie",
            NotificationKind::WinnerSubGoal => "winner_sub_goal",
            NotificationKind::Overtake => "overtake",
            NotificationKind::Sniper => "sniper",
            NotificationKind::PeerNudge => "peer_nudge",
            NotificationKind::WrappedLaunch => "wrapped_launch",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim() {
            "active_streak" => Some(NotificationKind::ActiveStreak),
            "fresh_goal" => Some(NotificationKind::FreshGoal),
            "winner_solo" => Some(NotificationKind::WinnerSolo),
            "winner_tie" => Some(NotificationKind::WinnerTie),
            "winner_sub_goal" => Some(NotificationKind::WinnerSubGoal),
            "overtake" => Some(NotificationKind::Overtake),
            "sniper" => Some(NotificationKind::Sniper),
            "peer_nudge" => Some(NotificationKind::PeerNudge),
            "wrapped_launch" => Some(NotificationKind::WrappedLaunch),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NotificationKind::ActiveStreak => "21:30 Streak Reminder (active streak)",
            NotificationKind::FreshGoal => "21:30 Goal Reminder (0-day streak)",
            NotificationKind::WinnerSolo => "21:30 Solo Winner",
            NotificationKind::WinnerTie => "21:30 Tied Winner",
            NotificationKind::WinnerSubGoal => "21:30 Winner Below Daily Goal",
            NotificationKind::Overtake => "Lead Change / Overtake",
            NotificationKind::Sniper => "21:05 Pre-Cutoff Sniper",
            NotificationKind::PeerNudge => "15:00 Peer Nudge",
            NotificationKind::WrappedLaunch => "Wrapped Launch",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            NotificationKind::ActiveStreak => {
                "Sent at 21:30 to athletes with an active streak who are still below the daily goal."
            }
            NotificationKind::FreshGoal => {
                "Sent at 21:30 to athletes without an active streak who are still below the daily goal."
            }
            NotificationKind::WinnerSolo => {
                "Sent at 21:30 to the sole daily winner when their daily goal is already met."
            }
            NotificationKind::WinnerTie => {
                "Sent at 21:30 to tied co-winners when their daily goal is already met."
            }
            NotificationKind::WinnerSubGoal => {
                "Combined 21:30 notification when the daily winner is still below the daily goal."
            }
            NotificationKind::Overtake => {
                "Sent immediately when another athlete takes sole #1 from the previous leader."
            }
            NotificationKind::Sniper => {
                "Sent at 21:05 to the first two trailing athletes within 500 pts of #1."
            }
            NotificationKind::PeerNudge => {
                "Sent when a teammate who already met their goal nudges an athlete after 15:00."
            }
            NotificationKind::WrappedLaunch => {
                "Sent when a Wrapped edition is published live (and for Wrapped test pushes)."
            }
        }
    }

    pub fn placeholders(self) -> &'static [&'static str] {
        match self {
            NotificationKind::ActiveStreak | NotificationKind::FreshGoal => {
                &["{pts}", "{goal}", "{rem}", "{streak}", "{next_streak}"]
            }
            NotificationKind::WinnerSolo => &["{pts}", "{goal}", "{streak}"],
            NotificationKind::WinnerTie => &["{pts}", "{goal}", "{streak}", "{co_winners}"],
            NotificationKind::WinnerSubGoal => {
                &["{pts}", "{goal}", "{rem}", "{streak}", "{co_winners}"]
            }
            NotificationKind::Overtake => &["{name}", "{their_pts}", "{your_pts}", "{gap}"],
            NotificationKind::Sniper => &["{rank}", "{gap}", "{leader}", "{hint}"],
            NotificationKind::PeerNudge => &["{sender}", "{streak}", "{rem}"],
            NotificationKind::WrappedLaunch => &["{title}"],
        }
    }

    pub fn default_variants(self) -> Vec<NotificationVariant> {
        let pairs = match self {
            NotificationKind::ActiveStreak => ACTIVE_STREAK_TEMPLATES,
            NotificationKind::FreshGoal => FRESH_GOAL_TEMPLATES,
            NotificationKind::WinnerSolo => WINNER_SOLO_TEMPLATES,
            NotificationKind::WinnerTie => WINNER_TIE_TEMPLATES,
            NotificationKind::WinnerSubGoal => WINNER_SUB_GOAL_TEMPLATES,
            NotificationKind::Overtake => OVERTAKE_LEAD_TEMPLATES,
            NotificationKind::Sniper => SNIPER_TEMPLATES,
            NotificationKind::PeerNudge => PEER_NUDGE_TEMPLATES,
            NotificationKind::WrappedLaunch => WRAPPED_LAUNCH_TEMPLATES,
        };
        pairs
            .iter()
            .map(|(title, body)| NotificationVariant {
                title: (*title).to_string(),
                body: (*body).to_string(),
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationVariant {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NotificationTemplateRow {
    pub kind: String,
    pub variants_json: String,
}

#[derive(Debug, Clone, Default)]
pub struct NotificationTemplates {
    overrides: HashMap<NotificationKind, Vec<NotificationVariant>>,
}

impl NotificationTemplates {
    pub fn from_rows(rows: Vec<NotificationTemplateRow>) -> Self {
        let mut overrides = HashMap::new();
        for row in rows {
            let Some(kind) = NotificationKind::from_key(&row.kind) else {
                continue;
            };
            let Ok(parsed) = serde_json::from_str::<Vec<NotificationVariant>>(&row.variants_json)
            else {
                continue;
            };
            let valid: Vec<NotificationVariant> = parsed
                .into_iter()
                .filter_map(|v| {
                    let title = v.title.trim().to_string();
                    let body = v.body.trim().to_string();
                    (!title.is_empty() && !body.is_empty())
                        .then_some(NotificationVariant { title, body })
                })
                .collect();
            if !valid.is_empty() {
                overrides.insert(kind, valid);
            }
        }
        Self { overrides }
    }

    pub fn variants(&self, kind: NotificationKind) -> Vec<NotificationVariant> {
        self.overrides
            .get(&kind)
            .filter(|v| !v.is_empty())
            .cloned()
            .unwrap_or_else(|| kind.default_variants())
    }

    pub fn is_customized(&self, kind: NotificationKind) -> bool {
        self.overrides
            .get(&kind)
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }

    pub fn customized_count(&self) -> usize {
        NotificationKind::ALL
            .iter()
            .filter(|&&k| self.is_customized(k))
            .count()
    }

    pub fn select_variant(
        &self,
        kind: NotificationKind,
        tournament_date: &str,
        athlete_id: i64,
        salt: u64,
    ) -> NotificationVariant {
        let list = self.variants(kind);
        let idx = variant_index(tournament_date, athlete_id, salt, list.len());
        list.into_iter()
            .nth(idx)
            .unwrap_or_else(|| kind.default_variants().remove(0))
    }
}

pub fn format_variants_textarea(variants: &[NotificationVariant]) -> String {
    variants
        .iter()
        .map(|v| format!("{} | {}", v.title, v.body))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_variants_textarea(raw: &str) -> std::result::Result<Vec<NotificationVariant>, String> {
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line_no = idx + 1;
        let Some((raw_title, raw_body)) = trimmed.split_once('|') else {
            return Err(format!(
                "Line {line_no}: expected \"Title | Body\" separated by '|'."
            ));
        };
        let title = raw_title.trim().to_string();
        let body = raw_body.trim().to_string();
        if title.is_empty() {
            return Err(format!("Line {line_no}: title cannot be empty."));
        }
        if body.is_empty() {
            return Err(format!("Line {line_no}: body cannot be empty."));
        }
        if title.chars().count() > MAX_NOTIFICATION_TITLE_CHARS {
            return Err(format!(
                "Line {line_no}: title exceeds {MAX_NOTIFICATION_TITLE_CHARS} characters."
            ));
        }
        if body.chars().count() > MAX_NOTIFICATION_BODY_CHARS {
            return Err(format!(
                "Line {line_no}: body exceeds {MAX_NOTIFICATION_BODY_CHARS} characters."
            ));
        }
        out.push(NotificationVariant { title, body });
    }
    if out.is_empty() {
        return Err("Enter at least one notification line (\"Title | Body\").".to_string());
    }
    if out.len() > MAX_NOTIFICATION_VARIANTS {
        return Err(format!(
            "Too many variants ({}); maximum is {MAX_NOTIFICATION_VARIANTS}.",
            out.len()
        ));
    }
    Ok(out)
}

pub fn build_streak_reminder_copy(
    tournament_date: &str,
    athlete_id: i64,
    points: f64,
    daily_goal: f64,
    current_streak: i64,
    templates: &NotificationTemplates,
) -> NotificationCopy {
    let pts = fmt_rounded(points);
    let goal = fmt_rounded(daily_goal);
    let rem = fmt_rounded((daily_goal - points).max(1.0));
    let variant = if current_streak > 0 {
        templates.select_variant(
            NotificationKind::ActiveStreak,
            tournament_date,
            athlete_id,
            1,
        )
    } else {
        templates.select_variant(NotificationKind::FreshGoal, tournament_date, athlete_id, 2)
    };

    NotificationCopy {
        title: fill_template(&variant.title, &pts, &goal, &rem, current_streak, ""),
        body: fill_template(&variant.body, &pts, &goal, &rem, current_streak, ""),
        url: "/".to_string(),
        tag: format!("ft-streak-{tournament_date}"),
        urgency: "high",
        badge: Some(1),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_winner_copy(
    tournament_date: &str,
    athlete_id: i64,
    points: f64,
    daily_goal: f64,
    current_streak: i64,
    co_winner_names: &[String],
    goal_met: bool,
    templates: &NotificationTemplates,
) -> NotificationCopy {
    let pts = fmt_rounded(points);
    let goal = fmt_rounded(daily_goal);
    let rem = fmt_rounded((daily_goal - points).max(1.0));
    let co_winners = co_winner_names.join(", ");

    let (variant, urgency) = if !goal_met {
        (
            templates.select_variant(
                NotificationKind::WinnerSubGoal,
                tournament_date,
                athlete_id,
                3,
            ),
            "high",
        )
    } else if co_winner_names.is_empty() {
        (
            templates.select_variant(NotificationKind::WinnerSolo, tournament_date, athlete_id, 4),
            "normal",
        )
    } else {
        (
            templates.select_variant(NotificationKind::WinnerTie, tournament_date, athlete_id, 5),
            "normal",
        )
    };

    let mut body = fill_template(
        &variant.body,
        &pts,
        &goal,
        &rem,
        current_streak,
        &co_winners,
    );
    if !goal_met
        && !co_winner_names.is_empty()
        && !templates.is_customized(NotificationKind::WinnerSubGoal)
    {
        body = format!(
            "Tied with {co_winners} at {pts} pts — log {rem} more before midnight to hit {goal}!"
        );
    }

    NotificationCopy {
        title: fill_template(
            &variant.title,
            &pts,
            &goal,
            &rem,
            current_streak,
            &co_winners,
        ),
        body,
        url: "/".to_string(),
        tag: format!("ft-win-{tournament_date}"),
        urgency,
        badge: Some(if goal_met { 0 } else { 1 }),
    }
}

const OVERTAKE_LEAD_TEMPLATES: &[(&str, &str)] = &[
    (
        "{name} just took the lead!",
        "{name} pulled ahead ({their_pts} vs {your_pts} pts) — {gap} more to reclaim #1.",
    ),
    (
        "Lead change: {name} is #1",
        "You slipped behind {name} ({your_pts} vs {their_pts} pts). {gap} pts takes the crown back!",
    ),
    (
        "{name} stole #1 from you!",
        "{their_pts} to {your_pts} pts on today's board. Knock out {gap} pts to retake the lead!",
    ),
    (
        "Crown alert: {name} passed you",
        "You're trailing {name} by {gap} pts to regain #1 ({your_pts} vs {their_pts} pts).",
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub struct OvertakeEvent {
    pub overtaken_athlete_id: i64,
    pub overtaker_points: f64,
    pub overtaken_points: f64,
}

/// Pure detector for lead-stolen events caused by `overtaker_id` gaining points today.
/// Only triggers when `overtaker_id` strictly increases their score and takes sole #1
/// from the previous leader(s), so mid-pack rank passes never spam players.
pub fn detect_overtakes(
    overtaker_id: i64,
    pre_points: &HashMap<i64, f64>,
    post_points: &HashMap<i64, f64>,
) -> Vec<OvertakeEvent> {
    let before_a = pre_points.get(&overtaker_id).copied().unwrap_or(0.0);
    let after_a = post_points.get(&overtaker_id).copied().unwrap_or(0.0);
    if after_a <= before_a + SCORE_EPS {
        return vec![];
    }

    let pre_leader_pts = pre_points.values().copied().fold(0.0_f64, f64::max);
    if pre_leader_pts <= SCORE_EPS {
        return vec![];
    }

    // Require `overtaker_id` to hold sole #1 after this log (ties don't steal the lead).
    let is_sole_leader = post_points
        .iter()
        .all(|(&id, &pts)| id == overtaker_id || after_a > pts + SCORE_EPS);
    if !is_sole_leader {
        return vec![];
    }

    let mut events = Vec::new();
    for (&other_id, &before_b) in pre_points {
        if other_id == overtaker_id || (before_b - pre_leader_pts).abs() >= SCORE_EPS {
            continue;
        }
        let after_b = post_points.get(&other_id).copied().unwrap_or(0.0);
        if after_b <= SCORE_EPS {
            continue;
        }
        events.push(OvertakeEvent {
            overtaken_athlete_id: other_id,
            overtaker_points: after_a,
            overtaken_points: after_b,
        });
    }

    events.sort_by_key(|e| e.overtaken_athlete_id);
    events
}

pub fn build_overtake_copy(
    tournament_date: &str,
    overtaker_name: &str,
    overtaken_id: i64,
    overtaker_points: f64,
    overtaken_points: f64,
    templates: &NotificationTemplates,
) -> NotificationCopy {
    let their_pts = fmt_rounded(overtaker_points);
    let your_pts = fmt_rounded(overtaken_points);
    // Whole points strictly needed to pass the new leader back.
    let gap = fmt_rounded(((overtaker_points - overtaken_points).max(0.0) + 1.0).floor());

    let variant = templates.select_variant(
        NotificationKind::Overtake,
        tournament_date,
        overtaken_id,
        11,
    );

    let fill = |tpl: &str| {
        tpl.replace("{name}", overtaker_name)
            .replace("{their_pts}", &their_pts)
            .replace("{your_pts}", &your_pts)
            .replace("{gap}", &gap)
    };

    NotificationCopy {
        title: fill(&variant.title),
        body: fill(&variant.body),
        url: "/".to_string(),
        tag: format!("ft-overtake-{tournament_date}-{overtaken_id}"),
        urgency: "normal",
        badge: None,
    }
}

pub fn build_wrapped_launch_copy(
    title: &str,
    slug: &str,
    is_test: bool,
    templates: &NotificationTemplates,
) -> NotificationCopy {
    let prefix = if is_test { "[Test] " } else { "" };
    let variant = templates
        .variants(NotificationKind::WrappedLaunch)
        .into_iter()
        .next()
        .unwrap_or_else(|| NotificationKind::WrappedLaunch.default_variants().remove(0));
    let rendered_title = variant.title.replace("{title}", title);
    let rendered_body = variant.body.replace("{title}", title);
    NotificationCopy {
        title: format!("{prefix}{rendered_title}"),
        body: rendered_body,
        url: format!("/wrapped/{slug}"),
        tag: format!("ft-wrapped-{slug}"),
        urgency: "normal",
        badge: None,
    }
}

const SNIPER_TEMPLATES: &[(&str, &str)] = &[
    (
        "25 min to snatch #1!",
        "You're #{rank}, only {gap} pts behind {leader}{hint}. Win locks at 21:30.",
    ),
    (
        "Final sprint: {gap} pts to #1",
        "You're in #{rank} behind {leader}{hint}. 21:30 cutoff is right around the corner.",
    ),
    (
        "Crown in reach before 21:30!",
        "{leader} leads you by {gap} pts (#{rank}){hint}. Go take it!",
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub struct SniperTarget {
    pub athlete_id: i64,
    pub rank: usize,
    pub your_points: f64,
    pub leader_points: f64,
    pub gap_points: f64,
}

/// Pure detector for ranks #2 and #3 trailing #1 by at most `max_gap` points.
pub fn detect_sniper_targets(points_by_id: &HashMap<i64, f64>, max_gap: f64) -> Vec<SniperTarget> {
    let mut ranked: Vec<(i64, f64)> = points_by_id
        .iter()
        .filter_map(|(&id, &pts)| (pts > SCORE_EPS).then_some((id, pts)))
        .collect();
    if ranked.len() < 2 {
        return vec![];
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let leader_points = ranked[0].1;
    let mut targets = Vec::new();
    for (idx, (athlete_id, your_points)) in ranked.iter().enumerate() {
        let gap_points = leader_points - *your_points;
        if gap_points <= SCORE_EPS {
            continue;
        }
        if gap_points <= max_gap + SCORE_EPS {
            targets.push(SniperTarget {
                athlete_id: *athlete_id,
                rank: idx + 1,
                your_points: *your_points,
                leader_points,
                gap_points,
            });
            if targets.len() >= 2 {
                break;
            }
        }
    }
    targets
}

pub fn build_sniper_copy(
    tournament_date: &str,
    target: &SniperTarget,
    leader_name: &str,
    goal_met: bool,
    rep_hint: Option<(&str, u32)>,
    templates: &NotificationTemplates,
) -> NotificationCopy {
    let gap = fmt_rounded(target.gap_points.max(1.0));
    let hint = match rep_hint {
        Some((ex, reps)) if reps > 0 => format!(" (~{reps} {ex})"),
        _ => String::new(),
    };
    let variant = templates.select_variant(
        NotificationKind::Sniper,
        tournament_date,
        target.athlete_id,
        17,
    );
    let fill = |tpl: &str| {
        tpl.replace("{rank}", &target.rank.to_string())
            .replace("{gap}", &gap)
            .replace("{leader}", leader_name)
            .replace("{hint}", &hint)
    };
    NotificationCopy {
        title: fill(&variant.title),
        body: fill(&variant.body),
        url: "/".to_string(),
        tag: format!("ft-sniper-{tournament_date}-{}", target.athlete_id),
        urgency: "high",
        badge: Some(if goal_met { 0 } else { 1 }),
    }
}

pub fn is_peer_nudge_window(now_utc: DateTime<Utc>) -> bool {
    now_utc.with_timezone(&Berlin).hour() >= PEER_NUDGE_START_HOUR_BERLIN
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerNudgeState {
    Hidden,
    Ready,
    AlreadyNudged,
}

#[allow(clippy::too_many_arguments)]
pub fn compute_peer_nudge_state(
    is_today: bool,
    is_window: bool,
    sender_id: Option<i64>,
    sender_goal_met: bool,
    target_id: i64,
    target_goal_met: bool,
    target_streak: i64,
    target_has_push: bool,
    already_nudged: bool,
) -> PeerNudgeState {
    if !is_today
        || !is_window
        || target_goal_met
        || target_streak <= 0
        || sender_id == Some(target_id)
    {
        return PeerNudgeState::Hidden;
    }
    if already_nudged {
        return PeerNudgeState::AlreadyNudged;
    }
    if sender_id.is_some() && sender_goal_met && target_has_push {
        PeerNudgeState::Ready
    } else {
        PeerNudgeState::Hidden
    }
}

const PEER_NUDGE_TEMPLATES: &[(&str, &str)] = &[
    (
        "{sender} nudged you!",
        "Your {streak}-day streak needs {rem} more pts before midnight.",
    ),
    (
        "Poke from {sender}: save your streak",
        "Don't break a {streak}-day run — {rem} pts to go today.",
    ),
    (
        "{sender} is calling you out",
        "{rem} pts left before 00:00 to keep your {streak}-day streak alive.",
    ),
];

pub fn build_peer_nudge_copy(
    tournament_date: &str,
    sender_name: &str,
    target_id: i64,
    target_points: f64,
    daily_goal: f64,
    target_streak: i64,
    templates: &NotificationTemplates,
) -> NotificationCopy {
    let rem = fmt_rounded((daily_goal - target_points).max(1.0));
    let variant =
        templates.select_variant(NotificationKind::PeerNudge, tournament_date, target_id, 29);
    let fill = |tpl: &str| {
        tpl.replace("{sender}", sender_name)
            .replace("{streak}", &target_streak.to_string())
            .replace("{rem}", &rem)
    };
    NotificationCopy {
        title: fill(&variant.title),
        body: fill(&variant.body),
        url: "/".to_string(),
        tag: format!("ft-nudge-{tournament_date}-{target_id}"),
        urgency: "high",
        badge: Some(1),
    }
}

// ---------------------------------------------------------------------------
// D1 Template & Subscription Helpers
// ---------------------------------------------------------------------------

pub async fn load_notification_templates(db: &D1Database) -> Result<NotificationTemplates> {
    let rows = db
        .prepare("SELECT kind, variants_json FROM push_notification_templates")
        .all()
        .await?
        .results::<NotificationTemplateRow>()?;
    Ok(NotificationTemplates::from_rows(rows))
}

pub async fn load_notification_template_for_kind(
    db: &D1Database,
    kind: NotificationKind,
) -> Result<NotificationTemplates> {
    let rows = db
        .prepare(
            "SELECT kind, variants_json FROM push_notification_templates WHERE kind = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_str(kind.key())])?
        .all()
        .await?
        .results::<NotificationTemplateRow>()?;
    Ok(NotificationTemplates::from_rows(rows))
}

pub async fn save_notification_template(
    db: &D1Database,
    kind: NotificationKind,
    variants: &[NotificationVariant],
    updated_at: &str,
) -> Result<()> {
    let json =
        serde_json::to_string(variants).map_err(|e| worker::Error::RustError(e.to_string()))?;
    db.prepare(
        "INSERT INTO push_notification_templates (kind, variants_json, updated_at) \
         VALUES (?1, ?2, ?3) \
         ON CONFLICT(kind) DO UPDATE SET \
           variants_json = excluded.variants_json, \
           updated_at = excluded.updated_at",
    )
    .bind(&[
        JsValue::from_str(kind.key()),
        JsValue::from_str(&json),
        JsValue::from_str(updated_at),
    ])?
    .run()
    .await?;
    Ok(())
}

pub async fn reset_notification_template(db: &D1Database, kind: NotificationKind) -> Result<()> {
    db.prepare("DELETE FROM push_notification_templates WHERE kind = ?1")
        .bind(&[JsValue::from_str(kind.key())])?
        .run()
        .await?;
    Ok(())
}

pub async fn list_subscriptions_for_athletes(
    db: &D1Database,
    athlete_ids: &[i64],
) -> Result<Vec<PushSubscriptionRow>> {
    if athlete_ids.is_empty() {
        return Ok(vec![]);
    }
    let placeholders: Vec<String> = (1..=athlete_ids.len()).map(|i| format!("?{i}")).collect();
    let sql = format!(
        "SELECT id, athlete_id, endpoint, p256dh, auth FROM push_subscriptions \
         WHERE athlete_id IN ({}) ORDER BY id ASC",
        placeholders.join(", ")
    );
    let params: Vec<JsValue> = athlete_ids
        .iter()
        .map(|&id| JsValue::from_f64(id as f64))
        .collect();
    db.prepare(&sql)
        .bind(&params)?
        .all()
        .await?
        .results::<PushSubscriptionRow>()
}

/// Detect leaderboard overtakes for `tournament_date` (today) and enqueue Web Push
/// notifications to overtaken athletes, skipping when VAPID isn't configured, no overtakes
/// occurred, or the 21:30 daily win is already settled.
pub async fn maybe_enqueue_overtake_pushes(
    env: &Env,
    db: &D1Database,
    tournament_date: &str,
    overtaker_id: i64,
    overtaker_name: &str,
    pre_points: &HashMap<i64, f64>,
    post_points: &HashMap<i64, f64>,
) -> Result<usize> {
    if load_vapid_config(env).is_none() {
        return Ok(0);
    }

    let events = detect_overtakes(overtaker_id, pre_points, post_points);
    if events.is_empty() {
        return Ok(0);
    }

    // Don't send overtake alerts after the 21:30 daily win is already locked in.
    #[derive(Deserialize)]
    struct WinSettledRow {
        win_processed_at: Option<String>,
    }
    let win_settled = db
        .prepare("SELECT win_processed_at FROM daily_rollovers WHERE tournament_date = ?1 LIMIT 1")
        .bind(&[JsValue::from_str(tournament_date)])?
        .all()
        .await?
        .results::<WinSettledRow>()?
        .into_iter()
        .next()
        .and_then(|r| r.win_processed_at)
        .is_some();
    if win_settled {
        return Ok(0);
    }

    let overtaken_ids: Vec<i64> = events.iter().map(|e| e.overtaken_athlete_id).collect();
    let subs = list_subscriptions_for_athletes(db, &overtaken_ids).await?;
    if subs.is_empty() {
        return Ok(0);
    }

    let templates = load_notification_template_for_kind(db, NotificationKind::Overtake)
        .await
        .unwrap_or_default();
    let copy_by_aid: HashMap<i64, NotificationCopy> = events
        .into_iter()
        .map(|ev| {
            let copy = build_overtake_copy(
                tournament_date,
                overtaker_name,
                ev.overtaken_athlete_id,
                ev.overtaker_points,
                ev.overtaken_points,
                &templates,
            );
            (ev.overtaken_athlete_id, copy)
        })
        .collect();

    let jobs: Vec<PushJob> = subs
        .into_iter()
        .filter_map(|sub| {
            let copy = copy_by_aid.get(&sub.athlete_id)?;
            Some(PushJob {
                subscription_id: sub.id,
                athlete_id: sub.athlete_id,
                endpoint: sub.endpoint,
                p256dh: sub.p256dh,
                auth: sub.auth,
                title: copy.title.clone(),
                body: copy.body.clone(),
                url: copy.url.clone(),
                tag: copy.tag.clone(),
                ttl_secs: OVERTAKE_NOTIFICATION_TTL_SECS,
                urgency: copy.urgency.to_string(),
                badge: copy.badge,
            })
        })
        .collect();

    enqueue_push_jobs(env, jobs).await
}

pub async fn list_subscriptions_for_athlete(
    db: &D1Database,
    athlete_id: i64,
) -> Result<Vec<PushSubscriptionRow>> {
    db.prepare(
        "SELECT id, athlete_id, endpoint, p256dh, auth FROM push_subscriptions WHERE athlete_id = ?1 ORDER BY id ASC",
    )
    .bind(&[JsValue::from_f64(athlete_id as f64)])?
    .all()
    .await?
    .results::<PushSubscriptionRow>()
}

pub async fn upsert_subscription(
    db: &D1Database,
    athlete_id: i64,
    endpoint: &str,
    p256dh: &str,
    auth: &str,
    user_agent: Option<&str>,
) -> Result<()> {
    let now = now_utc_iso();
    db.prepare(
        "INSERT INTO push_subscriptions (athlete_id, endpoint, p256dh, auth, user_agent, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6) \
         ON CONFLICT(endpoint) DO UPDATE SET \
           athlete_id = excluded.athlete_id, \
           p256dh = excluded.p256dh, \
           auth = excluded.auth, \
           user_agent = excluded.user_agent, \
           updated_at = excluded.updated_at",
    )
    .bind(&[
        JsValue::from_f64(athlete_id as f64),
        JsValue::from_str(endpoint),
        JsValue::from_str(p256dh),
        JsValue::from_str(auth),
        opt_str_js(user_agent),
        JsValue::from_str(&now),
    ])?
    .run()
    .await?;
    Ok(())
}

pub async fn delete_subscription_for_athlete(
    db: &D1Database,
    athlete_id: i64,
    endpoint: &str,
) -> Result<()> {
    db.prepare("DELETE FROM push_subscriptions WHERE athlete_id = ?1 AND endpoint = ?2")
        .bind(&[
            JsValue::from_f64(athlete_id as f64),
            JsValue::from_str(endpoint),
        ])?
        .run()
        .await?;
    Ok(())
}

pub async fn delete_subscription_by_endpoint(db: &D1Database, endpoint: &str) -> Result<()> {
    db.prepare("DELETE FROM push_subscriptions WHERE endpoint = ?1")
        .bind(&[JsValue::from_str(endpoint)])?
        .run()
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Queue Producer Helper
// ---------------------------------------------------------------------------

pub async fn enqueue_push_jobs(env: &Env, jobs: Vec<PushJob>) -> Result<usize> {
    if jobs.is_empty() {
        return Ok(0);
    }
    let queue = env.queue(PUSH_QUEUE_BINDING)?;
    let total = jobs.len();
    for chunk in jobs.chunks(MAX_QUEUE_BATCH_SIZE) {
        let msgs: Vec<_> = chunk
            .iter()
            .cloned()
            .map(|j| worker::MessageBuilder::new(j).build())
            .collect();
        queue
            .send_batch(worker::BatchMessageBuilder::new().messages(msgs).build())
            .await?;
    }
    Ok(total)
}

// ---------------------------------------------------------------------------
// Native WebCrypto Web Push Delivery (wasm32)
// ---------------------------------------------------------------------------

#[cfg(target_arch = "wasm32")]
mod webcrypto {
    use super::*;
    use chrono::Utc;
    use js_sys::{Array, Object, Reflect, Uint8Array};
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{Crypto, CryptoKey, SubtleCrypto};
    use worker::{Fetch, Headers, Method, Request, RequestInit};

    fn js_err(context: &str, err: JsValue) -> worker::Error {
        worker::Error::RustError(format!("{context}: {err:?}"))
    }

    fn subtle_crypto() -> Result<SubtleCrypto> {
        let global = js_sys::global();
        let crypto_val = Reflect::get(&global, &JsValue::from_str("crypto"))
            .map_err(|e| js_err("globalThis.crypto lookup failed", e))?;
        let crypto: Crypto = crypto_val
            .dyn_into()
            .map_err(|e| js_err("globalThis.crypto is not a Crypto instance", e))?;
        Ok(crypto.subtle())
    }

    fn js_obj(pairs: &[(&str, JsValue)]) -> Result<Object> {
        let obj = Object::new();
        for (k, v) in pairs {
            Reflect::set(&obj, &JsValue::from_str(k), v)
                .map_err(|e| js_err("Reflect::set failed", e))?;
        }
        Ok(obj)
    }

    fn usages_array(usages: &[&str]) -> Array {
        let arr = Array::new();
        for u in usages {
            arr.push(&JsValue::from_str(u));
        }
        arr
    }

    async fn sign_vapid_jwt(
        subtle: &SubtleCrypto,
        vapid: &VapidConfig,
        audience: &str,
    ) -> Result<String> {
        let jwk_json = build_vapid_jwk(&vapid.public_key, &vapid.private_key)
            .map_err(worker::Error::RustError)?;
        let jwk_str = jwk_json.to_string();
        let jwk_js =
            js_sys::JSON::parse(&jwk_str).map_err(|e| js_err("Failed to parse VAPID JWK", e))?;
        let jwk_obj: Object = jwk_js
            .dyn_into()
            .map_err(|e| js_err("VAPID JWK is not an Object", e))?;

        let import_alg = js_obj(&[
            ("name", JsValue::from_str("ECDSA")),
            ("namedCurve", JsValue::from_str("P-256")),
        ])?;
        let key_val = JsFuture::from(
            subtle
                .import_key_with_object(
                    "jwk",
                    &jwk_obj,
                    &import_alg,
                    false,
                    &usages_array(&["sign"]),
                )
                .map_err(|e| js_err("subtle.importKey(VAPID) failed", e))?,
        )
        .await
        .map_err(|e| js_err("subtle.importKey(VAPID) rejected", e))?;
        let signing_key: CryptoKey = key_val
            .dyn_into()
            .map_err(|e| js_err("VAPID key cast failed", e))?;

        let exp = Utc::now().timestamp() + 12 * 3600;
        let signing_input = build_vapid_signing_input(audience, &vapid.subject, exp);
        let input_bytes = signing_input.as_bytes();

        let sign_alg = js_obj(&[
            ("name", JsValue::from_str("ECDSA")),
            ("hash", JsValue::from_str("SHA-256")),
        ])?;
        let sig_buf = JsFuture::from(
            subtle
                .sign_with_object_and_u8_array(&sign_alg, &signing_key, input_bytes)
                .map_err(|e| js_err("subtle.sign(VAPID) failed", e))?,
        )
        .await
        .map_err(|e| js_err("subtle.sign(VAPID) rejected", e))?;

        let sig_bytes = Uint8Array::new(&sig_buf).to_vec();
        let sig_b64 = URL_SAFE_NO_PAD.encode(&sig_bytes);
        Ok(format!("{signing_input}.{sig_b64}"))
    }

    async fn encrypt_aes128gcm(
        subtle: &SubtleCrypto,
        p256dh_b64: &str,
        auth_b64: &str,
        plaintext: &[u8],
    ) -> Result<Vec<u8>> {
        let ua_public = decode_b64url(p256dh_b64).map_err(worker::Error::RustError)?;
        if ua_public.len() != 65 || ua_public[0] != 0x04 {
            return Err(worker::Error::RustError(
                "Subscriber p256dh must be a 65-byte uncompressed P-256 point".into(),
            ));
        }
        let auth_secret = decode_b64url(auth_b64).map_err(worker::Error::RustError)?;
        if auth_secret.len() != 16 {
            return Err(worker::Error::RustError(
                "Subscriber auth secret must be 16 bytes".into(),
            ));
        }

        // 1. Ephemeral P-256 ECDH keypair
        let ecdh_gen_alg = js_obj(&[
            ("name", JsValue::from_str("ECDH")),
            ("namedCurve", JsValue::from_str("P-256")),
        ])?;
        let pair_val = JsFuture::from(
            subtle
                .generate_key_with_object(&ecdh_gen_alg, true, &usages_array(&["deriveBits"]))
                .map_err(|e| js_err("subtle.generateKey(ECDH) failed", e))?,
        )
        .await
        .map_err(|e| js_err("subtle.generateKey(ECDH) rejected", e))?;

        let as_pub_key: CryptoKey = Reflect::get(&pair_val, &JsValue::from_str("publicKey"))
            .map_err(|e| js_err("keyPair.publicKey missing", e))?
            .dyn_into()
            .map_err(|e| js_err("keyPair.publicKey cast failed", e))?;
        let as_priv_key: CryptoKey = Reflect::get(&pair_val, &JsValue::from_str("privateKey"))
            .map_err(|e| js_err("keyPair.privateKey missing", e))?
            .dyn_into()
            .map_err(|e| js_err("keyPair.privateKey cast failed", e))?;

        // 2. Export ephemeral public key (raw 65 bytes)
        let as_pub_buf = JsFuture::from(
            subtle
                .export_key("raw", &as_pub_key)
                .map_err(|e| js_err("subtle.exportKey(raw) failed", e))?,
        )
        .await
        .map_err(|e| js_err("subtle.exportKey(raw) rejected", e))?;
        let as_public = Uint8Array::new(&as_pub_buf).to_vec();

        // 3. Import subscriber's p256dh public key
        let ua_u8 = Uint8Array::from(ua_public.as_slice());
        let ua_key_val = JsFuture::from(
            subtle
                .import_key_with_object(
                    "raw",
                    &ua_u8.into(),
                    &ecdh_gen_alg,
                    false,
                    &usages_array(&[]),
                )
                .map_err(|e| js_err("subtle.importKey(ua_public) failed", e))?,
        )
        .await
        .map_err(|e| js_err("subtle.importKey(ua_public) rejected", e))?;
        let ua_pub_key: CryptoKey = ua_key_val
            .dyn_into()
            .map_err(|e| js_err("ua_public CryptoKey cast failed", e))?;

        // 4. ECDH shared secret (256 bits)
        let derive_alg = js_obj(&[
            ("name", JsValue::from_str("ECDH")),
            ("public", ua_pub_key.into()),
        ])?;
        let secret_buf = JsFuture::from(
            subtle
                .derive_bits_with_object(&derive_alg, &as_priv_key, 256)
                .map_err(|e| js_err("subtle.deriveBits(ECDH) failed", e))?,
        )
        .await
        .map_err(|e| js_err("subtle.deriveBits(ECDH) rejected", e))?;
        let ecdh_secret = Uint8Array::new(&secret_buf).to_vec();

        // 5. Random 16-byte salt + pure-Rust RFC 8291 HKDF derivation
        let mut salt = [0u8; 16];
        getrandom::getrandom(&mut salt)
            .map_err(|e| worker::Error::RustError(format!("getrandom failed: {e}")))?;
        let (cek, nonce) =
            derive_aes128gcm_keys(&ecdh_secret, &auth_secret, &ua_public, &as_public, &salt);

        // 6. AES-128-GCM encrypt (plaintext || 0x02 final-record delimiter)
        let cek_u8 = Uint8Array::from(cek.as_slice());
        let aes_import_alg = js_obj(&[("name", JsValue::from_str("AES-GCM"))])?;
        let cek_key_val = JsFuture::from(
            subtle
                .import_key_with_object(
                    "raw",
                    &cek_u8.into(),
                    &aes_import_alg,
                    false,
                    &usages_array(&["encrypt"]),
                )
                .map_err(|e| js_err("subtle.importKey(AES-GCM) failed", e))?,
        )
        .await
        .map_err(|e| js_err("subtle.importKey(AES-GCM) rejected", e))?;
        let cek_key: CryptoKey = cek_key_val
            .dyn_into()
            .map_err(|e| js_err("AES-GCM CryptoKey cast failed", e))?;

        let nonce_u8 = Uint8Array::from(nonce.as_slice());
        let aes_enc_alg = js_obj(&[
            ("name", JsValue::from_str("AES-GCM")),
            ("iv", nonce_u8.into()),
            ("tagLength", JsValue::from_f64(128.0)),
        ])?;
        let mut padded = Vec::with_capacity(plaintext.len() + 1);
        padded.extend_from_slice(plaintext);
        padded.push(0x02);

        let ct_buf = JsFuture::from(
            subtle
                .encrypt_with_object_and_u8_array(&aes_enc_alg, &cek_key, &padded)
                .map_err(|e| js_err("subtle.encrypt(AES-GCM) failed", e))?,
        )
        .await
        .map_err(|e| js_err("subtle.encrypt(AES-GCM) rejected", e))?;
        let ciphertext = Uint8Array::new(&ct_buf).to_vec();

        format_aes128gcm_body(&salt, &as_public, &ciphertext).map_err(worker::Error::RustError)
    }

    pub async fn send_web_push(vapid: &VapidConfig, job: &PushJob) -> Result<u16> {
        let subtle = subtle_crypto()?;
        let audience = extract_push_audience(&job.endpoint).map_err(worker::Error::RustError)?;
        let jwt = sign_vapid_jwt(&subtle, vapid, &audience).await?;

        let mut payload = serde_json::json!({
            "title": job.title,
            "body": job.body,
            "url": job.url,
            "tag": job.tag,
        });
        if let Some(badge) = job.badge {
            payload["badge"] = serde_json::json!(badge);
        }
        let payload_json = payload.to_string();

        let encrypted =
            encrypt_aes128gcm(&subtle, &job.p256dh, &job.auth, payload_json.as_bytes()).await?;

        let headers = Headers::new();
        headers.set(
            "Authorization",
            &format!("vapid t={jwt}, k={}", vapid.public_key),
        )?;
        headers.set("Content-Encoding", "aes128gcm")?;
        headers.set("Content-Type", "application/octet-stream")?;
        headers.set("TTL", &job.ttl_secs.to_string())?;
        headers.set("Urgency", &job.urgency)?;

        let body_u8 = Uint8Array::from(encrypted.as_slice());
        let mut init = RequestInit::new();
        init.with_method(Method::Post)
            .with_headers(headers)
            .with_body(Some(body_u8.into()));

        let req = Request::new_with_init(&job.endpoint, &init)?;
        let resp = Fetch::Request(req).send().await?;
        Ok(resp.status_code())
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod webcrypto {
    use super::*;

    pub async fn send_web_push(_vapid: &VapidConfig, _job: &PushJob) -> Result<u16> {
        Err(worker::Error::RustError(
            "Web Push delivery requires wasm32 WebCrypto runtime".into(),
        ))
    }
}

pub async fn deliver_push_job(env: &Env, db: &D1Database, job: &PushJob) -> DeliveryOutcome {
    let Some(vapid) = load_vapid_config(env) else {
        worker::console_error!(
            "Skipping push job for athlete {} — VAPID secrets not configured",
            job.athlete_id
        );
        return DeliveryOutcome::PermanentFailure;
    };

    match webcrypto::send_web_push(&vapid, job).await {
        Ok(status) => {
            let outcome = classify_push_status(status);
            match outcome {
                DeliveryOutcome::Sent => {
                    worker::console_log!(
                        "Push delivered (status {}) to athlete {} (sub #{})",
                        status,
                        job.athlete_id,
                        job.subscription_id
                    );
                }
                DeliveryOutcome::Gone => {
                    worker::console_log!(
                        "Push subscription #{} expired (status {}), deleting from D1",
                        job.subscription_id,
                        status
                    );
                    if let Err(err) = delete_subscription_by_endpoint(db, &job.endpoint).await {
                        worker::console_error!("Failed to delete expired push sub: {:?}", err);
                    }
                }
                DeliveryOutcome::Retry => {
                    worker::console_error!(
                        "Transient push error (status {}) for sub #{}; will retry",
                        status,
                        job.subscription_id
                    );
                }
                DeliveryOutcome::PermanentFailure => {
                    worker::console_error!(
                        "Permanent push error (status {}) for sub #{}; dropping",
                        status,
                        job.subscription_id
                    );
                }
            }
            outcome
        }
        Err(err) => {
            worker::console_error!(
                "Push network/crypto error for sub #{}: {:?}",
                job.subscription_id,
                err
            );
            DeliveryOutcome::Retry
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rfc8291_section5_key_derivation_vector() {
        // Official RFC 8291 Section 5 test vector ("When I grow up, I want to be a watermelon")
        let ua_public = decode_b64url(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        )
        .unwrap();
        let as_public = decode_b64url(
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        )
        .unwrap();
        let auth_secret = decode_b64url("BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        let ecdh_secret = decode_b64url("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs").unwrap();
        let salt_vec = decode_b64url("DGv6ra1nlYgDCS1FRnbzlw").unwrap();
        let salt: [u8; 16] = salt_vec.try_into().unwrap();

        let (cek, nonce) =
            derive_aes128gcm_keys(&ecdh_secret, &auth_secret, &ua_public, &as_public, &salt);

        assert_eq!(URL_SAFE_NO_PAD.encode(cek), "oIhVW04MRdy2XN9CiKLxTg");
        assert_eq!(URL_SAFE_NO_PAD.encode(nonce), "4h_95klXJ5E_qnoN");
    }

    #[test]
    fn test_format_aes128gcm_body_header() {
        let salt = [0xAAu8; 16];
        let mut as_pub = [0x11u8; 65];
        as_pub[0] = 0x04;
        let ct = [0xDE, 0xAD, 0xBE, 0xEF];

        let body = format_aes128gcm_body(&salt, &as_pub, &ct).unwrap();
        assert_eq!(body.len(), 16 + 4 + 1 + 65 + 4);
        assert_eq!(&body[0..16], &salt);
        assert_eq!(&body[16..20], &4096u32.to_be_bytes());
        assert_eq!(body[20], 65);
        assert_eq!(&body[21..86], &as_pub);
        assert_eq!(&body[86..90], &ct);
    }

    #[test]
    fn test_vapid_audience_and_jwk() {
        assert_eq!(
            extract_push_audience("https://fcm.googleapis.com/fcm/send/abc123").unwrap(),
            "https://fcm.googleapis.com"
        );
        assert_eq!(
            extract_push_audience("https://web.push.apple.com/QBS12345").unwrap(),
            "https://web.push.apple.com"
        );
        assert_eq!(
            extract_push_audience("https://updates.push.services.mozilla.com:4443/wpush/v2/xyz")
                .unwrap(),
            "https://updates.push.services.mozilla.com:4443"
        );
        assert!(extract_push_audience("ftp://invalid.example").is_err());

        let mut pub_raw = [0x22u8; 65];
        pub_raw[0] = 0x04;
        let priv_raw = [0x33u8; 32];
        let jwk = build_vapid_jwk(
            &URL_SAFE_NO_PAD.encode(pub_raw),
            &URL_SAFE_NO_PAD.encode(priv_raw),
        )
        .unwrap();
        assert_eq!(jwk["kty"], "EC");
        assert_eq!(jwk["crv"], "P-256");
        assert_eq!(jwk["x"], URL_SAFE_NO_PAD.encode(&pub_raw[1..33]));
        assert_eq!(jwk["y"], URL_SAFE_NO_PAD.encode(&pub_raw[33..65]));
        assert_eq!(jwk["d"], URL_SAFE_NO_PAD.encode(priv_raw));

        // Invalid lengths rejected
        assert!(build_vapid_jwk("AAAA", &URL_SAFE_NO_PAD.encode(priv_raw)).is_err());
        assert!(build_vapid_jwk(&URL_SAFE_NO_PAD.encode(pub_raw), "AAAA").is_err());

        let signing = build_vapid_signing_input(
            "https://fcm.googleapis.com",
            "mailto:admin@plamper.org",
            1_800_000_000,
        );
        let parts: Vec<&str> = signing.split('.').collect();
        assert_eq!(parts.len(), 2);
        let header: serde_json::Value =
            serde_json::from_slice(&decode_b64url(parts[0]).unwrap()).unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&decode_b64url(parts[1]).unwrap()).unwrap();
        assert_eq!(header["alg"], "ES256");
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["sub"], "mailto:admin@plamper.org");
        assert_eq!(claims["exp"], 1_800_000_000);
    }

    #[test]
    fn test_classify_push_status() {
        assert_eq!(classify_push_status(201), DeliveryOutcome::Sent);
        assert_eq!(classify_push_status(200), DeliveryOutcome::Sent);
        assert_eq!(classify_push_status(404), DeliveryOutcome::Gone);
        assert_eq!(classify_push_status(410), DeliveryOutcome::Gone);
        assert_eq!(classify_push_status(429), DeliveryOutcome::Retry);
        assert_eq!(classify_push_status(500), DeliveryOutcome::Retry);
        assert_eq!(classify_push_status(503), DeliveryOutcome::Retry);
        assert_eq!(classify_push_status(400), DeliveryOutcome::PermanentFailure);
        assert_eq!(classify_push_status(403), DeliveryOutcome::PermanentFailure);
    }

    #[test]
    fn test_rotating_notification_copy_varies_across_dates() {
        let templates = NotificationTemplates::default();
        let mut seen_titles = std::collections::HashSet::new();
        for day in 1..=20 {
            let date = format!("2026-12-{day:02}");
            let copy = build_streak_reminder_copy(&date, 1, 220.0, 500.0, 5, &templates);
            assert!(copy.body.contains("280") || copy.title.contains("280"));
            assert!(copy.body.contains('5') || copy.title.contains('5'));
            seen_titles.insert(copy.title);
        }
        assert!(
            seen_titles.len() >= 5,
            "Expected varied reminder titles across 20 days, got {}",
            seen_titles.len()
        );

        let sub_win = build_winner_copy("2026-12-17", 2, 320.0, 500.0, 3, &[], false, &templates);
        assert!(
            sub_win.title.contains("320") || sub_win.body.contains("320"),
            "Expected points in combined win notification: {sub_win:?}"
        );
        assert!(
            sub_win.title.contains("180") || sub_win.body.contains("180"),
            "Expected remaining points in combined win notification: {sub_win:?}"
        );
        assert_eq!(sub_win.urgency, "high");

        let tie_win = build_winner_copy(
            "2026-12-17",
            2,
            640.0,
            500.0,
            3,
            &["Oliver".to_string()],
            true,
            &templates,
        );
        assert!(tie_win.body.contains("Oliver"));
        assert!(tie_win.body.contains("640"));

        let live_wrapped =
            build_wrapped_launch_copy("2026 Wrapped", "2026-wrapped", false, &templates);
        assert_eq!(live_wrapped.title, "2026 Wrapped is ready!");
        assert_eq!(live_wrapped.url, "/wrapped/2026-wrapped");

        let test_wrapped =
            build_wrapped_launch_copy("2026 Wrapped", "test-2026-wrapped", true, &templates);
        assert!(test_wrapped.title.starts_with("[Test] "));
        assert_eq!(test_wrapped.url, "/wrapped/test-2026-wrapped");
    }

    #[test]
    fn test_detect_overtakes() {
        let mut pre = HashMap::new();
        pre.insert(1, 300.0);
        pre.insert(2, 450.0);
        pre.insert(3, 600.0);
        pre.insert(4, 0.0);

        // Passing #2 (450) for rank #2 while #3 (600) still leads does NOT notify.
        let mut mid_pass = pre.clone();
        mid_pass.insert(1, 500.0);
        assert!(detect_overtakes(1, &pre, &mid_pass).is_empty());

        // Athlete 1 jumps from 300 -> 650, stealing #1: only former leader #3 is notified.
        let mut post = pre.clone();
        post.insert(1, 650.0);

        let events = detect_overtakes(1, &pre, &post);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].overtaken_athlete_id, 3);
        assert_eq!(events[0].overtaker_points, 650.0);
        assert_eq!(events[0].overtaken_points, 600.0);

        // Subsequent set while already sole leader (650 -> 700) does not re-trigger.
        let mut post2 = post.clone();
        post2.insert(1, 700.0);
        assert!(detect_overtakes(1, &post, &post2).is_empty());

        // Tying #1 (300 -> 600) does not count as stealing the lead.
        let mut tied = pre.clone();
        tied.insert(1, 600.0);
        assert!(detect_overtakes(1, &pre, &tied).is_empty());

        // Breaking a tie for #1 (600 -> 610) notifies former co-leader #3.
        let mut broke_tie = tied.clone();
        broke_tie.insert(1, 610.0);
        let tie_events = detect_overtakes(1, &tied, &broke_tie);
        assert_eq!(tie_events.len(), 1);
        assert_eq!(tie_events[0].overtaken_athlete_id, 3);

        // Stealing #1 from two tied co-leaders notifies both.
        let mut co_lead_pre = HashMap::new();
        co_lead_pre.insert(1, 200.0);
        co_lead_pre.insert(2, 500.0);
        co_lead_pre.insert(3, 500.0);
        let mut co_lead_post = co_lead_pre.clone();
        co_lead_post.insert(1, 550.0);
        let co_events = detect_overtakes(1, &co_lead_pre, &co_lead_post);
        assert_eq!(co_events.len(), 2);
        assert_eq!(co_events[0].overtaken_athlete_id, 2);
        assert_eq!(co_events[1].overtaken_athlete_id, 3);

        // First score of the day with everyone else at 0 produces no notification.
        let empty = HashMap::new();
        let mut solo = HashMap::new();
        solo.insert(1, 120.0);
        assert!(detect_overtakes(1, &empty, &solo).is_empty());

        // No gain produces no overtake even if the leader's points shifted down.
        let mut dropped = pre.clone();
        dropped.insert(3, 200.0);
        assert!(detect_overtakes(1, &pre, &dropped).is_empty());
    }

    #[test]
    fn test_build_overtake_copy() {
        let templates = NotificationTemplates::default();
        let lead = build_overtake_copy("2026-12-19", "Felix", 3, 650.2, 600.0, &templates);
        assert!(lead.title.contains("Felix"));
        assert!(lead.body.contains("650"));
        assert!(lead.body.contains("600"));
        assert!(lead.body.contains("51"));
        assert_eq!(lead.url, "/");
        assert_eq!(lead.tag, "ft-overtake-2026-12-19-3");
        assert_eq!(lead.urgency, "normal");
        assert_eq!(lead.badge, None);
    }

    #[test]
    fn test_notification_badge_policy_and_push_job_compat() {
        let templates = NotificationTemplates::default();
        let streak = build_streak_reminder_copy("2026-12-21", 1, 200.0, 500.0, 4, &templates);
        assert_eq!(streak.badge, Some(1));

        let win_sub_goal =
            build_winner_copy("2026-12-21", 1, 350.0, 500.0, 4, &[], false, &templates);
        assert_eq!(win_sub_goal.badge, Some(1));

        let win_done = build_winner_copy("2026-12-21", 1, 600.0, 500.0, 4, &[], true, &templates);
        assert_eq!(win_done.badge, Some(0));

        let wrapped = build_wrapped_launch_copy("2026 Wrapped", "2026-wrapped", false, &templates);
        assert_eq!(wrapped.badge, None);

        // Older in-flight queue jobs without `badge` must still deserialize cleanly.
        let legacy_json = r#"{
            "subscription_id": 1,
            "athlete_id": 2,
            "endpoint": "https://push.example/sub",
            "p256dh": "abc",
            "auth": "def",
            "title": "Hi",
            "body": "Body",
            "url": "/",
            "tag": "ft-legacy",
            "ttl_secs": 300,
            "urgency": "normal"
        }"#;
        let parsed: PushJob = serde_json::from_str(legacy_json).expect("legacy PushJob");
        assert_eq!(parsed.badge, None);
    }

    #[test]
    fn test_detect_sniper_targets() {
        assert!(detect_sniper_targets(&HashMap::new(), SNIPER_MAX_GAP_POINTS).is_empty());

        let mut pts = HashMap::new();
        pts.insert(1, 1000.0);
        assert!(detect_sniper_targets(&pts, SNIPER_MAX_GAP_POINTS).is_empty());

        pts.insert(2, 750.0); // rank 2, gap 250 -> included
        pts.insert(3, 500.0); // rank 3, gap 500 -> included (boundary)
        pts.insert(4, 499.0); // rank 4 -> excluded
        let targets = detect_sniper_targets(&pts, SNIPER_MAX_GAP_POINTS);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].athlete_id, 2);
        assert_eq!(targets[0].rank, 2);
        assert!((targets[0].gap_points - 250.0).abs() < 1e-6);
        assert_eq!(targets[1].athlete_id, 3);
        assert_eq!(targets[1].rank, 3);
        assert!((targets[1].gap_points - 500.0).abs() < 1e-6);

        // Over 500 gap excluded
        pts.insert(3, 499.0);
        let targets_narrow = detect_sniper_targets(&pts, SNIPER_MAX_GAP_POINTS);
        assert_eq!(targets_narrow.len(), 1);
        assert_eq!(targets_narrow[0].athlete_id, 2);

        // Tied at #1 is not trailing #1
        pts.insert(2, 1000.0);
        assert!(detect_sniper_targets(&pts, SNIPER_MAX_GAP_POINTS).is_empty());

        // 3-way tie at #1 still selects the first trailing contender with 1-based rank.
        let mut tied_top = HashMap::new();
        tied_top.insert(1, 1000.0);
        tied_top.insert(2, 1000.0);
        tied_top.insert(3, 1000.0);
        tied_top.insert(4, 950.0);
        let tied_targets = detect_sniper_targets(&tied_top, SNIPER_MAX_GAP_POINTS);
        assert_eq!(tied_targets.len(), 1);
        assert_eq!(tied_targets[0].athlete_id, 4);
        assert_eq!(tied_targets[0].rank, 4);
        assert!((tied_targets[0].gap_points - 50.0).abs() < 1e-6);
    }

    #[test]
    fn test_build_sniper_copy() {
        let templates = NotificationTemplates::default();
        let target = SniperTarget {
            athlete_id: 2,
            rank: 2,
            your_points: 750.0,
            leader_points: 1000.0,
            gap_points: 250.0,
        };
        let copy_hint = build_sniper_copy(
            "2026-12-21",
            &target,
            "Felix",
            false,
            Some(("Pull-ups", 18)),
            &templates,
        );
        assert!(copy_hint.body.contains("Felix"));
        assert!(copy_hint.body.contains("250"));
        assert!(!copy_hint.body.contains("251"));
        assert!(copy_hint.body.contains("#2"));
        assert!(copy_hint.body.contains("~18 Pull-ups"));
        assert_eq!(copy_hint.urgency, "high");
        assert_eq!(copy_hint.badge, Some(1));

        let copy_done = build_sniper_copy("2026-12-21", &target, "Felix", true, None, &templates);
        assert!(!copy_done.body.contains("(~"));
        assert_eq!(copy_done.badge, Some(0));
    }

    #[test]
    fn test_is_peer_nudge_window_cet_and_cest() {
        let dt = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        // CET (UTC+1): 15:00 Berlin = 14:00 UTC
        assert!(!is_peer_nudge_window(dt("2026-12-21T13:59:59Z")));
        assert!(is_peer_nudge_window(dt("2026-12-21T14:00:00Z")));
        // CEST (UTC+2): 15:00 Berlin = 13:00 UTC
        assert!(!is_peer_nudge_window(dt("2026-07-15T12:59:59Z")));
        assert!(is_peer_nudge_window(dt("2026-07-15T13:00:00Z")));
    }

    #[test]
    fn test_compute_peer_nudge_state_matrix() {
        assert_eq!(
            compute_peer_nudge_state(true, true, Some(1), true, 2, false, 5, true, false),
            PeerNudgeState::Ready
        );
        assert_eq!(
            compute_peer_nudge_state(true, true, Some(1), true, 2, false, 5, true, true),
            PeerNudgeState::AlreadyNudged
        );
        assert_eq!(
            compute_peer_nudge_state(false, true, Some(1), true, 2, false, 5, true, false),
            PeerNudgeState::Hidden
        );
        assert_eq!(
            compute_peer_nudge_state(true, false, Some(1), true, 2, false, 5, true, false),
            PeerNudgeState::Hidden
        );
        assert_eq!(
            compute_peer_nudge_state(true, true, Some(2), true, 2, false, 5, true, false),
            PeerNudgeState::Hidden
        );
        assert_eq!(
            compute_peer_nudge_state(true, true, Some(1), false, 2, false, 5, true, false),
            PeerNudgeState::Hidden
        );
        assert_eq!(
            compute_peer_nudge_state(true, true, Some(1), true, 2, true, 5, true, false),
            PeerNudgeState::Hidden
        );
        assert_eq!(
            compute_peer_nudge_state(true, true, Some(1), true, 2, false, 0, true, false),
            PeerNudgeState::Hidden
        );
        assert_eq!(
            compute_peer_nudge_state(true, true, Some(1), true, 2, false, 5, false, false),
            PeerNudgeState::Hidden
        );
    }

    #[test]
    fn test_build_peer_nudge_copy() {
        let templates = NotificationTemplates::default();
        let copy = build_peer_nudge_copy("2026-12-21", "Felix", 2, 180.0, 500.0, 7, &templates);
        assert!(copy.title.contains("Felix") || copy.body.contains("Felix"));
        assert!(copy.body.contains("320"));
        assert!(copy.body.contains('7'));
        assert_eq!(copy.tag, "ft-nudge-2026-12-21-2");
        assert_eq!(copy.urgency, "high");
        assert_eq!(copy.badge, Some(1));
    }

    #[test]
    fn test_notification_template_textarea_parse_and_format() {
        let raw = "\n  First title | First body with | pipe  \n\nSecond | Body 2\n";
        let parsed = parse_variants_textarea(raw).expect("valid textarea");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].title, "First title");
        assert_eq!(parsed[0].body, "First body with | pipe");
        let roundtrip = format_variants_textarea(&parsed);
        assert_eq!(parse_variants_textarea(&roundtrip).unwrap(), parsed);

        assert!(parse_variants_textarea("   \n\n").is_err());
        assert!(parse_variants_textarea("Missing delimiter").is_err());
        assert!(parse_variants_textarea(" | Empty title").is_err());
        assert!(parse_variants_textarea("Empty body |   ").is_err());

        let long_title = format!("{} | Body", "a".repeat(MAX_NOTIFICATION_TITLE_CHARS + 1));
        assert!(parse_variants_textarea(&long_title).is_err());
        let long_body = format!("Title | {}", "b".repeat(MAX_NOTIFICATION_BODY_CHARS + 1));
        assert!(parse_variants_textarea(&long_body).is_err());

        let too_many = (0..=MAX_NOTIFICATION_VARIANTS)
            .map(|i| format!("T{i} | B{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(parse_variants_textarea(&too_many).is_err());
    }

    #[test]
    fn test_custom_notification_templates_override_all_kinds() {
        let mk_row = |kind: NotificationKind, title: &str, body: &str| NotificationTemplateRow {
            kind: kind.key().to_string(),
            variants_json: serde_json::to_string(&vec![NotificationVariant {
                title: title.to_string(),
                body: body.to_string(),
            }])
            .unwrap(),
        };
        let mut rows = vec![
            NotificationTemplateRow {
                kind: "unknown_kind".to_string(),
                variants_json: "[]".to_string(),
            },
            NotificationTemplateRow {
                kind: "sniper".to_string(),
                variants_json: "not json".to_string(),
            },
            NotificationTemplateRow {
                kind: "peer_nudge".to_string(),
                variants_json: r#"[{"title":"  ","body":"blank"}]"#.to_string(),
            },
            mk_row(
                NotificationKind::ActiveStreak,
                "AS {streak}->{next_streak}",
                "{pts}/{goal} ({rem})",
            ),
            mk_row(NotificationKind::FreshGoal, "FG {goal}", "{rem} left"),
            mk_row(NotificationKind::WinnerSolo, "WS {pts}", "goal {goal}"),
            mk_row(NotificationKind::WinnerTie, "WT {co_winners}", "{pts}"),
            mk_row(
                NotificationKind::WinnerSubGoal,
                "WSG {co_winners}",
                "{pts} / {rem} / {goal}",
            ),
            mk_row(
                NotificationKind::Overtake,
                "OT {name}",
                "{their_pts}-{your_pts}={gap}",
            ),
            mk_row(
                NotificationKind::WrappedLaunch,
                "WRAP {title}",
                "Open {title}",
            ),
        ];
        let templates = NotificationTemplates::from_rows(rows.clone());
        assert_eq!(templates.customized_count(), 7);
        assert!(!templates.is_customized(NotificationKind::Sniper));
        assert!(!templates.is_customized(NotificationKind::PeerNudge));

        assert_eq!(
            build_streak_reminder_copy("2026-12-22", 1, 200.0, 500.0, 5, &templates).title,
            "AS 5->6"
        );
        assert_eq!(
            build_streak_reminder_copy("2026-12-22", 1, 200.0, 500.0, 0, &templates).title,
            "FG 500"
        );
        assert_eq!(
            build_winner_copy("2026-12-22", 1, 600.0, 500.0, 5, &[], true, &templates).title,
            "WS 600"
        );
        assert_eq!(
            build_winner_copy(
                "2026-12-22",
                1,
                600.0,
                500.0,
                5,
                &["Oliver".to_string()],
                true,
                &templates
            )
            .title,
            "WT Oliver"
        );
        let sub_tie = build_winner_copy(
            "2026-12-22",
            1,
            300.0,
            500.0,
            5,
            &["Oliver".to_string()],
            false,
            &templates,
        );
        assert_eq!(sub_tie.title, "WSG Oliver");
        assert_eq!(sub_tie.body, "300 / 200 / 500");

        let overtake = build_overtake_copy("2026-12-22", "Felix", 1, 650.0, 600.0, &templates);
        assert_eq!(overtake.title, "OT Felix");
        assert_eq!(overtake.body, "650-600=51");

        let wrapped = build_wrapped_launch_copy("2026 Wrapped", "2026-wrapped", true, &templates);
        assert_eq!(wrapped.title, "[Test] WRAP 2026 Wrapped");
        assert_eq!(wrapped.body, "Open 2026 Wrapped");

        rows.push(mk_row(
            NotificationKind::Sniper,
            "SN #{rank}",
            "{leader} +{gap}{hint}",
        ));
        rows.push(mk_row(
            NotificationKind::PeerNudge,
            "PN {sender}",
            "{streak}d {rem}",
        ));
        let all_templates = NotificationTemplates::from_rows(rows);
        assert_eq!(all_templates.customized_count(), 9);
        let target = SniperTarget {
            athlete_id: 2,
            rank: 2,
            your_points: 750.0,
            leader_points: 1000.0,
            gap_points: 250.0,
        };
        let sniper = build_sniper_copy(
            "2026-12-22",
            &target,
            "Felix",
            false,
            Some(("Pull-ups", 10)),
            &all_templates,
        );
        assert_eq!(sniper.title, "SN #2");
        assert_eq!(sniper.body, "Felix +250 (~10 Pull-ups)");
        let nudge =
            build_peer_nudge_copy("2026-12-22", "Felix", 2, 180.0, 500.0, 7, &all_templates);
        assert_eq!(nudge.title, "PN Felix");
        assert_eq!(nudge.body, "7d 320");
    }
}

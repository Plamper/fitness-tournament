use crate::auth::AuthUser;
use crate::db::{
    compute_day_points_by_athlete, get_athlete_maxes, get_logs_for_date, list_athletes,
    load_scoring_config, now_utc_iso, today_berlin, StreakEntry,
};
use crate::push::{
    build_peer_nudge_copy, decode_b64url, delete_subscription_for_athlete, enqueue_push_jobs,
    is_peer_nudge_window, list_subscriptions_for_athlete, list_subscriptions_for_athletes,
    load_notification_template_for_kind, load_vapid_config, upsert_subscription,
    vapid_public_key_if_configured, NotificationKind, PeerNudgeState, PushJob,
    PEER_NUDGE_NOTIFICATION_TTL_SECS,
};
use crate::routes::render_html;
use askama::Template;
use chrono::Utc;
use serde::Deserialize;
use url::Url;
use wasm_bindgen::JsValue;
use worker::{D1Database, Env, Headers, Request, Response, Result};

#[derive(Template)]
#[template(path = "partials/streak_chip.html")]
struct StreakChipPartial {
    s: StreakEntry,
}

#[derive(Debug, Deserialize)]
struct SubscribeKeys {
    p256dh: String,
    auth: String,
}

#[derive(Debug, Deserialize)]
struct SubscribePayload {
    endpoint: String,
    keys: SubscribeKeys,
}

#[derive(Debug, Deserialize)]
struct UnsubscribePayload {
    endpoint: String,
}

fn json_response(value: &serde_json::Value, status: u16) -> Result<Response> {
    let headers = Headers::new();
    headers.set("Content-Type", "application/json; charset=utf-8")?;
    headers.set("Cache-Control", "no-store")?;
    Ok(Response::from_json(value)?
        .with_headers(headers)
        .with_status(status))
}

fn validate_subscription(payload: &SubscribePayload) -> std::result::Result<(), String> {
    let endpoint = payload.endpoint.trim();
    let url = Url::parse(endpoint).map_err(|_| "Invalid push endpoint URL".to_string())?;
    if url.scheme() != "https" {
        return Err("Push endpoint must use https://".to_string());
    }
    if url.host_str().is_none() {
        return Err("Push endpoint missing host".to_string());
    }
    let p256dh = decode_b64url(&payload.keys.p256dh)
        .map_err(|_| "Invalid p256dh key encoding".to_string())?;
    if p256dh.len() != 65 || p256dh[0] != 0x04 {
        return Err("p256dh must be a 65-byte uncompressed P-256 public key".to_string());
    }
    let auth = decode_b64url(&payload.keys.auth)
        .map_err(|_| "Invalid auth secret encoding".to_string())?;
    if auth.len() != 16 {
        return Err("auth secret must be 16 bytes".to_string());
    }
    Ok(())
}

pub async fn get_push_config(env: &Env, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let public_key = vapid_public_key_if_configured(env);
    let configured = public_key.is_some();
    let linked = user.athlete.is_some();
    let device_count = if let Some(ath) = user.athlete.as_ref() {
        list_subscriptions_for_athlete(db, ath.id)
            .await
            .map(|v| v.len())
            .unwrap_or(0)
    } else {
        0
    };

    json_response(
        &serde_json::json!({
            "configured": configured,
            "linked": linked,
            "public_key": public_key,
            "device_count": device_count,
        }),
        200,
    )
}

pub async fn post_subscribe(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let Some(athlete) = user.athlete.as_ref() else {
        return json_response(
            &serde_json::json!({
                "ok": false,
                "error": "Your account is not linked to an athlete profile yet."
            }),
            403,
        );
    };

    let ua = req
        .headers()
        .get("user-agent")
        .ok()
        .flatten()
        .map(|s| s.chars().take(180).collect::<String>());
    let body = req.text().await?;
    let payload: SubscribePayload = match serde_json::from_str(&body) {
        Ok(p) => p,
        Err(_) => {
            return json_response(
                &serde_json::json!({ "ok": false, "error": "Invalid JSON subscription payload." }),
                400,
            );
        }
    };

    if let Err(msg) = validate_subscription(&payload) {
        return json_response(&serde_json::json!({ "ok": false, "error": msg }), 400);
    }

    upsert_subscription(
        db,
        athlete.id,
        payload.endpoint.trim(),
        payload.keys.p256dh.trim(),
        payload.keys.auth.trim(),
        ua.as_deref(),
    )
    .await?;

    let device_count = list_subscriptions_for_athlete(db, athlete.id)
        .await
        .map(|v| v.len())
        .unwrap_or(1);

    json_response(
        &serde_json::json!({ "ok": true, "device_count": device_count }),
        200,
    )
}

pub async fn post_unsubscribe(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let Some(athlete) = user.athlete.as_ref() else {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Profile not linked." }),
            403,
        );
    };

    let body = req.text().await?;
    let payload: UnsubscribePayload = match serde_json::from_str(&body) {
        Ok(p) => p,
        Err(_) => {
            return json_response(
                &serde_json::json!({ "ok": false, "error": "Invalid JSON payload." }),
                400,
            );
        }
    };

    let endpoint = payload.endpoint.trim();
    if endpoint.is_empty() {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Missing endpoint." }),
            400,
        );
    }

    delete_subscription_for_athlete(db, athlete.id, endpoint).await?;

    let device_count = list_subscriptions_for_athlete(db, athlete.id)
        .await
        .map(|v| v.len())
        .unwrap_or(0);

    json_response(
        &serde_json::json!({ "ok": true, "device_count": device_count }),
        200,
    )
}

pub async fn post_peer_nudge(
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
    target_id_str: &str,
) -> Result<Response> {
    let Some(sender) = user.athlete.as_ref() else {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Profile not linked." }),
            403,
        );
    };
    if !is_peer_nudge_window(Utc::now()) {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Peer nudges open at 15:00 Europe/Berlin." }),
            400,
        );
    }
    let Ok(target_id) = target_id_str.parse::<i64>() else {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Invalid athlete ID." }),
            400,
        );
    };
    if target_id == sender.id {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Cannot nudge yourself." }),
            400,
        );
    }

    let scoring = load_scoring_config(db).await?;
    let active_athletes = list_athletes(db, true).await?;
    let Some(target) = active_athletes.iter().find(|a| a.id == target_id) else {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Athlete not found." }),
            404,
        );
    };

    let today = today_berlin();
    let maxes = get_athlete_maxes(db, &active_athletes, &scoring).await?;
    let logs = get_logs_for_date(db, &today).await?;
    let pts_by_id = compute_day_points_by_athlete(&logs, &maxes, &scoring);
    let daily_goal = scoring.settings.daily_goal_points;
    let sender_pts = pts_by_id.get(&sender.id).copied().unwrap_or(0.0);
    let target_pts = pts_by_id.get(&target.id).copied().unwrap_or(0.0);

    if sender_pts < daily_goal {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Hit today's daily goal first to nudge teammates." }),
            403,
        );
    }
    if target_pts >= daily_goal || target.current_streak <= 0 {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "This athlete is not eligible for a nudge." }),
            400,
        );
    }
    if load_vapid_config(env).is_none() {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Push notifications are not configured." }),
            400,
        );
    }
    let subs = list_subscriptions_for_athletes(db, &[target.id]).await?;
    if subs.is_empty() {
        return json_response(
            &serde_json::json!({ "ok": false, "error": "Athlete has no push subscriptions." }),
            400,
        );
    }

    #[derive(Deserialize)]
    struct ClaimedRow {
        #[allow(dead_code)]
        target_athlete_id: i64,
    }
    let now_iso = now_utc_iso();
    let claimed = db
        .prepare(
            "INSERT OR IGNORE INTO daily_nudges (tournament_date, target_athlete_id, sender_athlete_id, sent_at) \
             VALUES (?1, ?2, ?3, ?4) RETURNING target_athlete_id",
        )
        .bind(&[
            JsValue::from_str(&today),
            JsValue::from_f64(target.id as f64),
            JsValue::from_f64(sender.id as f64),
            JsValue::from_str(&now_iso),
        ])?
        .all()
        .await?
        .results::<ClaimedRow>()?;

    if !claimed.is_empty() {
        let templates = load_notification_template_for_kind(db, NotificationKind::PeerNudge)
            .await
            .unwrap_or_default();
        let copy = build_peer_nudge_copy(
            &today,
            &sender.display_name,
            target.id,
            target_pts,
            daily_goal,
            target.current_streak,
            &templates,
        );
        let jobs: Vec<PushJob> = subs
            .into_iter()
            .map(|sub| PushJob {
                subscription_id: sub.id,
                athlete_id: sub.athlete_id,
                endpoint: sub.endpoint,
                p256dh: sub.p256dh,
                auth: sub.auth,
                title: copy.title.clone(),
                body: copy.body.clone(),
                url: copy.url.clone(),
                tag: copy.tag.clone(),
                ttl_secs: PEER_NUDGE_NOTIFICATION_TTL_SECS,
                urgency: copy.urgency.to_string(),
                badge: copy.badge,
            })
            .collect();
        if let Err(err) = enqueue_push_jobs(env, jobs).await {
            worker::console_error!("Failed to enqueue peer nudge push: {:?}", err);
        }
    }

    let tpl = StreakChipPartial {
        s: StreakEntry {
            athlete_id: target.id,
            display_name: target.display_name.clone(),
            goal_met: false,
            live_streak: target.current_streak,
            nudge_state: PeerNudgeState::AlreadyNudged,
        },
    };
    render_html(&tpl, 200)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;

    #[test]
    fn test_validate_subscription_payload() {
        let mut p256dh = [0x11u8; 65];
        p256dh[0] = 0x04;
        let auth = [0x22u8; 16];

        let valid = SubscribePayload {
            endpoint: "https://fcm.googleapis.com/fcm/send/abc".into(),
            keys: SubscribeKeys {
                p256dh: URL_SAFE_NO_PAD.encode(p256dh),
                auth: URL_SAFE_NO_PAD.encode(auth),
            },
        };
        assert!(validate_subscription(&valid).is_ok());

        let bad_scheme = SubscribePayload {
            endpoint: "http://example.com/push".into(),
            keys: SubscribeKeys {
                p256dh: URL_SAFE_NO_PAD.encode(p256dh),
                auth: URL_SAFE_NO_PAD.encode(auth),
            },
        };
        assert!(validate_subscription(&bad_scheme).is_err());

        let bad_auth = SubscribePayload {
            endpoint: "https://fcm.googleapis.com/fcm/send/abc".into(),
            keys: SubscribeKeys {
                p256dh: URL_SAFE_NO_PAD.encode(p256dh),
                auth: URL_SAFE_NO_PAD.encode([0u8; 8]),
            },
        };
        assert!(validate_subscription(&bad_auth).is_err());
    }
}

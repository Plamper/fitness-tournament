use crate::auth::AuthUser;
use crate::push::{
    decode_b64url, delete_subscription_for_athlete, list_subscriptions_for_athlete,
    upsert_subscription, vapid_public_key_if_configured,
};
use serde::Deserialize;
use url::Url;
use worker::{D1Database, Env, Headers, Request, Response, Result};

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

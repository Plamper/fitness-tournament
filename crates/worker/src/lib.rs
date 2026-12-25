mod auth;
mod charts;
mod cron;
mod db;
mod history;
mod kanidm_admin;
mod push;
mod routes;
mod wrapped;

use crate::auth::{
    handle_dev_login, handle_logout, handle_oidc_callback, handle_oidc_login, is_local_dev,
    resolve_session_user, unauthenticated_response,
};
use crate::db::list_athletes;
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use url::Url;
use worker::{
    event, Context, Env, Headers, MessageBatch, MessageExt, Method, Request, Response, Result,
    ScheduleContext, ScheduledEvent,
};

#[derive(Template)]
#[template(path = "login.html")]
struct LoginTemplate {
    nav: NavContext,
    is_dev_mode: bool,
    athletes: Vec<db::AthleteRow>,
    error_msg: Option<String>,
}

fn is_public_asset(path: &str) -> bool {
    path.starts_with("/assets/css/")
        || path.starts_with("/assets/icons/")
        || path == "/assets/js/htmx.min.js"
        || path == "/assets/js/ui.js"
        || path == "/assets/js/wrapped.js"
        || path == "/manifest.webmanifest"
        || path == "/sw.js"
        || path == "/offline.html"
        || path == "/favicon.ico"
        || path == "/apple-touch-icon.png"
}

async fn serve_public_asset(req: Request, env: &Env, path: &str) -> Result<Response> {
    let is_head = req.method() == Method::Head;
    let mut resp = env.assets("ASSETS")?.fetch_request(req).await?;
    if resp.status_code() != 200 {
        return Ok(resp);
    }

    if path == "/sw.js" || path == "/manifest.webmanifest" {
        let headers = Headers::new();
        if path == "/sw.js" {
            headers.set("Content-Type", "application/javascript; charset=utf-8")?;
            headers.set("Cache-Control", "no-cache")?;
            headers.set("Service-Worker-Allowed", "/")?;
        } else {
            headers.set("Content-Type", "application/manifest+json; charset=utf-8")?;
            headers.set("Cache-Control", "public, max-age=3600")?;
        }
        if is_head {
            return Ok(Response::empty()?.with_headers(headers).with_status(200));
        }
        let body = resp.bytes().await?;
        return Ok(Response::from_bytes(body)?
            .with_headers(headers)
            .with_status(200));
    }

    Ok(resp)
}

async fn handle_request(req: Request, env: Env) -> Result<Response> {
    let path = req.path();

    // 1. Public static assets (CSS, JS, icons, PWA manifest, service worker, offline fallback)
    if is_public_asset(&path) {
        return serve_public_asset(req, &env, &path).await;
    }

    // 2. Auth endpoints (always accessible)
    let db = env.d1("DB")?;
    match (req.method(), path.as_str()) {
        (Method::Get, "/auth/login") => return handle_oidc_login(req, env).await,
        (Method::Get, "/auth/callback") => return handle_oidc_callback(req, env, &db).await,
        (Method::Post, "/auth/logout") => return handle_logout(req, &db).await,
        (Method::Post, "/auth/dev-login") => return handle_dev_login(req, env, &db).await,
        (Method::Get, "/login") => {
            if let Some(user) = resolve_session_user(&req, &env, &db).await? {
                if user.is_player {
                    let u = req.url()?;
                    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
                    let home = Url::parse(&format!(
                        "{}://{}{}/",
                        u.scheme(),
                        u.host_str().unwrap_or("fitness.plamper.org"),
                        port
                    ))
                    .map_err(|e| worker::Error::RustError(e.to_string()))?;
                    return Response::redirect(home);
                }
            }
            let dev = is_local_dev(&req, &env);
            let athletes = if dev {
                list_athletes(&db, true).await.unwrap_or_default()
            } else {
                vec![]
            };
            let tpl = LoginTemplate {
                nav: NavContext::unauthenticated(),
                is_dev_mode: dev,
                athletes,
                error_msg: None,
            };
            return render_html(&tpl, 200);
        }
        _ => {}
    }

    // 3. Everything else requires an authenticated Kanidm session in players/organizers group
    let Some(user) = resolve_session_user(&req, &env, &db).await? else {
        return unauthenticated_response(&req);
    };

    if !user.is_player {
        return render_error(
            Some(&user),
            403,
            "Access Denied",
            "Your Kanidm account is not in the fitness_tournament_players group. Ask an organizer to add you.",
        );
    }

    // 4. Authenticated route dispatch
    let trimmed = path.trim_end_matches('/');
    let trimmed = if trimmed.is_empty() { "/" } else { trimmed };
    match (req.method(), trimmed) {
        (Method::Get, "/") => routes::dashboard::get_dashboard(req, &db, &user).await,
        (Method::Get, "/partials/log-form") => {
            routes::dashboard::get_log_form_partial(req, &db, &user).await
        }
        (Method::Post, "/partials/preview") => {
            routes::dashboard::post_preview(req, &db, &user).await
        }
        (Method::Post, "/partials/load-prefs") => {
            routes::dashboard::post_save_load_prefs(req, &db, &user).await
        }
        (Method::Post, "/partials/emom-preview") => {
            routes::quests::post_emom_preview(req, &db, &user).await
        }
        (Method::Post, "/sets") => routes::dashboard::post_log_set(req, &env, &db, &user).await,
        (Method::Post, "/sets/undo") => routes::dashboard::post_undo_sets(req, &db, &user).await,

        (Method::Get, "/quests") => routes::quests::get_quests(req, &db, &user).await,
        (Method::Post, p) if p.starts_with("/quests/") && p.ends_with("/claim") => {
            let id_str = p.trim_start_matches("/quests/").trim_end_matches("/claim");
            routes::quests::post_claim_quest(req, &env, &db, &user, id_str).await
        }
        (Method::Post, p) if p.starts_with("/quests/") && p.ends_with("/undo") => {
            let id_str = p.trim_start_matches("/quests/").trim_end_matches("/undo");
            routes::quests::post_undo_quest(req, &db, &user, id_str).await
        }
        (Method::Post, "/challenges/emom/log") => {
            routes::quests::post_log_emom(req, &env, &db, &user).await
        }
        (Method::Post, "/challenges/emom/undo") => {
            routes::quests::post_undo_emom(req, &db, &user).await
        }
        (Method::Post, p) if p.starts_with("/challenges/") && p.ends_with("/log-day") => {
            let slug = p
                .trim_start_matches("/challenges/")
                .trim_end_matches("/log-day");
            routes::quests::post_log_challenge_day(req, &env, &db, &user, slug).await
        }
        (Method::Post, p) if p.starts_with("/challenges/") && p.ends_with("/undo-day") => {
            let slug = p
                .trim_start_matches("/challenges/")
                .trim_end_matches("/undo-day");
            routes::quests::post_undo_challenge_day(req, &db, &user, slug).await
        }

        (Method::Get, "/profiles") => routes::profiles::get_profiles(req, &db, &user).await,
        (Method::Get, p) if p.starts_with("/profiles/") => {
            let id_str = p.trim_start_matches("/profiles/");
            routes::profiles::get_profile_detail(&db, &user, id_str).await
        }
        (Method::Post, "/profiles/maxes") => {
            routes::profiles::post_update_maxes(req, &db, &user).await
        }

        (Method::Get, "/logs") => routes::logs::get_logs(req, &db, &user).await,
        (Method::Get, "/partials/logs") => routes::logs::get_logs_partial(req, &db, &user).await,
        (Method::Get, p) if p.starts_with("/logs/") && p.ends_with("/edit") => {
            let id_str = p.trim_start_matches("/logs/").trim_end_matches("/edit");
            routes::logs::get_edit_log_row(req, &db, &user, id_str).await
        }
        (Method::Get, p) if p.starts_with("/logs/") && p.ends_with("/row") => {
            let id_str = p.trim_start_matches("/logs/").trim_end_matches("/row");
            routes::logs::get_log_row(req, &db, &user, id_str).await
        }
        (Method::Post, p) if p.starts_with("/logs/") && p.ends_with("/update") => {
            let id_str = p.trim_start_matches("/logs/").trim_end_matches("/update");
            routes::logs::post_update_log(req, &db, &user, id_str).await
        }
        (Method::Delete, p) if p.starts_with("/logs/") => {
            let id_str = p.trim_start_matches("/logs/");
            routes::logs::delete_log(req, &db, &user, id_str).await
        }

        (Method::Get, "/hall-of-fame") => routes::hall_of_fame::get_hall_of_fame(&db, &user).await,
        (Method::Post, "/hall-of-fame") => {
            routes::hall_of_fame::post_hall_of_fame(req, &db, &user).await
        }
        (Method::Delete, p) if p.starts_with("/hall-of-fame/") => {
            let id_str = p.trim_start_matches("/hall-of-fame/");
            routes::hall_of_fame::delete_hall_of_fame(&db, &user, id_str).await
        }

        (Method::Get, "/rules") => routes::rules::get_rules(&db, &user).await,

        (Method::Get, "/wrapped") => routes::wrapped::get_wrapped_index(req, &db, &user).await,
        (Method::Get, p) if p.starts_with("/wrapped/") => {
            let slug = p.trim_start_matches("/wrapped/");
            routes::wrapped::get_wrapped_edition(req, &env, &db, &user, slug).await
        }

        (Method::Get, "/push/config") => routes::push::get_push_config(&env, &db, &user).await,
        (Method::Post, "/push/subscribe") => routes::push::post_subscribe(req, &db, &user).await,
        (Method::Post, "/push/unsubscribe") => {
            routes::push::post_unsubscribe(req, &db, &user).await
        }
        (Method::Post, p) if p.starts_with("/nudges/") => {
            let target_id = p.trim_start_matches("/nudges/");
            routes::push::post_peer_nudge(&env, &db, &user, target_id).await
        }

        (Method::Get, "/admin") => routes::admin::get_admin(&req, &env, &db, &user).await,
        (Method::Get, "/admin/scoring") => {
            routes::scoring_admin::get_scoring_admin(&db, &user).await
        }
        (Method::Post, "/admin/scoring/settings") => {
            routes::scoring_admin::post_update_settings(req, &db, &user).await
        }
        (Method::Post, "/admin/scoring/exercises") => {
            routes::scoring_admin::post_add_exercise(req, &db, &user).await
        }
        (Method::Post, p)
            if p.starts_with("/admin/scoring/exercises/") && p.ends_with("/update") =>
        {
            let id_str = p
                .trim_start_matches("/admin/scoring/exercises/")
                .trim_end_matches("/update");
            routes::scoring_admin::post_update_exercise(req, &db, &user, id_str).await
        }
        (Method::Post, p)
            if p.starts_with("/admin/scoring/exercises/") && p.ends_with("/toggle") =>
        {
            let id_str = p
                .trim_start_matches("/admin/scoring/exercises/")
                .trim_end_matches("/toggle");
            routes::scoring_admin::post_toggle_exercise(&db, &user, id_str).await
        }
        (Method::Post, p)
            if p.starts_with("/admin/scoring/exercises/") && p.ends_with("/delete") =>
        {
            let id_str = p
                .trim_start_matches("/admin/scoring/exercises/")
                .trim_end_matches("/delete");
            routes::scoring_admin::post_delete_exercise(&db, &user, id_str).await
        }
        (Method::Post, "/admin/scoring/modifiers") => {
            routes::scoring_admin::post_add_modifier(req, &db, &user).await
        }
        (Method::Post, p)
            if p.starts_with("/admin/scoring/modifiers/") && p.ends_with("/update") =>
        {
            let id_str = p
                .trim_start_matches("/admin/scoring/modifiers/")
                .trim_end_matches("/update");
            routes::scoring_admin::post_update_modifier(req, &db, &user, id_str).await
        }
        (Method::Post, p)
            if p.starts_with("/admin/scoring/modifiers/") && p.ends_with("/toggle") =>
        {
            let id_str = p
                .trim_start_matches("/admin/scoring/modifiers/")
                .trim_end_matches("/toggle");
            routes::scoring_admin::post_toggle_modifier(&db, &user, id_str).await
        }
        (Method::Post, p)
            if p.starts_with("/admin/scoring/modifiers/") && p.ends_with("/delete") =>
        {
            let id_str = p
                .trim_start_matches("/admin/scoring/modifiers/")
                .trim_end_matches("/delete");
            routes::scoring_admin::post_delete_modifier(&db, &user, id_str).await
        }
        (Method::Post, "/admin/onboard") => {
            routes::admin::post_onboard_athlete(req, &env, &db, &user).await
        }
        (Method::Post, "/admin/athletes") => {
            routes::admin::post_add_athlete(req, &env, &db, &user).await
        }
        (Method::Post, p) if p.starts_with("/admin/athletes/") && p.ends_with("/update") => {
            let id_str = p
                .trim_start_matches("/admin/athletes/")
                .trim_end_matches("/update");
            routes::admin::post_update_athlete(req, &env, &db, &user, id_str).await
        }
        (Method::Post, p) if p.starts_with("/admin/athletes/") && p.ends_with("/stats") => {
            let id_str = p
                .trim_start_matches("/admin/athletes/")
                .trim_end_matches("/stats");
            routes::admin::post_update_athlete_stats(req, &env, &db, &user, id_str).await
        }
        (Method::Post, "/admin/quests") => {
            routes::admin::post_add_quest(req, &env, &db, &user).await
        }
        (Method::Post, p) if p.starts_with("/admin/quests/") && p.ends_with("/toggle") => {
            let id_str = p
                .trim_start_matches("/admin/quests/")
                .trim_end_matches("/toggle");
            routes::admin::post_toggle_quest(&req, &env, &db, &user, id_str).await
        }
        (Method::Post, p) if p.starts_with("/admin/quests/") && p.ends_with("/update") => {
            let id_str = p
                .trim_start_matches("/admin/quests/")
                .trim_end_matches("/update");
            routes::admin::post_update_quest(req, &env, &db, &user, id_str).await
        }
        (Method::Post, "/admin/rollover") => {
            routes::admin::post_manual_rollover(req, &env, &db, &user).await
        }
        (Method::Post, "/admin/push/test") => {
            routes::admin::post_admin_test_push(req, &env, &db, &user).await
        }
        (Method::Post, "/admin/push/templates") => {
            routes::admin::post_admin_save_push_template(req, &env, &db, &user).await
        }
        (Method::Post, "/admin/push/templates/reset") => {
            routes::admin::post_admin_reset_push_template(req, &env, &db, &user).await
        }
        (Method::Post, "/admin/wrapped") => {
            routes::admin::post_admin_create_wrapped(req, &env, &db, &user).await
        }
        (Method::Post, p) if p.starts_with("/admin/wrapped/") && p.ends_with("/regenerate") => {
            let id_str = p
                .trim_start_matches("/admin/wrapped/")
                .trim_end_matches("/regenerate");
            routes::admin::post_admin_regenerate_wrapped(&req, &env, &db, &user, id_str).await
        }
        (Method::Post, p) if p.starts_with("/admin/wrapped/") && p.ends_with("/status") => {
            let id_str = p
                .trim_start_matches("/admin/wrapped/")
                .trim_end_matches("/status");
            routes::admin::post_admin_wrapped_status(req, &env, &db, &user, id_str).await
        }
        (Method::Post, p) if p.starts_with("/admin/wrapped/") && p.ends_with("/test-push") => {
            let id_str = p
                .trim_start_matches("/admin/wrapped/")
                .trim_end_matches("/test-push");
            routes::admin::post_admin_wrapped_test_push(&req, &env, &db, &user, id_str).await
        }
        (Method::Post, p) if p.starts_with("/admin/wrapped/") && p.ends_with("/delete") => {
            let id_str = p
                .trim_start_matches("/admin/wrapped/")
                .trim_end_matches("/delete");
            routes::admin::post_admin_delete_wrapped(&req, &env, &db, &user, id_str).await
        }
        (Method::Get, "/admin/export.json") => routes::admin::get_export_json(&db, &user).await,

        _ => render_error(
            Some(&user),
            404,
            "404 — Page not found",
            "The requested page does not exist.",
        ),
    }
}

#[event(fetch)]
async fn main(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    match handle_request(req, env).await {
        Ok(resp) => Ok(resp),
        Err(err) => {
            worker::console_error!("Unhandled worker error: {:?}", err);
            Response::error(format!("Internal server error: {err}"), 500)
        }
    }
}

#[event(scheduled)]
async fn scheduled(event: ScheduledEvent, env: Env, _ctx: ScheduleContext) {
    let Ok(db) = env.d1("DB") else {
        worker::console_error!("Scheduled event failed: DB binding unavailable");
        return;
    };
    let cron_expr = event.cron();
    if cron_expr == cron::CRON_DAILY_WIN {
        if let Err(err) = cron::run_scheduled_daily_win(&env, &db).await {
            worker::console_error!("Scheduled daily win failed: {:?}", err);
        }
    } else if cron_expr == cron::CRON_MIDNIGHT_STREAKS || !cron_expr.is_empty() {
        if let Err(err) = cron::run_scheduled_streak_rollover(&db).await {
            worker::console_error!("Scheduled streak rollover failed: {:?}", err);
        }
        if let Err(err) = cron::run_scheduled_sniper_push(&env, &db).await {
            worker::console_error!("Scheduled sniper push failed: {:?}", err);
        }
    } else if let Err(err) = cron::run_scheduled_streak_rollover(&db).await {
        worker::console_error!("Scheduled streak rollover failed: {:?}", err);
    }
}

#[event(queue)]
async fn queue(batch: MessageBatch<push::PushJob>, env: Env, _ctx: Context) -> Result<()> {
    let db = env.d1("DB")?;
    for message in batch.messages()? {
        let job = message.body();
        match push::deliver_push_job(&env, &db, job).await {
            push::DeliveryOutcome::Sent
            | push::DeliveryOutcome::Gone
            | push::DeliveryOutcome::PermanentFailure => {
                message.ack();
            }
            push::DeliveryOutcome::Retry => {
                message.retry();
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_public_asset_allowlist() {
        for allowed in [
            "/assets/css/style.css",
            "/assets/icons/icon-192.png",
            "/assets/js/htmx.min.js",
            "/assets/js/ui.js",
            "/assets/js/wrapped.js",
            "/assets/css/wrapped.css",
            "/manifest.webmanifest",
            "/sw.js",
            "/offline.html",
            "/favicon.ico",
            "/apple-touch-icon.png",
        ] {
            assert!(is_public_asset(allowed), "expected public: {allowed}");
        }

        for protected in [
            "/",
            "/login",
            "/admin",
            "/admin/export.json",
            "/logs",
            "/assets/js/other.js",
            "/assets/secret.txt",
            "/sw.js.bak",
            "/manifest.webmanifest2",
        ] {
            assert!(!is_public_asset(protected), "expected private: {protected}");
        }
    }
}

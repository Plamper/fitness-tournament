use crate::auth::{env_str, is_local_dev, AuthUser};
use crate::cron::{
    run_daily_win_for_date, run_streak_rollover_for_date, sync_latest_rollover_streak_after,
};
use crate::db::{
    fmt_rounded, is_valid_ymd, list_athletes, load_scoring_config, now_utc_iso, opt_str_js,
    today_berlin, yesterday_berlin, AthleteRow, QuestRow,
};
use crate::kanidm_admin::{
    derive_kanidm_username, is_provisioner_configured, is_valid_username, provision_player,
    validate_email,
};
use crate::push::{
    build_streak_reminder_copy, build_winner_copy, enqueue_push_jobs,
    list_subscriptions_for_athlete, load_vapid_config, PushJob,
};
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Env, Headers, Request, Response, Result};

#[derive(Debug, Clone, Deserialize, Serialize)]
struct RolloverRow {
    tournament_date: String,
    winner_athlete_ids: String,
    winner_points: f64,
    processed_at: String,
    win_processed_at: Option<String>,
    streak_processed_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RolloverView {
    pub tournament_date: String,
    pub winner_names: String,
    pub winner_points_fmt: String,
    pub win_done: bool,
    pub streak_done: bool,
}

#[derive(Debug, Clone)]
pub struct PushSubscriberView {
    pub athlete_id: i64,
    pub display_name: String,
    pub device_count: usize,
}

#[derive(Clone)]
struct AdminRenderCtx {
    kanidm_onboard_ready: bool,
    push_vapid_ready: bool,
    is_dev_mode: bool,
    site_origin: String,
}

impl AdminRenderCtx {
    fn from_req(req: &Request, env: &Env) -> Self {
        let dev = is_local_dev(req, env);
        let site_origin = if dev {
            req.url()
                .ok()
                .map(|u| {
                    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
                    format!(
                        "{}://{}{}",
                        u.scheme(),
                        u.host_str().unwrap_or("127.0.0.1"),
                        port
                    )
                })
                .unwrap_or_else(|| "http://127.0.0.1:8787".to_string())
        } else {
            env_str(env, "SITE_ORIGIN")
                .map(|s| s.trim_end_matches('/').to_string())
                .unwrap_or_else(|| "https://fitness.plamper.org".to_string())
        };
        Self {
            kanidm_onboard_ready: is_provisioner_configured(dev, env),
            push_vapid_ready: load_vapid_config(env).is_some(),
            is_dev_mode: dev,
            site_origin,
        }
    }
}

#[derive(Template)]
#[template(path = "admin.html")]
struct AdminTemplate {
    nav: NavContext,
    athletes: Vec<AthleteRow>,
    unlinked_athletes: Vec<AthleteRow>,
    quests: Vec<QuestRow>,
    rollovers: Vec<RolloverView>,
    default_rollover_date: String,
    default_win_date: String,
    kanidm_onboard_ready: bool,
    push_vapid_ready: bool,
    push_subscribers: Vec<PushSubscriberView>,
    push_total_devices: usize,
    default_push_athlete_id: i64,
    is_dev_mode: bool,
    site_origin: String,
    flash_msg: Option<String>,
    flash_kind: String,
}

pub(crate) fn require_organizer(user: &AuthUser) -> std::result::Result<(), Response> {
    if user.is_organizer {
        Ok(())
    } else {
        Err(render_error(
            Some(user),
            403,
            "Organizer Only",
            "This console requires membership in the fitness_tournament_organizers Kanidm group.",
        )
        .unwrap())
    }
}

async fn render_admin(
    ctx: &AdminRenderCtx,
    db: &D1Database,
    user: &AuthUser,
    flash_msg: Option<String>,
    flash_kind: &str,
) -> Result<Response> {
    let athletes = list_athletes(db, false).await?;
    let unlinked_athletes: Vec<AthleteRow> = athletes
        .iter()
        .filter(|a| a.kanidm_sub.is_none())
        .cloned()
        .collect();
    let name_by_id: HashMap<i64, &str> = athletes
        .iter()
        .map(|a| (a.id, a.display_name.as_str()))
        .collect();

    let quests = db
        .prepare(
            "SELECT id, name, description, points, guide_url, quest_type, repeatable, sort_order, is_active \
             FROM quests ORDER BY quest_type ASC, sort_order ASC, id ASC",
        )
        .all()
        .await?
        .results::<QuestRow>()?;

    let raw_rollovers = db
        .prepare(
            "SELECT tournament_date, winner_athlete_ids, winner_points, processed_at, win_processed_at, streak_processed_at \
             FROM daily_rollovers ORDER BY tournament_date DESC LIMIT 20",
        )
        .all()
        .await?
        .results::<RolloverRow>()?;

    let rollovers: Vec<RolloverView> = raw_rollovers
        .into_iter()
        .map(|r| {
            let ids: Vec<i64> = serde_json::from_str(&r.winner_athlete_ids).unwrap_or_default();
            let winner_names = if ids.is_empty() {
                "—".to_string()
            } else {
                ids.iter()
                    .filter_map(|id| name_by_id.get(id).copied())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            RolloverView {
                tournament_date: r.tournament_date,
                winner_names,
                winner_points_fmt: fmt_rounded(r.winner_points),
                win_done: r.win_processed_at.is_some(),
                streak_done: r.streak_processed_at.is_some(),
            }
        })
        .collect();

    #[derive(Deserialize)]
    struct PushCountRow {
        athlete_id: i64,
        cnt: i64,
    }
    let push_counts = db
        .prepare(
            "SELECT athlete_id, COUNT(*) AS cnt FROM push_subscriptions GROUP BY athlete_id ORDER BY athlete_id ASC",
        )
        .all()
        .await
        .and_then(|r| r.results::<PushCountRow>())
        .unwrap_or_default();
    let mut push_total_devices = 0usize;
    let push_subscribers: Vec<PushSubscriberView> = push_counts
        .into_iter()
        .filter_map(|row| {
            let name = name_by_id.get(&row.athlete_id)?;
            let count = row.cnt.max(0) as usize;
            push_total_devices += count;
            Some(PushSubscriberView {
                athlete_id: row.athlete_id,
                display_name: (*name).to_string(),
                device_count: count,
            })
        })
        .collect();
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let default_push_athlete_id = my_athlete_id
        .filter(|id| push_subscribers.iter().any(|s| s.athlete_id == *id))
        .or_else(|| push_subscribers.first().map(|s| s.athlete_id))
        .unwrap_or(0);

    let nav = NavContext::load_for_user(db, user, "admin", None).await?;
    let tpl = AdminTemplate {
        nav,
        athletes,
        unlinked_athletes,
        quests,
        rollovers,
        default_rollover_date: yesterday_berlin(),
        default_win_date: today_berlin(),
        kanidm_onboard_ready: ctx.kanidm_onboard_ready,
        push_vapid_ready: ctx.push_vapid_ready,
        push_subscribers,
        push_total_devices,
        default_push_athlete_id,
        is_dev_mode: ctx.is_dev_mode,
        site_origin: ctx.site_origin.clone(),
        flash_msg,
        flash_kind: flash_kind.to_string(),
    };
    render_html(&tpl, 200)
}

async fn create_athlete_with_maxes(
    db: &D1Database,
    display_name: &str,
    kanidm_username: Option<&str>,
) -> Result<i64> {
    let now_iso = now_utc_iso();
    db.prepare(
        "INSERT INTO athletes (display_name, kanidm_username, is_active, wins, daily_goals_met, current_streak, created_at) \
         VALUES (?1, ?2, 1, 0, 0, 0, ?3)",
    )
    .bind(&[
        JsValue::from_str(display_name),
        opt_str_js(kanidm_username),
        JsValue::from_str(&now_iso),
    ])?
    .run()
    .await?;

    #[derive(Deserialize)]
    struct IdRow {
        id: i64,
    }
    let aid = db
        .prepare("SELECT id FROM athletes WHERE display_name = ?1 LIMIT 1")
        .bind(&[JsValue::from_str(display_name)])?
        .all()
        .await?
        .results::<IdRow>()?
        .first()
        .map(|r| r.id)
        .unwrap_or(0);

    if aid > 0 {
        let scoring = load_scoring_config(db).await?;
        let mut stmts: Vec<D1PreparedStatement> = Vec::new();
        for ex in scoring.active_core_exercises() {
            stmts.push(
                db.prepare(
                    "INSERT OR IGNORE INTO athlete_maxes (athlete_id, exercise, max_reps, updated_at) VALUES (?1, ?2, NULL, ?3)",
                )
                .bind(&[
                    JsValue::from_f64(aid as f64),
                    JsValue::from_str(&ex.name),
                    JsValue::from_str(&now_iso),
                ])?,
            );
        }
        if !stmts.is_empty() {
            db.batch(stmts).await?;
        }
    }

    Ok(aid)
}

pub async fn get_admin(
    req: &Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(req, env);
    render_admin(&ctx, db, user, None, "ok").await
}

pub async fn post_onboard_athlete(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(&req, env);
    let local_dev = ctx.is_dev_mode;

    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let existing_id: Option<i64> = form
        .get("existing_athlete_id")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|id| *id > 0);
    let raw_display_name = form.get("display_name").map(|s| s.trim()).unwrap_or("");
    let email = form.get("email").map(|s| s.trim()).unwrap_or("");
    let raw_username = form.get("kanidm_username").map(|s| s.trim()).unwrap_or("");

    if !validate_email(email) {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Please provide a valid email address for Kanidm onboarding.".into()),
            "error",
        )
        .await;
    }

    let existing_athletes = list_athletes(db, false).await?;
    let target_display_name: String = if let Some(aid) = existing_id {
        let Some(existing) = existing_athletes.iter().find(|a| a.id == aid) else {
            return render_admin(
                &ctx,
                db,
                user,
                Some(format!("Athlete #{aid} was not found.")),
                "error",
            )
            .await;
        };
        if existing.kanidm_sub.is_some() {
            return render_admin(
                &ctx,
                db,
                user,
                Some(format!(
                    "{} is already linked to a Kanidm account.",
                    existing.display_name
                )),
                "error",
            )
            .await;
        }
        existing.display_name.clone()
    } else {
        if raw_display_name.is_empty() {
            return render_admin(
                &ctx,
                db,
                user,
                Some("Display name is required when onboarding a new athlete.".into()),
                "error",
            )
            .await;
        }
        if existing_athletes
            .iter()
            .any(|a| a.display_name.eq_ignore_ascii_case(raw_display_name))
        {
            return render_admin(
                &ctx,
                db,
                user,
                Some(format!(
                    "Athlete \"{raw_display_name}\" already exists. Select them from the dropdown instead."
                )),
                "error",
            )
            .await;
        }
        raw_display_name.to_string()
    };

    let username = derive_kanidm_username(raw_username, email, &target_display_name);
    if !is_valid_username(&username) {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Derived Kanidm username is invalid; please enter one explicitly (2–63 lowercase a-z, 0-9, _, -).".into()),
            "error",
        )
        .await;
    }

    if let Some(conflict) = existing_athletes.iter().find(|a| {
        Some(a.id) != existing_id
            && a.kanidm_username
                .as_deref()
                .map(|u| u.eq_ignore_ascii_case(&username))
                .unwrap_or(false)
    }) {
        return render_admin(
            &ctx,
            db,
            user,
            Some(format!(
                "Kanidm username \"{username}\" is already assigned to {}.",
                conflict.display_name
            )),
            "error",
        )
        .await;
    }

    let res = match provision_player(local_dev, env, &username, &target_display_name, email).await {
        Ok(res) => res,
        Err(err) => {
            return render_admin(&ctx, db, user, Some(err.to_string()), "error").await;
        }
    };

    if let Some(aid) = existing_id {
        db.prepare("UPDATE athletes SET kanidm_username = ?1, is_active = 1 WHERE id = ?2")
            .bind(&[
                JsValue::from_str(&res.username),
                JsValue::from_f64(aid as f64),
            ])?
            .run()
            .await?;
    } else {
        create_athlete_with_maxes(db, &target_display_name, Some(&res.username)).await?;
    }

    let action_desc = if res.is_mock {
        format!(
            "Dev mock: provisioned Kanidm user \"{}\" ({email}) for {target_display_name} and added to fitness_tournament_players.",
            res.username
        )
    } else if res.created_person {
        format!(
            "Created Kanidm user \"{}\" ({email}) for {target_display_name} and added to fitness_tournament_players. They can now visit {} and use Kanidm password reset to set up their credentials.",
            res.username, ctx.site_origin
        )
    } else {
        format!(
            "Linked existing Kanidm user \"{}\" to {target_display_name} and added to fitness_tournament_players. They can sign in at {}.",
            res.username, ctx.site_origin
        )
    };

    render_admin(&ctx, db, user, Some(action_desc), "ok").await
}

pub async fn post_add_athlete(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(&req, env);
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let display_name = form.get("display_name").map(|s| s.trim()).unwrap_or("");
    let kanidm_username = form
        .get("kanidm_username")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    if display_name.is_empty() {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Display name is required.".into()),
            "error",
        )
        .await;
    }

    create_athlete_with_maxes(db, display_name, kanidm_username).await?;

    render_admin(
        &ctx,
        db,
        user,
        Some(format!("Added athlete \"{display_name}\".")),
        "ok",
    )
    .await
}

pub async fn post_update_athlete(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(&req, env);
    let athlete_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid athlete id".into()))?;
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let existing_athletes = list_athletes(db, false).await?;
    let Some(existing) = existing_athletes.iter().find(|a| a.id == athlete_id) else {
        return render_admin(
            &ctx,
            db,
            user,
            Some(format!("Athlete #{athlete_id} was not found.")),
            "error",
        )
        .await;
    };

    let display_name = match form.get("display_name") {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return render_admin(
                    &ctx,
                    db,
                    user,
                    Some("Display name cannot be empty.".into()),
                    "error",
                )
                .await;
            }
            trimmed
        }
        None => existing.display_name.as_str(),
    };

    if existing_athletes
        .iter()
        .any(|a| a.id != athlete_id && a.display_name.eq_ignore_ascii_case(display_name))
    {
        return render_admin(
            &ctx,
            db,
            user,
            Some(format!(
                "Another athlete named \"{display_name}\" already exists."
            )),
            "error",
        )
        .await;
    }

    let kanidm_username = form
        .get("kanidm_username")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    if let Some(uname) = kanidm_username {
        if let Some(conflict) = existing_athletes.iter().find(|a| {
            a.id != athlete_id
                && a.kanidm_username
                    .as_deref()
                    .map(|u| u.eq_ignore_ascii_case(uname))
                    .unwrap_or(false)
        }) {
            return render_admin(
                &ctx,
                db,
                user,
                Some(format!(
                    "Kanidm username \"{uname}\" is already assigned to {}.",
                    conflict.display_name
                )),
                "error",
            )
            .await;
        }
    }

    let is_active: i64 = if form.contains_key("is_active") { 1 } else { 0 };
    let clear_sub = form.contains_key("clear_sub");

    if clear_sub {
        db.prepare(
            "UPDATE athletes SET display_name = ?1, kanidm_username = ?2, kanidm_sub = NULL, is_active = ?3 WHERE id = ?4",
        )
        .bind(&[
            JsValue::from_str(display_name),
            opt_str_js(kanidm_username),
            JsValue::from_f64(is_active as f64),
            JsValue::from_f64(athlete_id as f64),
        ])?
        .run()
        .await?;
    } else {
        db.prepare(
            "UPDATE athletes SET display_name = ?1, kanidm_username = ?2, is_active = ?3 WHERE id = ?4",
        )
        .bind(&[
            JsValue::from_str(display_name),
            opt_str_js(kanidm_username),
            JsValue::from_f64(is_active as f64),
            JsValue::from_f64(athlete_id as f64),
        ])?
        .run()
        .await?;
    }

    let mut updated_user = user.clone();
    if let Some(ref mut ath) = updated_user.athlete {
        if ath.id == athlete_id {
            ath.display_name = display_name.to_string();
            ath.kanidm_username = kanidm_username.map(str::to_string);
            ath.is_active = is_active;
            if clear_sub {
                ath.kanidm_sub = None;
            }
        }
    }

    let msg = if existing.display_name != display_name {
        format!(
            "Renamed athlete \"{}\" to \"{display_name}\" (#{athlete_id}).",
            existing.display_name
        )
    } else {
        format!("Updated athlete \"{display_name}\" (#{athlete_id}).")
    };

    render_admin(&ctx, db, &updated_user, Some(msg), "ok").await
}

pub async fn post_update_athlete_stats(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(&req, env);
    let athlete_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid athlete id".into()))?;
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let existing_athletes = list_athletes(db, false).await?;
    let Some(existing) = existing_athletes.iter().find(|a| a.id == athlete_id) else {
        return render_admin(
            &ctx,
            db,
            user,
            Some(format!("Athlete #{athlete_id} was not found.")),
            "error",
        )
        .await;
    };

    let daily_goals_met = form
        .get("daily_goals_met")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|v| *v >= 0);
    let current_streak = form
        .get("current_streak")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|v| *v >= 0);

    let (Some(new_goals), Some(new_streak)) = (daily_goals_met, current_streak) else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Daily goals met and daily streak must be non-negative integers.".into()),
            "error",
        )
        .await;
    };

    db.prepare("UPDATE athletes SET daily_goals_met = ?1, current_streak = ?2 WHERE id = ?3")
        .bind(&[
            JsValue::from_f64(new_goals as f64),
            JsValue::from_f64(new_streak as f64),
            JsValue::from_f64(athlete_id as f64),
        ])?
        .run()
        .await?;

    sync_latest_rollover_streak_after(db, athlete_id, new_streak).await?;

    let mut updated_user = user.clone();
    if let Some(ref mut ath) = updated_user.athlete {
        if ath.id == athlete_id {
            ath.daily_goals_met = new_goals;
            ath.current_streak = new_streak;
        }
    }

    let msg = format!(
        "Updated {} — Daily Streak {} → {}, Goals Met {} → {} (wins unchanged).",
        existing.display_name,
        existing.current_streak,
        new_streak,
        existing.daily_goals_met,
        new_goals
    );
    render_admin(&ctx, db, &updated_user, Some(msg), "ok").await
}

pub async fn post_add_quest(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(&req, env);
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let name = form.get("name").map(|s| s.trim()).unwrap_or("");
    let description = form.get("description").map(|s| s.trim()).unwrap_or("");
    let points: i64 = form.get("points").and_then(|s| s.parse().ok()).unwrap_or(0);
    let guide_url = form
        .get("guide_url")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let quest_type = match form.get("quest_type").map(String::as_str) {
        Some("variable") => "variable",
        _ => "fixed",
    };
    let repeatable: i64 = if form.contains_key("repeatable") {
        1
    } else {
        0
    };

    if name.is_empty() || description.is_empty() || points <= 0 {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Name, description, and positive points are required.".into()),
            "error",
        )
        .await;
    }

    #[derive(Deserialize)]
    struct MaxOrder {
        m: Option<i64>,
    }
    let next_order = db
        .prepare("SELECT MAX(sort_order) AS m FROM quests WHERE quest_type = ?1")
        .bind(&[JsValue::from_str(quest_type)])?
        .all()
        .await?
        .results::<MaxOrder>()?
        .first()
        .and_then(|r| r.m)
        .unwrap_or(-1)
        + 1;

    db.prepare(
        "INSERT INTO quests (name, description, points, guide_url, quest_type, repeatable, sort_order, is_active) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
    )
    .bind(&[
        JsValue::from_str(name),
        JsValue::from_str(description),
        JsValue::from_f64(points as f64),
        opt_str_js(guide_url),
        JsValue::from_str(quest_type),
        JsValue::from_f64(repeatable as f64),
        JsValue::from_f64(next_order as f64),
    ])?
    .run()
    .await?;

    render_admin(
        &ctx,
        db,
        user,
        Some(format!("Added quest \"{name}\".")),
        "ok",
    )
    .await
}

pub async fn post_toggle_quest(
    req: &Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(req, env);
    let quest_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid quest id".into()))?;
    db.prepare("UPDATE quests SET is_active = 1 - is_active WHERE id = ?1")
        .bind(&[JsValue::from_f64(quest_id as f64)])?
        .run()
        .await?;
    render_admin(
        &ctx,
        db,
        user,
        Some(format!("Toggled quest #{quest_id}.")),
        "ok",
    )
    .await
}

pub async fn post_manual_rollover(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(&req, env);
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let mode = form.get("mode").map(String::as_str).unwrap_or("streak");
    let send_notifications = form.contains_key("send_notifications");
    let date = form
        .get("tournament_date")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| {
            if mode == "win" {
                today_berlin()
            } else {
                yesterday_berlin()
            }
        });

    if !is_valid_ymd(&date) {
        return render_admin(&ctx, db, user, Some("Invalid date format.".into()), "error").await;
    }

    let msg = if mode == "win" {
        let summary = run_daily_win_for_date(Some(env), db, &date, send_notifications).await?;
        if summary.already_processed {
            format!("Daily win for {date} was already settled.")
        } else if summary.winner_names.is_empty() {
            format!(
                "Settled daily win for {date} (no activity logged; {} push notification(s) queued).",
                summary.notifications_queued
            )
        } else {
            format!(
                "Settled daily win for {}: winner(s) {} ({} pts), {} push notification(s) queued.",
                date,
                summary.winner_names.join(", "),
                fmt_rounded(summary.winner_points),
                summary.notifications_queued
            )
        }
    } else {
        let summary = run_streak_rollover_for_date(db, &date).await?;
        if summary.already_processed {
            format!("Midnight streak rollover for {date} was already processed.")
        } else if summary.win_was_already_settled {
            format!(
                "Settled midnight streaks for {}: {} goal(s) met (21:30 winner preserved).",
                date, summary.goals_met_count
            )
        } else if summary.winner_names.is_empty() {
            format!("Processed rollover for {date} (no activity logged).")
        } else {
            format!(
                "Processed full rollover for {}: winner(s) {} ({} pts), {} goal(s) met.",
                date,
                summary.winner_names.join(", "),
                fmt_rounded(summary.winner_points),
                summary.goals_met_count
            )
        }
    };
    render_admin(&ctx, db, user, Some(msg), "ok").await
}

pub async fn post_admin_test_push(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let ctx = AdminRenderCtx::from_req(&req, env);

    if load_vapid_config(env).is_none() {
        return render_admin(
            &ctx,
            db,
            user,
            Some("VAPID secrets (VAPID_PUBLIC_KEY / VAPID_PRIVATE_KEY) are not configured.".into()),
            "error",
        )
        .await;
    }

    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let athlete_id: i64 = form
        .get("athlete_id")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let kind = form.get("kind").map(String::as_str).unwrap_or("streak");

    let athletes = list_athletes(db, false).await?;
    let Some(target) = athletes.iter().find(|a| a.id == athlete_id) else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Please select a subscribed athlete to send a test notification.".into()),
            "error",
        )
        .await;
    };

    let subs = list_subscriptions_for_athlete(db, athlete_id).await?;
    if subs.is_empty() {
        return render_admin(
            &ctx,
            db,
            user,
            Some(format!(
                "{} has no active browser push subscriptions yet.",
                target.display_name
            )),
            "error",
        )
        .await;
    }

    let scoring = load_scoring_config(db).await?;
    let goal = scoring.settings.daily_goal_points;
    let today = today_berlin();
    let copy = match kind {
        "win" => build_winner_copy(
            &today,
            target.id,
            goal + 180.0,
            goal,
            target.current_streak,
            &[],
            true,
        ),
        "combined" => build_winner_copy(
            &today,
            target.id,
            (goal * 0.65).round(),
            goal,
            target.current_streak.max(3),
            &[],
            false,
        ),
        _ => build_streak_reminder_copy(
            &today,
            target.id,
            (goal * 0.4).round(),
            goal,
            target.current_streak.max(3),
        ),
    };

    let jobs: Vec<PushJob> = subs
        .into_iter()
        .map(|sub| PushJob {
            subscription_id: sub.id,
            athlete_id: sub.athlete_id,
            endpoint: sub.endpoint,
            p256dh: sub.p256dh,
            auth: sub.auth,
            title: format!("[Test] {}", copy.title),
            body: copy.body.clone(),
            url: copy.url.clone(),
            tag: format!("ft-test-{kind}"),
            ttl_secs: 300,
            urgency: copy.urgency.to_string(),
        })
        .collect();

    match enqueue_push_jobs(env, jobs).await {
        Ok(queued) => {
            render_admin(
                &ctx,
                db,
                user,
                Some(format!(
                    "Queued {queued} test \"{kind}\" notification(s) for {} via PUSH_QUEUE.",
                    target.display_name
                )),
                "ok",
            )
            .await
        }
        Err(err) => {
            render_admin(
                &ctx,
                db,
                user,
                Some(format!("Failed to enqueue test notification: {err}")),
                "error",
            )
            .await
        }
    }
}

pub async fn get_export_json(db: &D1Database, user: &AuthUser) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let athletes = list_athletes(db, false).await?;
    let quests = db
        .prepare("SELECT id, name, description, points, guide_url, quest_type, repeatable, sort_order, is_active FROM quests")
        .all()
        .await?
        .results::<QuestRow>()?;
    let rollovers = db
        .prepare("SELECT tournament_date, winner_athlete_ids, winner_points, processed_at, win_processed_at, streak_processed_at FROM daily_rollovers ORDER BY tournament_date DESC")
        .all()
        .await?
        .results::<RolloverRow>()?;

    #[derive(Serialize, Deserialize)]
    struct ExportLog {
        id: i64,
        logged_at: String,
        tournament_date: String,
        athlete_id: i64,
        entry_type: String,
        item_name: String,
        reps: f64,
        modifiers: String,
        added_load_pct: f64,
        effective_reps: f64,
        #[serde(default)]
        is_retroactive: i64,
        updated_at: Option<String>,
        updated_by_sub: Option<String>,
        deleted_at: Option<String>,
    }
    let logs = db
        .prepare(
            "SELECT id, logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, is_retroactive, updated_at, updated_by_sub, deleted_at FROM activity_logs ORDER BY id ASC",
        )
        .all()
        .await?
        .results::<ExportLog>()?;

    let scoring_config = load_scoring_config(db).await?;
    let payload = serde_json::json!({
        "exported_at": now_utc_iso(),
        "scoring_config": scoring_config,
        "athletes": athletes,
        "quests": quests,
        "rollovers": rollovers,
        "activity_logs": logs,
    });
    let headers = Headers::new();
    headers.set("Content-Type", "application/json; charset=utf-8")?;
    headers.set(
        "Content-Disposition",
        "attachment; filename=\"fitness-tournament-export.json\"",
    )?;
    Ok(Response::from_json(&payload)?.with_headers(headers))
}

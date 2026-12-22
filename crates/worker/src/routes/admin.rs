use crate::auth::{env_str, is_local_dev, AuthUser};
use crate::cron::{
    run_daily_win_for_date, run_streak_rollover_for_date, sync_latest_rollover_streak_after,
};
use crate::db::{
    fmt_rounded, format_berlin_datetime, is_valid_ymd, list_athletes, load_scoring_config,
    now_utc_iso, opt_str_js, today_berlin, yesterday_berlin, AthleteRow, QuestRow,
};
use crate::kanidm_admin::{
    derive_kanidm_username, is_provisioner_configured, is_valid_username, provision_player,
    validate_email,
};
use crate::push::{
    build_overtake_copy, build_peer_nudge_copy, build_sniper_copy, build_streak_reminder_copy,
    build_winner_copy, build_wrapped_launch_copy, enqueue_push_jobs, format_variants_textarea,
    list_subscriptions_for_athlete, list_subscriptions_for_athletes,
    load_notification_template_for_kind, load_notification_templates, load_vapid_config,
    parse_variants_textarea, reset_notification_template, save_notification_template,
    NotificationKind, PushJob, SniperTarget,
};
use crate::routes::{render_error, render_html, NavContext};
use crate::wrapped::{
    create_wrapped_edition, delete_wrapped_edition, format_period_label, list_wrapped_editions,
    load_earliest_log_date, load_edition_by_id, regenerate_wrapped_edition,
    set_wrapped_edition_status,
};
use askama::Template;
use chrono::{Datelike, Duration, NaiveDate};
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

#[derive(Debug, Clone)]
pub struct PushTemplateEditorView {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub placeholders: &'static [&'static str],
    pub textarea_value: String,
    pub variant_count: usize,
    pub is_customized: bool,
}

#[derive(Debug, Clone)]
pub struct AdminQuestView {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub points: i64,
    pub guide_url_val: String,
    pub quest_type: String,
    pub repeatable: i64,
    pub sort_order: i64,
    pub is_active: i64,
    pub is_name_locked: bool,
}

#[derive(Debug, Clone)]
pub struct WrappedEditionAdminView {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub period_label: String,
    pub status: String,
    pub generated_at_short: String,
    pub athlete_count: i64,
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
    quests: Vec<AdminQuestView>,
    rollovers: Vec<RolloverView>,
    default_rollover_date: String,
    default_win_date: String,
    kanidm_onboard_ready: bool,
    push_vapid_ready: bool,
    push_subscribers: Vec<PushSubscriberView>,
    push_total_devices: usize,
    default_push_athlete_id: i64,
    push_template_editors: Vec<PushTemplateEditorView>,
    push_customized_count: usize,
    wrapped_editions: Vec<WrappedEditionAdminView>,
    wrapped_live_title: Option<String>,
    wrapped_test_title: Option<String>,
    wrapped_default_title: String,
    wrapped_default_start: String,
    wrapped_default_end: String,
    wrapped_preset_30d: String,
    wrapped_preset_90d: String,
    wrapped_preset_all: String,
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

    let raw_quests = db
        .prepare(
            "SELECT id, name, description, points, guide_url, quest_type, repeatable, sort_order, is_active \
             FROM quests ORDER BY quest_type ASC, sort_order ASC, id ASC",
        )
        .all()
        .await?
        .results::<QuestRow>()?;
    let quests: Vec<AdminQuestView> = raw_quests
        .into_iter()
        .map(|q| {
            let is_name_locked = is_locked_quest_name(&q.name);
            AdminQuestView {
                id: q.id,
                name: q.name,
                description: q.description,
                points: q.points,
                guide_url_val: q.guide_url.unwrap_or_default(),
                quest_type: q.quest_type,
                repeatable: q.repeatable,
                sort_order: q.sort_order,
                is_active: q.is_active,
                is_name_locked,
            }
        })
        .collect();

    let raw_rollovers = db
        .prepare(
            "SELECT tournament_date, winner_athlete_ids, winner_points, processed_at, win_processed_at, streak_processed_at \
             FROM daily_rollovers \
             WHERE (win_processed_at IS NOT NULL OR streak_processed_at IS NOT NULL) \
             ORDER BY tournament_date DESC LIMIT 20",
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

    let push_templates = load_notification_templates(db).await.unwrap_or_default();
    let push_customized_count = push_templates.customized_count();
    let push_template_editors: Vec<PushTemplateEditorView> = NotificationKind::ALL
        .iter()
        .map(|&kind| {
            let variants = push_templates.variants(kind);
            PushTemplateEditorView {
                key: kind.key(),
                label: kind.label(),
                description: kind.description(),
                placeholders: kind.placeholders(),
                textarea_value: format_variants_textarea(&variants),
                variant_count: variants.len(),
                is_customized: push_templates.is_customized(kind),
            }
        })
        .collect();

    let today_str = today_berlin();
    let today_nd = NaiveDate::parse_from_str(&today_str, "%Y-%m-%d")
        .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 12, 17).unwrap());
    let wrapped_default_title = format!("{} Wrapped", today_nd.year());
    let wrapped_default_start = format!("{}-01-01", today_nd.year());
    let wrapped_preset_30d = (today_nd - Duration::days(29))
        .format("%Y-%m-%d")
        .to_string();
    let wrapped_preset_90d = (today_nd - Duration::days(89))
        .format("%Y-%m-%d")
        .to_string();
    let wrapped_preset_all = load_earliest_log_date(db)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| wrapped_default_start.clone());

    let raw_wrapped = list_wrapped_editions(db).await.unwrap_or_default();
    let wrapped_live_title = raw_wrapped
        .iter()
        .find(|e| e.status == "live")
        .map(|e| e.title.clone());
    let wrapped_test_title = raw_wrapped
        .iter()
        .find(|e| e.status == "test")
        .map(|e| e.title.clone());
    let wrapped_editions: Vec<WrappedEditionAdminView> = raw_wrapped
        .into_iter()
        .map(|e| WrappedEditionAdminView {
            id: e.id,
            slug: e.slug,
            title: e.title,
            period_label: format_period_label(&e.period_start, &e.period_end),
            status: e.status,
            generated_at_short: format_berlin_datetime(&e.generated_at),
            athlete_count: e.athlete_count,
        })
        .collect();

    let nav = NavContext::load_for_user(db, user, "admin", None).await?;
    let tpl = AdminTemplate {
        nav,
        athletes,
        unlinked_athletes,
        quests,
        rollovers,
        default_rollover_date: yesterday_berlin(),
        default_win_date: today_str.clone(),
        kanidm_onboard_ready: ctx.kanidm_onboard_ready,
        push_vapid_ready: ctx.push_vapid_ready,
        push_subscribers,
        push_total_devices,
        default_push_athlete_id,
        push_template_editors,
        push_customized_count,
        wrapped_editions,
        wrapped_live_title,
        wrapped_test_title,
        wrapped_default_title,
        wrapped_default_start,
        wrapped_default_end: today_str,
        wrapped_preset_30d,
        wrapped_preset_90d,
        wrapped_preset_all,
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
        "INSERT INTO athletes (display_name, kanidm_username, is_active, wins, daily_goals_met, current_streak, best_streak, created_at) \
         VALUES (?1, ?2, 1, 0, 0, 0, 0, ?3)",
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
    let best_streak_input = match form.get("best_streak") {
        Some(raw) if !raw.trim().is_empty() => raw.trim().parse::<i64>().ok().filter(|v| *v >= 0),
        _ => Some(existing.best_streak),
    };

    let (Some(new_goals), Some(new_streak), Some(parsed_best)) =
        (daily_goals_met, current_streak, best_streak_input)
    else {
        return render_admin(
            &ctx,
            db,
            user,
            Some(
                "Daily goals met, daily streak, and best streak must be non-negative integers."
                    .into(),
            ),
            "error",
        )
        .await;
    };
    let new_best = parsed_best.max(new_streak);

    db.prepare(
        "UPDATE athletes SET daily_goals_met = ?1, current_streak = ?2, best_streak = ?3, repairable_streak = 0, repair_expires_date = NULL WHERE id = ?4",
    )
    .bind(&[
        JsValue::from_f64(new_goals as f64),
        JsValue::from_f64(new_streak as f64),
        JsValue::from_f64(new_best as f64),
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
            ath.best_streak = new_best;
            ath.repairable_streak = 0;
            ath.repair_expires_date = None;
        }
    }

    let msg = format!(
        "Updated {} — Daily Streak {} → {}, Best Streak {} → {}, Goals Met {} → {} (wins unchanged).",
        existing.display_name,
        existing.current_streak,
        new_streak,
        existing.best_streak,
        new_best,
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

    if quest_name_taken(db, name, None).await? {
        return render_admin(
            &ctx,
            db,
            user,
            Some(format!("A quest named \"{name}\" already exists.")),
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

async fn quest_name_taken(db: &D1Database, name: &str, exclude_id: Option<i64>) -> Result<bool> {
    #[derive(Deserialize)]
    struct QuestIdRow {
        #[allow(dead_code)]
        id: i64,
    }
    let rows = match exclude_id {
        Some(id) => db
            .prepare("SELECT id FROM quests WHERE LOWER(name) = LOWER(?1) AND id != ?2 LIMIT 1")
            .bind(&[JsValue::from_str(name), JsValue::from_f64(id as f64)])?
            .all()
            .await?
            .results::<QuestIdRow>()?,
        None => db
            .prepare("SELECT id FROM quests WHERE LOWER(name) = LOWER(?1) LIMIT 1")
            .bind(&[JsValue::from_str(name)])?
            .all()
            .await?
            .results::<QuestIdRow>()?,
    };
    Ok(!rows.is_empty())
}

pub async fn post_update_quest(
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
    let Ok(quest_id) = id_str.parse::<i64>() else {
        return render_admin(&ctx, db, user, Some("Invalid quest id.".into()), "error").await;
    };

    let existing_rows = db
        .prepare(
            "SELECT id, name, description, points, guide_url, quest_type, repeatable, sort_order, is_active \
             FROM quests WHERE id = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_f64(quest_id as f64)])?
        .all()
        .await?
        .results::<QuestRow>()?;
    let Some(existing) = existing_rows.into_iter().next() else {
        return render_admin(&ctx, db, user, Some("Quest not found.".into()), "error").await;
    };

    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let name = form.get("name").map(|s| s.trim()).unwrap_or("");
    let description = form.get("description").map(|s| s.trim()).unwrap_or("");
    let points: i64 = form
        .get("points")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let guide_url = form
        .get("guide_url")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let quest_type = match form.get("quest_type").map(|s| s.trim()) {
        Some("variable") => "variable",
        _ => "fixed",
    };
    let repeatable: i64 = if form.contains_key("repeatable") {
        1
    } else {
        0
    };
    let sort_order: i64 = match form
        .get("sort_order")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        Some(raw) => match raw.parse::<i64>() {
            Ok(v) => v,
            Err(_) => {
                return render_admin(
                    &ctx,
                    db,
                    user,
                    Some("Sort order must be an integer.".into()),
                    "error",
                )
                .await;
            }
        },
        None => existing.sort_order,
    };

    let renamed = match validate_quest_edit(&existing.name, name, description, points) {
        Ok(r) => r,
        Err(msg) => return render_admin(&ctx, db, user, Some(msg), "error").await,
    };

    if quest_name_taken(db, name, Some(quest_id)).await? {
        return render_admin(
            &ctx,
            db,
            user,
            Some(format!("A quest named \"{name}\" already exists.")),
            "error",
        )
        .await;
    }

    let mut stmts = vec![db
        .prepare(
            "UPDATE quests SET name = ?1, description = ?2, points = ?3, guide_url = ?4, \
             quest_type = ?5, repeatable = ?6, sort_order = ?7 WHERE id = ?8",
        )
        .bind(&[
            JsValue::from_str(name),
            JsValue::from_str(description),
            JsValue::from_f64(points as f64),
            opt_str_js(guide_url),
            JsValue::from_str(quest_type),
            JsValue::from_f64(repeatable as f64),
            JsValue::from_f64(sort_order as f64),
            JsValue::from_f64(quest_id as f64),
        ])?];

    if renamed {
        stmts.push(
            db.prepare(
                "UPDATE activity_logs SET item_name = ?1 WHERE entry_type = 'quest' AND item_name = ?2",
            )
            .bind(&[JsValue::from_str(name), JsValue::from_str(&existing.name)])?,
        );
    }

    db.batch(stmts).await?;

    let mut msg = if renamed {
        format!(
            "Renamed quest \"{}\" to \"{name}\" and updated historical quest logs.",
            existing.name
        )
    } else {
        format!("Updated quest \"{name}\".")
    };
    if (existing.quest_type == "variable" || quest_type == "variable")
        && (quest_type != existing.quest_type || sort_order != existing.sort_order)
    {
        msg.push_str(" Today's 4 deterministic variable quests have reshuffled.");
    }

    render_admin(&ctx, db, user, Some(msg), "ok").await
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
    let raw_kind = form
        .get("kind")
        .map(String::as_str)
        .unwrap_or("active_streak");
    let target_kind = match raw_kind {
        "streak" => NotificationKind::ActiveStreak,
        "win" => NotificationKind::WinnerSolo,
        "combined" => NotificationKind::WinnerSubGoal,
        other => NotificationKind::from_key(other).unwrap_or(NotificationKind::ActiveStreak),
    };
    let kind = target_kind.key();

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
    let templates = load_notification_template_for_kind(db, target_kind)
        .await
        .unwrap_or_default();
    let copy = match target_kind {
        NotificationKind::ActiveStreak => build_streak_reminder_copy(
            &today,
            target.id,
            (goal * 0.4).round(),
            goal,
            target.current_streak.max(3),
            &templates,
        ),
        NotificationKind::FreshGoal => {
            build_streak_reminder_copy(&today, target.id, (goal * 0.4).round(), goal, 0, &templates)
        }
        NotificationKind::WinnerSolo => build_winner_copy(
            &today,
            target.id,
            goal + 180.0,
            goal,
            target.current_streak,
            &[],
            true,
            &templates,
        ),
        NotificationKind::WinnerTie => build_winner_copy(
            &today,
            target.id,
            goal + 180.0,
            goal,
            target.current_streak,
            &["Oliver".to_string()],
            true,
            &templates,
        ),
        NotificationKind::WinnerSubGoal => build_winner_copy(
            &today,
            target.id,
            (goal * 0.65).round(),
            goal,
            target.current_streak.max(3),
            &[],
            false,
            &templates,
        ),
        NotificationKind::Overtake => build_overtake_copy(
            &today,
            "Oliver",
            target.id,
            goal + 120.0,
            goal + 85.0,
            &templates,
        ),
        NotificationKind::Sniper => {
            let sample_target = SniperTarget {
                athlete_id: target.id,
                rank: 2,
                your_points: goal + 250.0,
                leader_points: goal + 420.0,
                gap_points: 170.0,
            };
            build_sniper_copy(
                &today,
                &sample_target,
                "Oliver",
                false,
                Some(("Pull-ups", 12)),
                &templates,
            )
        }
        NotificationKind::PeerNudge => build_peer_nudge_copy(
            &today,
            "Oliver",
            target.id,
            (goal * 0.4).round(),
            goal,
            target.current_streak.max(3),
            &templates,
        ),
        NotificationKind::WrappedLaunch => {
            build_wrapped_launch_copy("2026 Wrapped", "test-wrapped", true, &templates)
        }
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
            badge: copy.badge,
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

pub async fn post_admin_save_push_template(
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
    let Some(kind) = form.get("kind").and_then(|k| NotificationKind::from_key(k)) else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Unknown notification type.".into()),
            "error",
        )
        .await;
    };
    let raw = form.get("variants").map(String::as_str).unwrap_or("");
    let variants = match parse_variants_textarea(raw) {
        Ok(v) => v,
        Err(err) => {
            return render_admin(
                &ctx,
                db,
                user,
                Some(format!("{} not saved: {err}", kind.label())),
                "error",
            )
            .await;
        }
    };
    save_notification_template(db, kind, &variants, &now_utc_iso()).await?;
    render_admin(
        &ctx,
        db,
        user,
        Some(format!(
            "Saved {} custom variant(s) for \"{}\".",
            variants.len(),
            kind.label()
        )),
        "ok",
    )
    .await
}

pub async fn post_admin_reset_push_template(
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
    let Some(kind) = form.get("kind").and_then(|k| NotificationKind::from_key(k)) else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Unknown notification type.".into()),
            "error",
        )
        .await;
    };
    reset_notification_template(db, kind).await?;
    render_admin(
        &ctx,
        db,
        user,
        Some(format!("Reset \"{}\" back to default copy.", kind.label())),
        "ok",
    )
    .await
}

async fn enqueue_wrapped_live_push(
    env: &Env,
    db: &D1Database,
    title: &str,
    slug: &str,
) -> std::result::Result<usize, String> {
    if load_vapid_config(env).is_none() {
        return Ok(0);
    }
    let active_athletes = list_athletes(db, true)
        .await
        .map_err(|e| format!("Failed to load athletes: {e}"))?;
    let ids: Vec<i64> = active_athletes.iter().map(|a| a.id).collect();
    let subs = list_subscriptions_for_athletes(db, &ids)
        .await
        .map_err(|e| format!("Failed to load subscriptions: {e}"))?;
    if subs.is_empty() {
        return Ok(0);
    }
    let templates = load_notification_template_for_kind(db, NotificationKind::WrappedLaunch)
        .await
        .unwrap_or_default();
    let copy = build_wrapped_launch_copy(title, slug, false, &templates);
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
            ttl_secs: 24 * 3600,
            urgency: copy.urgency.to_string(),
            badge: copy.badge,
        })
        .collect();
    enqueue_push_jobs(env, jobs)
        .await
        .map_err(|e| e.to_string())
}

pub async fn post_admin_create_wrapped(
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

    let title = form
        .get("title")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Tournament Wrapped");
    let subtitle = form
        .get("subtitle")
        .map(|s| s.trim())
        .unwrap_or("Your tournament review in points, streaks & PRs");
    let period_start = form.get("period_start").map(|s| s.trim()).unwrap_or("");
    let period_end = form.get("period_end").map(|s| s.trim()).unwrap_or("");
    let mode = form.get("mode").map(String::as_str).unwrap_or("test");
    let status = if mode == "live" { "live" } else { "test" };
    let send_push = status == "live" && form.get("send_push").map(|v| v == "1").unwrap_or(false);

    if !is_valid_ymd(period_start) || !is_valid_ymd(period_end) {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Invalid start or end date (expected YYYY-MM-DD).".into()),
            "error",
        )
        .await;
    }
    if period_start > period_end {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Period start date must be on or before period end date.".into()),
            "error",
        )
        .await;
    }

    let (_id, slug, athlete_count) = create_wrapped_edition(
        db,
        title,
        subtitle,
        period_start,
        period_end,
        status,
        Some(user.sub.as_str()),
    )
    .await?;

    let mut msg = if status == "live" {
        format!(
            "Published \"{title}\" LIVE ({period_start} – {period_end}, {athlete_count} athlete snapshots). Homepage banner is now active for all players (/wrapped/{slug})."
        )
    } else {
        format!(
            "Triggered TEST PREVIEW \"{title}\" ({period_start} – {period_end}, {athlete_count} athlete snapshots). Organizer-only test banner is now active on / (/wrapped/{slug})."
        )
    };

    if send_push {
        match enqueue_wrapped_live_push(env, db, title, &slug).await {
            Ok(n) if n > 0 => msg.push_str(&format!(" Queued {n} launch push notification(s).")),
            Ok(_) => msg.push_str(" No subscribed devices to notify."),
            Err(err) => msg.push_str(&format!(" Push notification error: {err}.")),
        }
    }

    render_admin(&ctx, db, user, Some(msg), "ok").await
}

pub async fn post_admin_regenerate_wrapped(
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
    let Ok(edition_id) = id_str.parse::<i64>() else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Invalid wrapped edition ID.".into()),
            "error",
        )
        .await;
    };

    match regenerate_wrapped_edition(db, edition_id).await? {
        Some(count) => {
            render_admin(
                &ctx,
                db,
                user,
                Some(format!(
                    "Regenerated wrapped snapshots for edition #{edition_id} ({count} athletes)."
                )),
                "ok",
            )
            .await
        }
        None => {
            render_admin(
                &ctx,
                db,
                user,
                Some("Wrapped edition not found.".into()),
                "error",
            )
            .await
        }
    }
}

pub async fn post_admin_wrapped_status(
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
    let Ok(edition_id) = id_str.parse::<i64>() else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Invalid wrapped edition ID.".into()),
            "error",
        )
        .await;
    };

    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let new_status = form.get("status").map(String::as_str).unwrap_or("");
    let send_push =
        new_status == "live" && form.get("send_push").map(|v| v == "1").unwrap_or(false);

    let Some(updated) = set_wrapped_edition_status(db, edition_id, new_status).await? else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Wrapped edition not found or invalid status.".into()),
            "error",
        )
        .await;
    };

    let mut msg = match updated.status.as_str() {
        "live" => format!(
            "Published \"{}\" LIVE — homepage banner is now visible to all players.",
            updated.title
        ),
        "test" => format!(
            "Moved \"{}\" to TEST PREVIEW — organizer-only banner active on /.",
            updated.title
        ),
        _ => format!(
            "Archived \"{}\" — homepage banner hidden (still accessible via /wrapped/{}).",
            updated.title, updated.slug
        ),
    };

    if send_push {
        match enqueue_wrapped_live_push(env, db, &updated.title, &updated.slug).await {
            Ok(n) if n > 0 => msg.push_str(&format!(" Queued {n} launch push notification(s).")),
            Ok(_) => msg.push_str(" No subscribed devices to notify."),
            Err(err) => msg.push_str(&format!(" Push notification error: {err}.")),
        }
    }

    render_admin(&ctx, db, user, Some(msg), "ok").await
}

pub async fn post_admin_wrapped_test_push(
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
    if load_vapid_config(env).is_none() {
        return render_admin(
            &ctx,
            db,
            user,
            Some("VAPID secrets are not configured.".into()),
            "error",
        )
        .await;
    }
    let Ok(edition_id) = id_str.parse::<i64>() else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Invalid wrapped edition ID.".into()),
            "error",
        )
        .await;
    };
    let Some(ed) = load_edition_by_id(db, edition_id).await? else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Wrapped edition not found.".into()),
            "error",
        )
        .await;
    };
    let Some(my_athlete) = user.athlete.as_ref() else {
        return render_admin(
            &ctx,
            db,
            user,
            Some(
                "Link your organizer account to an athlete profile to receive a test push.".into(),
            ),
            "error",
        )
        .await;
    };
    let subs = list_subscriptions_for_athlete(db, my_athlete.id).await?;
    if subs.is_empty() {
        return render_admin(
            &ctx,
            db,
            user,
            Some(format!(
                "{} has no active browser push subscriptions yet.",
                my_athlete.display_name
            )),
            "error",
        )
        .await;
    }

    let templates = load_notification_template_for_kind(db, NotificationKind::WrappedLaunch)
        .await
        .unwrap_or_default();
    let copy = build_wrapped_launch_copy(&ed.title, &ed.slug, true, &templates);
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
            tag: format!("ft-test-wrapped-{}", ed.id),
            ttl_secs: 300,
            urgency: copy.urgency.to_string(),
            badge: copy.badge,
        })
        .collect();

    match enqueue_push_jobs(env, jobs).await {
        Ok(n) => {
            render_admin(
                &ctx,
                db,
                user,
                Some(format!(
                    "Queued {n} test Wrapped push notification(s) to {} for \"{}\".",
                    my_athlete.display_name, ed.title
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
                Some(format!("Failed to enqueue test Wrapped push: {err}")),
                "error",
            )
            .await
        }
    }
}

pub async fn post_admin_delete_wrapped(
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
    let Ok(edition_id) = id_str.parse::<i64>() else {
        return render_admin(
            &ctx,
            db,
            user,
            Some("Invalid wrapped edition ID.".into()),
            "error",
        )
        .await;
    };
    delete_wrapped_edition(db, edition_id).await?;
    render_admin(
        &ctx,
        db,
        user,
        Some(format!("Deleted wrapped edition #{edition_id}.")),
        "ok",
    )
    .await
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
        .prepare("SELECT tournament_date, winner_athlete_ids, winner_points, processed_at, win_processed_at, streak_processed_at FROM daily_rollovers WHERE (win_processed_at IS NOT NULL OR streak_processed_at IS NOT NULL) ORDER BY tournament_date DESC")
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

pub fn is_locked_quest_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower == "full body athlete" || (lower.contains("beat") && lower.contains("max"))
}

pub fn validate_quest_edit(
    existing_name: &str,
    new_name: &str,
    description: &str,
    points: i64,
) -> std::result::Result<bool, String> {
    let new_name = new_name.trim();
    let description = description.trim();
    if new_name.is_empty() || description.is_empty() || points <= 0 {
        return Err("Name, description, and positive points are required.".to_string());
    }
    if is_locked_quest_name(existing_name) && new_name != existing_name {
        return Err(format!(
            "Quest \"{existing_name}\" is linked to live app tracking and cannot be renamed."
        ));
    }
    Ok(new_name != existing_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_locked_quest_name() {
        assert!(is_locked_quest_name("Full Body Athlete"));
        assert!(is_locked_quest_name("Beat a Max"));
        assert!(is_locked_quest_name("Beat a Max (Core)"));
        assert!(is_locked_quest_name("beat a max"));

        assert!(!is_locked_quest_name("Daily Stretch"));
        assert!(!is_locked_quest_name("Walk 5k"));
        assert!(!is_locked_quest_name("Cold Shower"));
    }

    #[test]
    fn test_validate_quest_edit() {
        assert!(validate_quest_edit("Full Body Athlete", "Full Body", "Hit all 4", 500).is_err());
        assert!(validate_quest_edit("Beat a Max", "New PR", "Beat any core max", 1000).is_err());

        assert_eq!(
            validate_quest_edit("Full Body Athlete", "Full Body Athlete", "Hit all 4", 500),
            Ok(false)
        );
        assert_eq!(
            validate_quest_edit("Beat a Max", "Beat a Max", "Beat any core max", 1000),
            Ok(false)
        );

        assert!(validate_quest_edit("Daily Stretch", "", "Stretch 10m", 150).is_err());
        assert!(validate_quest_edit("Daily Stretch", "Daily Stretch", "", 150).is_err());
        assert!(validate_quest_edit("Daily Stretch", "Daily Stretch", "Stretch 10m", 0).is_err());
        assert!(validate_quest_edit("Daily Stretch", "Daily Stretch", "Stretch 10m", -10).is_err());

        assert_eq!(
            validate_quest_edit("Daily Stretch", "Mobility 10m", "Mobility routine", 200),
            Ok(true)
        );
        assert_eq!(
            validate_quest_edit("Daily Stretch", "Daily Stretch", "Updated desc", 200),
            Ok(false)
        );
    }
}

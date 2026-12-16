use crate::auth::AuthUser;
use crate::cron::run_rollover_for_date;
use crate::db::{
    fmt_num, is_valid_ymd, list_athletes, now_utc_iso, opt_str_js, yesterday_berlin, AthleteRow,
    QuestRow,
};
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use fitness_scoring::CORE_EXERCISE_NAMES;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Headers, Request, Response, Result};

#[derive(Debug, Clone, Deserialize, Serialize)]
struct RolloverRow {
    tournament_date: String,
    winner_athlete_ids: String,
    winner_points: f64,
    processed_at: String,
}

#[derive(Debug, Clone)]
pub struct RolloverView {
    pub tournament_date: String,
    pub winner_names: String,
    pub winner_points_fmt: String,
}

#[derive(Template)]
#[template(path = "admin.html")]
struct AdminTemplate {
    nav: NavContext,
    athletes: Vec<AthleteRow>,
    quests: Vec<QuestRow>,
    rollovers: Vec<RolloverView>,
    default_rollover_date: String,
    flash_msg: Option<String>,
    flash_kind: String,
}

fn require_organizer(user: &AuthUser) -> std::result::Result<(), Response> {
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
    db: &D1Database,
    user: &AuthUser,
    flash_msg: Option<String>,
    flash_kind: &str,
) -> Result<Response> {
    let athletes = list_athletes(db, false).await?;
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
            "SELECT tournament_date, winner_athlete_ids, winner_points, processed_at \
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
                winner_points_fmt: fmt_num(r.winner_points),
            }
        })
        .collect();

    let tpl = AdminTemplate {
        nav: NavContext::from_user(user, "admin"),
        athletes,
        quests,
        rollovers,
        default_rollover_date: yesterday_berlin(),
        flash_msg,
        flash_kind: flash_kind.to_string(),
    };
    render_html(&tpl, 200)
}

pub async fn get_admin(db: &D1Database, user: &AuthUser) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    render_admin(db, user, None, "ok").await
}

pub async fn post_add_athlete(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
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
        return render_admin(db, user, Some("Display name is required.".into()), "error").await;
    }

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
        let mut stmts: Vec<D1PreparedStatement> = Vec::new();
        for ex in CORE_EXERCISE_NAMES {
            stmts.push(
                db.prepare(
                    "INSERT OR IGNORE INTO athlete_maxes (athlete_id, exercise, max_reps, updated_at) VALUES (?1, ?2, NULL, ?3)",
                )
                .bind(&[
                    JsValue::from_f64(aid as f64),
                    JsValue::from_str(ex),
                    JsValue::from_str(&now_iso),
                ])?,
            );
        }
        db.batch(stmts).await?;
    }

    render_admin(
        db,
        user,
        Some(format!("Added athlete \"{display_name}\".")),
        "ok",
    )
    .await
}

pub async fn post_update_athlete(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let athlete_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid athlete id".into()))?;
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let kanidm_username = form
        .get("kanidm_username")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let is_active: i64 = if form.contains_key("is_active") { 1 } else { 0 };
    let clear_sub = form.contains_key("clear_sub");

    if clear_sub {
        db.prepare(
            "UPDATE athletes SET kanidm_username = ?1, kanidm_sub = NULL, is_active = ?2 WHERE id = ?3",
        )
        .bind(&[
            opt_str_js(kanidm_username),
            JsValue::from_f64(is_active as f64),
            JsValue::from_f64(athlete_id as f64),
        ])?
        .run()
        .await?;
    } else {
        db.prepare("UPDATE athletes SET kanidm_username = ?1, is_active = ?2 WHERE id = ?3")
            .bind(&[
                opt_str_js(kanidm_username),
                JsValue::from_f64(is_active as f64),
                JsValue::from_f64(athlete_id as f64),
            ])?
            .run()
            .await?;
    }

    render_admin(
        db,
        user,
        Some(format!("Updated athlete #{athlete_id}.")),
        "ok",
    )
    .await
}

pub async fn post_add_quest(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let name = form.get("name").map(|s| s.trim()).unwrap_or("");
    let description = form.get("description").map(|s| s.trim()).unwrap_or("");
    let points: i64 = form
        .get("points")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let guide_url = form
        .get("guide_url")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let quest_type = match form.get("quest_type").map(String::as_str) {
        Some("variable") => "variable",
        _ => "fixed",
    };
    let repeatable: i64 = if form.contains_key("repeatable") { 1 } else { 0 };

    if name.is_empty() || description.is_empty() || points <= 0 {
        return render_admin(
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

    render_admin(db, user, Some(format!("Added quest \"{name}\".")), "ok").await
}

pub async fn post_toggle_quest(
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let quest_id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid quest id".into()))?;
    db.prepare("UPDATE quests SET is_active = 1 - is_active WHERE id = ?1")
        .bind(&[JsValue::from_f64(quest_id as f64)])?
        .run()
        .await?;
    render_admin(
        db,
        user,
        Some(format!("Toggled quest #{quest_id}.")),
        "ok",
    )
    .await
}

pub async fn post_manual_rollover(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if let Err(resp) = require_organizer(user) {
        return Ok(resp);
    }
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let date = form
        .get("tournament_date")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(yesterday_berlin);

    if !is_valid_ymd(&date) {
        return render_admin(db, user, Some("Invalid date format.".into()), "error").await;
    }

    let summary = run_rollover_for_date(db, &date).await?;
    let msg = if summary.already_processed {
        format!("Rollover for {date} was already processed.")
    } else if summary.winner_names.is_empty() {
        format!("Processed rollover for {date} (no activity logged).")
    } else {
        format!(
            "Processed rollover for {}: winner(s) {} ({} pts), {} goal(s) met.",
            date,
            summary.winner_names.join(", "),
            fmt_num(summary.winner_points),
            summary.goals_met_count
        )
    };
    render_admin(db, user, Some(msg), "ok").await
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
        .prepare("SELECT tournament_date, winner_athlete_ids, winner_points, processed_at FROM daily_rollovers ORDER BY tournament_date DESC")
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
        deleted_at: Option<String>,
    }
    let logs = db
        .prepare(
            "SELECT id, logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, deleted_at FROM activity_logs ORDER BY id ASC",
        )
        .all()
        .await?
        .results::<ExportLog>()?;

    let payload = serde_json::json!({
        "exported_at": now_utc_iso(),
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

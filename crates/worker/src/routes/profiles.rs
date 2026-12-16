use crate::auth::AuthUser;
use crate::db::{
    fmt_num, get_athlete_maxes, list_athletes, now_utc_iso, opt_f64_js, today_berlin, AthleteRow,
};
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use fitness_scoring::CORE_EXERCISE_NAMES;
use serde::Deserialize;
use std::collections::HashMap;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Request, Response, Result};

#[derive(Debug, Clone)]
pub struct ProfileRowView {
    pub display_name: String,
    pub wins: i64,
    pub daily_goals_met: i64,
    pub current_streak: i64,
    pub max_cells: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct EditableMaxField {
    pub exercise: &'static str,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
struct MaxLogDbRow {
    display_name: String,
    exercise: String,
    max_reps: f64,
    logged_at: String,
}

#[derive(Debug, Clone)]
pub struct MaxLogView {
    pub display_name: String,
    pub exercise: String,
    pub max_reps_fmt: String,
    pub logged_at_short: String,
}

#[derive(Template)]
#[template(path = "profiles.html")]
struct ProfilesTemplate {
    nav: NavContext,
    core_exercises: Vec<&'static str>,
    profiles: Vec<ProfileRowView>,
    max_logs: Vec<MaxLogView>,
    editable_athletes: Vec<AthleteRow>,
    edit_athlete_id: i64,
    edit_athlete_name: String,
    edit_fields: Vec<EditableMaxField>,
    can_edit_any: bool,
    beaten_exercises: Vec<String>,
    beat_max_quest_id: Option<i64>,
    flash_msg: Option<String>,
    flash_kind: String,
}

async fn render_profiles_page(
    db: &D1Database,
    user: &AuthUser,
    edit_athlete_id_override: Option<i64>,
    beaten_exercises: Vec<String>,
    flash_msg: Option<String>,
    flash_kind: &str,
) -> Result<Response> {
    let athletes = list_athletes(db, true).await?;
    let maxes = get_athlete_maxes(db, &athletes).await?;
    let maxes_map: HashMap<i64, &HashMap<String, Option<f64>>> =
        maxes.iter().map(|m| (m.athlete_id, &m.maxes)).collect();

    let profiles: Vec<ProfileRowView> = athletes
        .iter()
        .map(|a| {
            let am = maxes_map.get(&a.id);
            let max_cells = CORE_EXERCISE_NAMES
                .iter()
                .map(|ex| match am.and_then(|m| m.get(*ex).copied().flatten()) {
                    Some(v) => fmt_num(v),
                    None => "—".to_string(),
                })
                .collect();
            ProfileRowView {
                display_name: a.display_name.clone(),
                wins: a.wins,
                daily_goals_met: a.daily_goals_met,
                current_streak: a.current_streak,
                max_cells,
            }
        })
        .collect();

    let max_log_rows = db
        .prepare(
            "SELECT a.display_name, m.exercise, m.max_reps, m.logged_at \
             FROM max_logs m JOIN athletes a ON a.id = m.athlete_id \
             ORDER BY m.logged_at DESC, m.id DESC LIMIT 40",
        )
        .all()
        .await?
        .results::<MaxLogDbRow>()?;
    let max_logs: Vec<MaxLogView> = max_log_rows
        .into_iter()
        .map(|r| MaxLogView {
            display_name: r.display_name,
            exercise: r.exercise,
            max_reps_fmt: fmt_num(r.max_reps),
            logged_at_short: r.logged_at.get(..10).unwrap_or(&r.logged_at).to_string(),
        })
        .collect();

    let edit_athlete_id = if user.is_organizer {
        edit_athlete_id_override
            .filter(|id| athletes.iter().any(|a| a.id == *id))
            .or_else(|| user.athlete.as_ref().map(|a| a.id))
            .or_else(|| athletes.first().map(|a| a.id))
            .unwrap_or(1)
    } else {
        user.athlete.as_ref().map(|a| a.id).unwrap_or(0)
    };

    let edit_athlete_name = athletes
        .iter()
        .find(|a| a.id == edit_athlete_id)
        .map(|a| a.display_name.clone())
        .unwrap_or_else(|| "Unlinked".to_string());

    let edit_fields: Vec<EditableMaxField> = CORE_EXERCISE_NAMES
        .iter()
        .map(|ex| {
            let val = maxes_map
                .get(&edit_athlete_id)
                .and_then(|m| m.get(*ex).copied().flatten())
                .map(fmt_num)
                .unwrap_or_default();
            EditableMaxField {
                exercise: ex,
                value: val,
            }
        })
        .collect();

    #[derive(Deserialize)]
    struct IdRow {
        id: i64,
    }
    let beat_max_quest_id = db
        .prepare("SELECT id FROM quests WHERE name LIKE 'Beat a Max%' AND is_active = 1 LIMIT 1")
        .all()
        .await?
        .results::<IdRow>()?
        .into_iter()
        .next()
        .map(|r| r.id);

    let tpl = ProfilesTemplate {
        nav: NavContext::from_user(user, "profiles"),
        core_exercises: CORE_EXERCISE_NAMES.to_vec(),
        profiles,
        max_logs,
        editable_athletes: athletes,
        edit_athlete_id,
        edit_athlete_name,
        edit_fields,
        can_edit_any: user.is_organizer,
        beaten_exercises,
        beat_max_quest_id,
        flash_msg,
        flash_kind: flash_kind.to_string(),
    };
    render_html(&tpl, 200)
}

pub async fn get_profiles(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let selected = req
        .url()
        .ok()
        .and_then(|u| {
            u.query_pairs()
                .find(|(k, _)| k == "athlete_id")
                .and_then(|(_, v)| v.parse::<i64>().ok())
        });
    render_profiles_page(db, user, selected, vec![], None, "ok").await
}

pub async fn post_update_maxes(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let target_id: i64 = form
        .get("athlete_id")
        .and_then(|s| s.parse().ok())
        .or_else(|| user.athlete.as_ref().map(|a| a.id))
        .unwrap_or(0);

    let is_own = user.athlete.as_ref().map(|a| a.id) == Some(target_id);
    if !user.is_organizer && !is_own {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "You can only update your own max reps.",
        );
    }

    let athletes = list_athletes(db, true).await?;
    let Some(athlete) = athletes.iter().find(|a| a.id == target_id) else {
        return render_error(Some(user), 404, "Not Found", "Athlete not found.");
    };

    let current_maxes = get_athlete_maxes(db, std::slice::from_ref(athlete)).await?;
    let prev_map = &current_maxes[0].maxes;

    let now_iso = now_utc_iso();
    let mut stmts: Vec<D1PreparedStatement> = Vec::new();
    let mut beaten = Vec::new();
    let mut updated_count = 0usize;

    for (idx, ex) in CORE_EXERCISE_NAMES.iter().enumerate() {
        let key = format!("max_{idx}");
        let raw = form.get(&key).map(|s| s.trim()).unwrap_or("");
        let new_val: Option<f64> = if raw.is_empty() {
            None
        } else {
            match raw.parse::<f64>() {
                Ok(v) if v > 0.0 && v.is_finite() => Some(v),
                _ => {
                    return render_profiles_page(
                        db,
                        user,
                        Some(target_id),
                        vec![],
                        Some(format!("Invalid max value for {ex}. Leave blank or enter a positive number.")),
                        "error",
                    )
                    .await;
                }
            }
        };

        let old_val = prev_map.get(*ex).copied().flatten();
        let changed = match (old_val, new_val) {
            (None, None) => false,
            (Some(a), Some(b)) => (a - b).abs() > 1e-6,
            _ => true,
        };

        if changed {
            updated_count += 1;
            stmts.push(
                db.prepare(
                    "INSERT INTO athlete_maxes (athlete_id, exercise, max_reps, updated_at) \
                     VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT(athlete_id, exercise) DO UPDATE SET max_reps = ?3, updated_at = ?4",
                )
                .bind(&[
                    JsValue::from_f64(target_id as f64),
                    JsValue::from_str(ex),
                    opt_f64_js(new_val),
                    JsValue::from_str(&now_iso),
                ])?,
            );

            if let Some(nv) = new_val {
                stmts.push(
                    db.prepare(
                        "INSERT INTO max_logs (athlete_id, exercise, max_reps, logged_at) VALUES (?1, ?2, ?3, ?4)",
                    )
                    .bind(&[
                        JsValue::from_f64(target_id as f64),
                        JsValue::from_str(ex),
                        JsValue::from_f64(nv),
                        JsValue::from_str(&now_iso),
                    ])?,
                );
                if old_val.map(|ov| nv > ov).unwrap_or(false) {
                    beaten.push(format!("{ex} ({} → {})", fmt_num(old_val.unwrap()), fmt_num(nv)));
                }
            }
        }
    }

    if !stmts.is_empty() {
        db.batch(stmts).await?;
    }

    let flash = if updated_count == 0 {
        "No changes detected.".to_string()
    } else {
        format!("Updated {} max(es) for {}.", updated_count, athlete.display_name)
    };
    let _ = today_berlin();

    render_profiles_page(
        db,
        user,
        Some(target_id),
        beaten,
        Some(flash),
        "ok",
    )
    .await
}

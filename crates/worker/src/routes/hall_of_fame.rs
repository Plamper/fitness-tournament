use crate::auth::AuthUser;
use crate::db::{list_athletes, now_utc_iso, today_berlin, AthleteRow};
use crate::routes::arena::ArenaHofRunDisplayView;
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use fitness_arena::service::load_arena_hall_of_fame;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use wasm_bindgen::JsValue;
use worker::{D1Database, Request, Response, Result};

#[derive(Debug, Clone, Deserialize)]
struct HofDbRow {
    id: i64,
    category: String,
    title: String,
    athlete_name: String,
    achieved_date: String,
    result_text: String,
}

#[derive(Debug, Clone)]
pub struct HofRowView {
    pub id: i64,
    pub athlete_name: String,
    pub achieved_date: String,
    pub result_text: String,
    pub is_top: bool,
}

#[derive(Debug, Clone)]
pub struct TrophyGroup {
    pub title: String,
    pub entries: Vec<HofRowView>,
}

#[derive(Template)]
#[template(path = "hall_of_fame.html")]
struct HallOfFameTemplate {
    nav: NavContext,
    challenges_logged: usize,
    challenge_types: usize,
    skill_unlocks: usize,
    record_holders: usize,
    challenge_groups: Vec<TrophyGroup>,
    skill_groups: Vec<TrophyGroup>,
    arena_hof_runs: Vec<ArenaHofRunDisplayView>,
    athletes: Vec<AthleteRow>,
    today: String,
    is_organizer: bool,
    flash_msg: Option<String>,
}

fn parse_sort_score(s: &str) -> Option<f64> {
    s.replace(',', "").trim().parse::<f64>().ok()
}

async fn render_hof(
    db: &D1Database,
    user: &AuthUser,
    flash_msg: Option<String>,
) -> Result<Response> {
    let rows = db
        .prepare(
            "SELECT h.id, h.category, h.title, a.display_name AS athlete_name, h.achieved_date, h.result_text \
             FROM hall_of_fame_entries h JOIN athletes a ON a.id = h.athlete_id \
             ORDER BY h.achieved_date DESC, h.id DESC",
        )
        .all()
        .await?
        .results::<HofDbRow>()?;

    let mut challenges_logged = 0usize;
    let mut skill_unlocks = 0usize;
    let mut holders = HashSet::new();
    let mut challenge_map: BTreeMap<String, Vec<HofDbRow>> = BTreeMap::new();
    let mut skill_map: BTreeMap<String, Vec<HofDbRow>> = BTreeMap::new();

    for r in rows {
        holders.insert(r.athlete_name.clone());
        if r.category == "challenge" {
            challenges_logged += 1;
            challenge_map.entry(r.title.clone()).or_default().push(r);
        } else {
            skill_unlocks += 1;
            skill_map.entry(r.title.clone()).or_default().push(r);
        }
    }

    let challenge_types = challenge_map.len();

    let challenge_groups: Vec<TrophyGroup> = challenge_map
        .into_iter()
        .map(|(title, mut list)| {
            list.sort_by(|a, b| {
                let sa = parse_sort_score(&a.result_text);
                let sb = parse_sort_score(&b.result_text);
                match (sb, sa) {
                    (Some(vb), Some(va)) => vb.total_cmp(&va),
                    _ => b.achieved_date.cmp(&a.achieved_date),
                }
            });
            let entries = list
                .into_iter()
                .enumerate()
                .map(|(idx, r)| HofRowView {
                    id: r.id,
                    athlete_name: r.athlete_name,
                    achieved_date: r.achieved_date,
                    result_text: r.result_text,
                    is_top: idx == 0,
                })
                .collect();
            TrophyGroup { title, entries }
        })
        .collect();

    let skill_groups: Vec<TrophyGroup> = skill_map
        .into_iter()
        .map(|(title, mut list)| {
            list.sort_by(|a, b| {
                let sa = parse_sort_score(&a.result_text).unwrap_or(0.0);
                let sb = parse_sort_score(&b.result_text).unwrap_or(0.0);
                sb.total_cmp(&sa)
                    .then_with(|| a.achieved_date.cmp(&b.achieved_date))
            });
            let entries = list
                .into_iter()
                .enumerate()
                .map(|(idx, r)| HofRowView {
                    id: r.id,
                    athlete_name: r.athlete_name,
                    achieved_date: r.achieved_date,
                    result_text: r.result_text,
                    is_top: idx == 0,
                })
                .collect();
            TrophyGroup { title, entries }
        })
        .collect();

    let arena_hof_runs: Vec<ArenaHofRunDisplayView> = load_arena_hall_of_fame(db)
        .await
        .unwrap_or_default()
        .iter()
        .map(ArenaHofRunDisplayView::from_hof_dto)
        .collect();
    let athletes = list_athletes(db, true).await?;
    let nav = NavContext::load_for_user(db, user, "hof", None).await?;
    let tpl = HallOfFameTemplate {
        nav,
        challenges_logged,
        challenge_types,
        skill_unlocks,
        record_holders: holders.len(),
        challenge_groups,
        skill_groups,
        arena_hof_runs,
        athletes,
        today: today_berlin(),
        is_organizer: user.is_organizer,
        flash_msg,
    };
    render_html(&tpl, 200)
}

pub async fn get_hall_of_fame(db: &D1Database, user: &AuthUser) -> Result<Response> {
    render_hof(db, user, None).await
}

pub async fn post_hall_of_fame(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    if !user.is_organizer {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "Only organizers can add Hall of Fame entries.",
        );
    }

    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let category = match form.get("category").map(String::as_str) {
        Some("skill") => "skill",
        _ => "challenge",
    };
    let title = form.get("title").map(|s| s.trim()).unwrap_or("");
    let athlete_id: i64 = form
        .get("athlete_id")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let achieved_date = form
        .get("achieved_date")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(today_berlin);
    let result_text = form.get("result_text").map(|s| s.trim()).unwrap_or("");

    if title.is_empty() || athlete_id <= 0 {
        return render_hof(db, user, Some("Title and athlete are required.".into())).await;
    }

    let now_iso = now_utc_iso();
    db.prepare(
        "INSERT INTO hall_of_fame_entries (category, title, athlete_id, achieved_date, result_text, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(&[
        JsValue::from_str(category),
        JsValue::from_str(title),
        JsValue::from_f64(athlete_id as f64),
        JsValue::from_str(&achieved_date),
        JsValue::from_str(result_text),
        JsValue::from_str(&now_iso),
    ])?
    .run()
    .await?;

    render_hof(
        db,
        user,
        Some(format!("Added \"{title}\" to Hall of Fame.")),
    )
    .await
}

pub async fn delete_hall_of_fame(
    db: &D1Database,
    user: &AuthUser,
    id_str: &str,
) -> Result<Response> {
    if !user.is_organizer {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "Only organizers can remove Hall of Fame entries.",
        );
    }
    let id: i64 = id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid entry id".into()))?;
    db.prepare("DELETE FROM hall_of_fame_entries WHERE id = ?1")
        .bind(&[JsValue::from_f64(id as f64)])?
        .run()
        .await?;
    render_hof(db, user, Some(format!("Removed Hall of Fame entry #{id}."))).await
}

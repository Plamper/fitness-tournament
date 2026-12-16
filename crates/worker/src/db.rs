use chrono::{DateTime, Duration, NaiveDate, Utc};
use chrono_tz::Europe::Berlin;
use fitness_scoring::{
    compute_base_points, compute_live_streak, compute_personal_scalers,
    points_per_exercise_display, score_set, ymd_to_excel_serial, ALL_EXERCISE_NAMES,
    AthleteMaxes, CORE_EXERCISE_NAMES, DAILY_GOAL_POINTS,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use wasm_bindgen::JsValue;
use worker::{D1Database, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AthleteRow {
    pub id: i64,
    pub display_name: String,
    pub kanidm_sub: Option<String>,
    pub kanidm_username: Option<String>,
    pub is_active: i64,
    pub wins: i64,
    pub daily_goals_met: i64,
    pub current_streak: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AthleteMaxRow {
    pub athlete_id: i64,
    pub exercise: String,
    pub max_reps: Option<f64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct ActivityLogRow {
    pub id: i64,
    pub logged_at: String,
    pub tournament_date: String,
    pub athlete_id: i64,
    pub entry_type: String,
    pub item_name: String,
    pub reps: f64,
    pub modifiers: String,
    pub added_load_pct: f64,
    pub effective_reps: f64,
    pub created_by_sub: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestRow {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub points: i64,
    pub guide_url: Option<String>,
    pub quest_type: String,
    pub repeatable: i64,
    pub sort_order: i64,
    pub is_active: i64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
pub struct SessionRow {
    pub id_hash: String,
    pub kanidm_sub: String,
    pub kanidm_username: String,
    pub display_name: String,
    pub groups_json: String,
    pub expires_at: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct LeaderboardEntry {
    pub rank: usize,
    pub athlete_id: i64,
    pub display_name: String,
    pub points: f64,
    pub points_fmt: String,
    pub goal_met: bool,
}

#[derive(Debug, Clone)]
pub struct StreakEntry {
    pub athlete_id: i64,
    pub display_name: String,
    pub goal_met: bool,
    pub live_streak: i64,
}

#[derive(Debug, Clone)]
pub struct PivotRow {
    pub item_name: String,
    pub cells: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct MatrixRow {
    pub exercise: String,
    pub base_points_fmt: String,
    pub cells: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DashboardData {
    pub date: String,
    pub is_today: bool,
    pub active_athletes: Vec<AthleteRow>,
    pub leaderboard: Vec<LeaderboardEntry>,
    pub streaks: Vec<StreakEntry>,
    pub pivot_athletes: Vec<String>,
    pub pivot_rows: Vec<PivotRow>,
    pub matrix_athletes: Vec<String>,
    pub matrix_rows: Vec<MatrixRow>,
    pub my_today_points: f64,
    pub my_goal_pct: f64,
    pub my_goal_met: bool,
}

pub fn now_utc_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub fn today_berlin() -> String {
    Utc::now()
        .with_timezone(&Berlin)
        .format("%Y-%m-%d")
        .to_string()
}

pub fn yesterday_berlin() -> String {
    (Utc::now().with_timezone(&Berlin) - Duration::days(1))
        .format("%Y-%m-%d")
        .to_string()
}

#[allow(dead_code)]
pub fn date_to_excel_serial(ymd: &str) -> Option<i64> {
    let d = NaiveDate::parse_from_str(ymd, "%Y-%m-%d").ok()?;
    use chrono::Datelike;
    Some(ymd_to_excel_serial(d.year(), d.month(), d.day()))
}

pub fn is_valid_ymd(ymd: &str) -> bool {
    NaiveDate::parse_from_str(ymd, "%Y-%m-%d").is_ok()
}

pub fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else if (v * 10.0 - (v * 10.0).round()).abs() < 1e-6 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

#[allow(dead_code)]
pub fn opt_str_js(val: Option<&str>) -> JsValue {
    match val {
        Some(s) => JsValue::from_str(s),
        None => JsValue::NULL,
    }
}

#[allow(dead_code)]
pub fn opt_f64_js(val: Option<f64>) -> JsValue {
    match val {
        Some(v) => JsValue::from_f64(v),
        None => JsValue::NULL,
    }
}

pub async fn list_athletes(db: &D1Database, active_only: bool) -> Result<Vec<AthleteRow>> {
    let sql = if active_only {
        "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, created_at FROM athletes WHERE is_active = 1 ORDER BY id ASC"
    } else {
        "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, created_at FROM athletes ORDER BY id ASC"
    };
    db.prepare(sql).all().await?.results::<AthleteRow>()
}

pub async fn get_athlete_maxes(db: &D1Database, athletes: &[AthleteRow]) -> Result<Vec<AthleteMaxes>> {
    let rows = db
        .prepare("SELECT athlete_id, exercise, max_reps FROM athlete_maxes")
        .all()
        .await?
        .results::<AthleteMaxRow>()?;

    let mut by_athlete: HashMap<i64, HashMap<String, Option<f64>>> = HashMap::new();
    for r in rows {
        by_athlete
            .entry(r.athlete_id)
            .or_default()
            .insert(r.exercise, r.max_reps);
    }

    Ok(athletes
        .iter()
        .map(|a| {
            let mut maxes = by_athlete.remove(&a.id).unwrap_or_default();
            for core in CORE_EXERCISE_NAMES {
                maxes.entry(core.to_string()).or_insert(None);
            }
            AthleteMaxes {
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                maxes,
            }
        })
        .collect())
}

pub async fn get_logs_for_date(db: &D1Database, ymd: &str) -> Result<Vec<ActivityLogRow>> {
    db.prepare(
        "SELECT id, logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub \
         FROM activity_logs WHERE tournament_date = ?1 AND deleted_at IS NULL ORDER BY logged_at DESC, id DESC",
    )
    .bind(&[JsValue::from_str(ymd)])?
    .all()
    .await?
    .results::<ActivityLogRow>()
}

pub fn compute_day_points_by_athlete(
    logs: &[ActivityLogRow],
    athlete_maxes: &[AthleteMaxes],
) -> HashMap<i64, f64> {
    let base_points = compute_base_points(athlete_maxes);
    let scalers = compute_personal_scalers(athlete_maxes);
    let mut totals: HashMap<i64, f64> = HashMap::new();

    for log in logs {
        let pts = match log.entry_type.as_str() {
            "quest" | "challenge" => log.reps,
            _ => {
                let bp = base_points.get(&log.item_name).copied().unwrap_or(0.0);
                let sc = scalers
                    .get(&(log.athlete_id, log.item_name.clone()))
                    .copied()
                    .flatten()
                    .unwrap_or(0.0);
                log.effective_reps * bp * sc
            }
        };
        if pts > 0.0 {
            *totals.entry(log.athlete_id).or_insert(0.0) += pts;
        }
    }
    totals
}

pub async fn build_dashboard_data(
    db: &D1Database,
    date: &str,
    my_athlete_id: Option<i64>,
) -> Result<DashboardData> {
    let active_athletes = list_athletes(db, true).await?;
    let athlete_maxes = get_athlete_maxes(db, &active_athletes).await?;
    let logs = get_logs_for_date(db, date).await?;
    let points_by_id = compute_day_points_by_athlete(&logs, &athlete_maxes);

    // Leaderboard (athletes with > 0 points today, sorted descending)
    let mut lb_items: Vec<(&AthleteRow, f64)> = active_athletes
        .iter()
        .filter_map(|a| {
            let pts = points_by_id.get(&a.id).copied().unwrap_or(0.0);
            if pts > 0.0 {
                Some((a, pts))
            } else {
                None
            }
        })
        .collect();
    lb_items.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));

    let leaderboard: Vec<LeaderboardEntry> = lb_items
        .iter()
        .enumerate()
        .map(|(idx, (a, pts))| LeaderboardEntry {
            rank: idx + 1,
            athlete_id: a.id,
            display_name: a.display_name.clone(),
            points: *pts,
            points_fmt: fmt_num(*pts),
            goal_met: *pts >= DAILY_GOAL_POINTS,
        })
        .collect();

    // Streaks (sorted by live streak descending)
    let is_today = date == today_berlin();
    let mut streaks: Vec<StreakEntry> = active_athletes
        .iter()
        .map(|a| {
            let pts = points_by_id.get(&a.id).copied().unwrap_or(0.0);
            let (goal_met, live_streak) = if is_today {
                compute_live_streak(a.current_streak, pts)
            } else {
                (pts >= DAILY_GOAL_POINTS, a.current_streak)
            };
            StreakEntry {
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                goal_met,
                live_streak,
            }
        })
        .collect();
    streaks.sort_by(|a, b| {
        b.live_streak
            .cmp(&a.live_streak)
            .then_with(|| b.goal_met.cmp(&a.goal_met))
            .then_with(|| a.athlete_id.cmp(&b.athlete_id))
    });

    // Reps breakdown pivot (athletes who logged today as columns, sorted by today's points)
    let pivot_athletes: Vec<String> = leaderboard
        .iter()
        .map(|l| l.display_name.clone())
        .collect();
    let pivot_ids: Vec<i64> = leaderboard.iter().map(|l| l.athlete_id).collect();
    let mut pivot_map: BTreeMap<String, HashMap<i64, f64>> = BTreeMap::new();
    for log in &logs {
        let label = match log.entry_type.as_str() {
            "quest" => format!("Quest: {}", log.item_name),
            "challenge" => format!("Challenge: {}", log.item_name),
            _ => log.item_name.clone(),
        };
        *pivot_map
            .entry(label)
            .or_default()
            .entry(log.athlete_id)
            .or_insert(0.0) += log.reps;
    }
    let pivot_rows: Vec<PivotRow> = pivot_map
        .into_iter()
        .map(|(item_name, by_aid)| {
            let cells = pivot_ids
                .iter()
                .map(|aid| match by_aid.get(aid) {
                    Some(v) if *v > 0.0 => fmt_num(*v),
                    _ => "—".to_string(),
                })
                .collect();
            PivotRow { item_name, cells }
        })
        .collect();

    // Points per Exercise reference matrix
    let base_points = compute_base_points(&athlete_maxes);
    let scalers = compute_personal_scalers(&athlete_maxes);
    let matrix_athletes: Vec<String> = active_athletes
        .iter()
        .map(|a| a.display_name.clone())
        .collect();
    let matrix_rows: Vec<MatrixRow> = ALL_EXERCISE_NAMES
        .iter()
        .map(|ex| {
            let bp = base_points.get(*ex).copied().unwrap_or(0.0);
            let cells = active_athletes
                .iter()
                .map(|a| {
                    match scalers
                        .get(&(a.id, (*ex).to_string()))
                        .copied()
                        .flatten()
                    {
                        Some(sc) => fmt_num(points_per_exercise_display(bp, sc)),
                        None => "—".to_string(),
                    }
                })
                .collect();
            MatrixRow {
                exercise: (*ex).to_string(),
                base_points_fmt: fmt_num(bp),
                cells,
            }
        })
        .collect();

    let my_today_points = my_athlete_id
        .and_then(|id| points_by_id.get(&id).copied())
        .unwrap_or(0.0);
    let my_goal_pct = ((my_today_points / DAILY_GOAL_POINTS) * 100.0).min(100.0);
    let my_goal_met = my_today_points >= DAILY_GOAL_POINTS;

    Ok(DashboardData {
        date: date.to_string(),
        is_today,
        active_athletes,
        leaderboard,
        streaks,
        pivot_athletes,
        pivot_rows,
        matrix_athletes,
        matrix_rows,
        my_today_points,
        my_goal_pct,
        my_goal_met,
    })
}

pub fn compute_preview(
    athlete_id: i64,
    exercise: &str,
    reps: f64,
    sets: i64,
    modifiers: &[String],
    added_load_pct_bw: f64,
    athletes: &[AthleteMaxes],
) -> (f64, Option<f64>, Option<f64>, bool) {
    let breakdown = score_set(
        athlete_id,
        exercise,
        reps,
        modifiers,
        added_load_pct_bw,
        athletes,
    );
    let per_set = breakdown.points;
    let total = per_set.map(|p| p * (sets.max(1) as f64));
    (
        breakdown.effective_reps,
        per_set,
        total,
        breakdown.high_rep_bonus_applied,
    )
}

pub fn session_expiry_iso(days: i64) -> String {
    let exp: DateTime<Utc> = Utc::now() + Duration::days(days);
    exp.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Europe::Berlin;
use fitness_scoring::{
    compute_base_points, compute_live_streak_with_repair, compute_personal_scalers,
    parse_modifiers, points_per_exercise_display, score_set, ymd_to_excel_serial, AthleteMaxes,
    BasePointsMode, ExerciseConfig, ExerciseKind, ModifierConfig, MovementCategory, ScoringConfig,
    ScoringSettings, STREAK_REPAIR_POINTS,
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
    #[serde(default)]
    pub best_streak: i64,
    #[serde(default)]
    pub repairable_streak: i64,
    #[serde(default)]
    pub repair_expires_date: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AthleteLoadPrefs {
    pub bodyweight_kg: Option<f64>,
    pub load_input_mode: String,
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
    #[serde(default)]
    pub is_retroactive: i64,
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

#[derive(Debug, Clone)]
pub struct LeaderboardEntry {
    pub rank: usize,
    pub athlete_id: i64,
    pub display_name: String,
    pub points_fmt: String,
    pub goal_met: bool,
    pub is_me: bool,
    pub is_winner: bool,
    pub bar_pct: f64,
    pub gap_label: String,
    pub live_streak: i64,
    pub exercise_chips: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct FeedItem {
    pub time_hhmm: String,
    pub athlete_name: String,
    pub summary: String,
    pub points_fmt: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LastSetPrefill {
    pub exercise: String,
    pub sets: i64,
    pub reps: f64,
    pub added_load_pct: f64,
    pub modifiers: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct NavDailyStatus {
    pub today_points_fmt: String,
    pub daily_goal_fmt: String,
    pub remaining_fmt: String,
    pub goal_pct: f64,
    pub goal_met: bool,
    pub live_streak: i64,
    pub today_berlin: String,
}

#[derive(Debug, Clone)]
pub struct StreakRepairBannerView {
    pub broken_streak: i64,
    pub target_pts_fmt: String,
    pub cur_pts_fmt: String,
    pub remaining_fmt: String,
    pub pct: f64,
    pub repaired: bool,
    pub restored_streak: i64,
}

pub fn build_streak_repair_banner(broken_streak: i64, today_points: f64) -> StreakRepairBannerView {
    let repaired = today_points >= STREAK_REPAIR_POINTS;
    let (cur_display, remaining_display) = if repaired {
        (today_points, 0.0)
    } else {
        let cur = if today_points.round() >= STREAK_REPAIR_POINTS {
            STREAK_REPAIR_POINTS - 1.0
        } else {
            today_points
        };
        let rem = (STREAK_REPAIR_POINTS - today_points)
            .max(0.0)
            .round()
            .max(1.0);
        (cur, rem)
    };
    let pct = ((today_points / STREAK_REPAIR_POINTS) * 100.0).min(100.0);
    StreakRepairBannerView {
        broken_streak,
        target_pts_fmt: fmt_rounded(STREAK_REPAIR_POINTS),
        cur_pts_fmt: fmt_rounded(cur_display),
        remaining_fmt: fmt_rounded(remaining_display),
        pct,
        repaired,
        restored_streak: broken_streak + 2,
    }
}

impl NavDailyStatus {
    pub fn from_values_with_repair(
        today_points: f64,
        current_streak: i64,
        repairable_streak: i64,
        is_repair_day: bool,
        scoring: &ScoringConfig,
    ) -> Self {
        let daily_goal = scoring.settings.daily_goal_points;
        let (goal_met, live_streak, _) = compute_live_streak_with_repair(
            &scoring.settings,
            current_streak,
            today_points,
            repairable_streak,
            is_repair_day,
        );
        let goal_pct = if daily_goal > 0.0 {
            ((today_points / daily_goal) * 100.0).min(100.0)
        } else {
            100.0
        };
        let remaining = (daily_goal - today_points).max(0.0);
        let remaining_display = if goal_met {
            0.0
        } else {
            remaining.round().max(1.0)
        };
        Self {
            today_points_fmt: fmt_rounded(today_points),
            daily_goal_fmt: fmt_rounded(daily_goal),
            remaining_fmt: fmt_rounded(remaining_display),
            goal_pct,
            goal_met,
            live_streak,
            today_berlin: today_berlin(),
        }
    }

    #[cfg(test)]
    pub fn from_values(today_points: f64, current_streak: i64, scoring: &ScoringConfig) -> Self {
        Self::from_values_with_repair(today_points, current_streak, 0, false, scoring)
    }
}

#[derive(Debug, Clone)]
pub struct StreakEntry {
    pub athlete_id: i64,
    pub display_name: String,
    pub goal_met: bool,
    pub live_streak: i64,
    pub nudge_state: crate::push::PeerNudgeState,
}

impl StreakEntry {
    pub fn can_nudge(&self) -> bool {
        self.nudge_state == crate::push::PeerNudgeState::Ready
    }

    pub fn is_nudged(&self) -> bool {
        self.nudge_state == crate::push::PeerNudgeState::AlreadyNudged
    }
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
    pub today_berlin: String,
    pub prev_date: String,
    pub next_date: String,
    pub has_next_date: bool,
    pub is_today: bool,
    pub win_settled: bool,
    pub winner_summary: Option<String>,
    pub active_athletes: Vec<AthleteRow>,
    pub leaderboard: Vec<LeaderboardEntry>,
    pub streaks: Vec<StreakEntry>,
    pub feed: Vec<FeedItem>,
    pub goal_line_pct: f64,
    pub my_today_points: f64,
    pub streak_repair_banner: Option<StreakRepairBannerView>,
    pub my_athlete_id_str: String,
    pub my_last_set_at_iso: Option<String>,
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

pub fn prev_ymd(ymd: &str) -> String {
    NaiveDate::parse_from_str(ymd, "%Y-%m-%d")
        .map(|d| (d - Duration::days(1)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| ymd.to_string())
}

pub fn next_ymd(ymd: &str) -> String {
    NaiveDate::parse_from_str(ymd, "%Y-%m-%d")
        .map(|d| (d + Duration::days(1)).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| ymd.to_string())
}

pub fn format_berlin_hhmm(iso_utc: &str) -> String {
    DateTime::parse_from_rfc3339(iso_utc)
        .map(|dt| dt.with_timezone(&Berlin).format("%H:%M").to_string())
        .unwrap_or_else(|_| iso_utc.get(11..16).unwrap_or("—").to_string())
}

pub fn format_berlin_datetime(iso_utc: &str) -> String {
    DateTime::parse_from_rfc3339(iso_utc)
        .map(|dt| {
            dt.with_timezone(&Berlin)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| iso_utc.replace('T', " ").chars().take(16).collect())
}

pub fn format_berlin_date(iso_utc: &str) -> String {
    DateTime::parse_from_rfc3339(iso_utc)
        .map(|dt| dt.with_timezone(&Berlin).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|_| iso_utc.get(..10).unwrap_or(iso_utc).to_string())
}

fn berlin_local_to_utc_iso(date: NaiveDate, time: NaiveTime) -> String {
    let naive = date.and_time(time);
    let utc_dt = match Berlin.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => dt.with_timezone(&Utc),
        chrono::LocalResult::Ambiguous(early, _) => early.with_timezone(&Utc),
        chrono::LocalResult::None => {
            // DST spring-forward gap: nudge forward 1 hour to land on valid local time.
            let shifted = naive + Duration::hours(1);
            Berlin
                .from_local_datetime(&shifted)
                .earliest()
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|| Utc.from_utc_datetime(&naive))
        }
    };
    utc_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Convert a past tournament date (`YYYY-MM-DD`) into a UTC ISO-8601 timestamp at 23:55:00
/// `Europe/Berlin` so backdated logs sort cleanly at the end of that day in `/logs`.
pub fn berlin_date_to_retroactive_utc_iso(ymd: &str) -> String {
    let Ok(date) = NaiveDate::parse_from_str(ymd, "%Y-%m-%d") else {
        return now_utc_iso();
    };
    let time = NaiveTime::from_hms_opt(23, 55, 0).unwrap();
    berlin_local_to_utc_iso(date, time)
}

/// Shift an existing UTC ISO-8601 timestamp onto `new_ymd` in `Europe/Berlin` while preserving
/// its Berlin local time-of-day (falling back to 23:55:00 if the original timestamp is invalid).
pub fn shift_logged_at_to_berlin_date(iso_utc: &str, new_ymd: &str) -> String {
    let Ok(date) = NaiveDate::parse_from_str(new_ymd, "%Y-%m-%d") else {
        return iso_utc.to_string();
    };
    let time = DateTime::parse_from_rfc3339(iso_utc)
        .map(|dt| dt.with_timezone(&Berlin).time())
        .unwrap_or_else(|_| NaiveTime::from_hms_opt(23, 55, 0).unwrap());
    berlin_local_to_utc_iso(date, time)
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

pub fn fmt_rounded(v: f64) -> String {
    format!("{}", v.round() as i64)
}

pub fn fmt_pct_display(pct: f64) -> String {
    let rounded = (pct.max(0.0) * 10.0).round() / 10.0;
    fmt_num(rounded)
}

pub fn opt_str_js(val: Option<&str>) -> JsValue {
    match val {
        Some(s) => JsValue::from_str(s),
        None => JsValue::NULL,
    }
}

pub fn opt_f64_js(val: Option<f64>) -> JsValue {
    match val {
        Some(v) => JsValue::from_f64(v),
        None => JsValue::NULL,
    }
}

#[derive(Debug, Clone, Deserialize)]
struct ScoringSettingsRow {
    daily_goal_points: f64,
    added_load_factor: f64,
    high_rep_min_reps: f64,
    high_rep_min_max_ratio: f64,
    high_rep_slope: f64,
    high_rep_offset: f64,
    high_rep_modifier_difficulty_cap: f64,
    base_points_round_step: f64,
    challenge_base_points: f64,
    challenge_step_days: i64,
    challenge_step_points: f64,
    daily_variable_quests_count: i64,
    machine_rep_tier1_max: f64,
    machine_rep_tier1_pts: f64,
    machine_rep_tier2_max: f64,
    machine_rep_tier2_pts: f64,
    machine_load_slope: f64,
    machine_load_cap_bw: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct ExerciseDbRow {
    id: i64,
    name: String,
    kind: String,
    base_points_mode: String,
    fixed_base_points: Option<f64>,
    base_exercise: Option<String>,
    variation_scaler: f64,
    secondary_base_exercise: Option<String>,
    secondary_weight: Option<f64>,
    categories: String,
    sort_order: i64,
    is_active: i64,
    #[serde(default)]
    is_isometric: i64,
    #[serde(default)]
    form_cue: Option<String>,
    #[serde(default)]
    guide_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ScoringModifierDbRow {
    id: i64,
    name: String,
    multiplier: f64,
    standalone_difficulty_cap: Option<f64>,
    sort_order: i64,
    is_active: i64,
}

fn sanitize_guide_url(raw: Option<String>) -> Option<String> {
    let s = raw?;
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let has_http_scheme = matches!(trimmed.get(..7), Some(p) if p.eq_ignore_ascii_case("http://"))
        || matches!(trimmed.get(..8), Some(p) if p.eq_ignore_ascii_case("https://"));
    if has_http_scheme {
        Some(trimmed.to_string())
    } else {
        None
    }
}

pub async fn load_scoring_config(db: &D1Database) -> Result<ScoringConfig> {
    let mut results = db
        .batch(vec![
            db.prepare(
                "SELECT daily_goal_points, added_load_factor, high_rep_min_reps, \
                 high_rep_min_max_ratio, high_rep_slope, high_rep_offset, \
                 high_rep_modifier_difficulty_cap, \
                 base_points_round_step, challenge_base_points, challenge_step_days, \
                 challenge_step_points, daily_variable_quests_count, \
                 machine_rep_tier1_max, machine_rep_tier1_pts, machine_rep_tier2_max, \
                 machine_rep_tier2_pts, machine_load_slope, machine_load_cap_bw \
                 FROM scoring_settings WHERE id = 1 LIMIT 1",
            ),
            db.prepare(
                "SELECT id, name, kind, base_points_mode, fixed_base_points, base_exercise, \
                 variation_scaler, secondary_base_exercise, secondary_weight, categories, \
                 sort_order, is_active, is_isometric, form_cue, guide_url \
                 FROM exercises ORDER BY sort_order ASC, id ASC",
            ),
            db.prepare(
                "SELECT id, name, multiplier, standalone_difficulty_cap, sort_order, is_active \
                 FROM scoring_modifiers ORDER BY sort_order ASC, id ASC",
            ),
        ])
        .await?;

    let settings = if !results.is_empty() {
        results[0]
            .results::<ScoringSettingsRow>()?
            .into_iter()
            .next()
            .map(|r| ScoringSettings {
                daily_goal_points: r.daily_goal_points,
                added_load_factor: r.added_load_factor,
                high_rep_min_reps: r.high_rep_min_reps,
                high_rep_min_max_ratio: r.high_rep_min_max_ratio,
                high_rep_slope: r.high_rep_slope,
                high_rep_offset: r.high_rep_offset,
                high_rep_modifier_difficulty_cap: r.high_rep_modifier_difficulty_cap,
                base_points_round_step: r.base_points_round_step,
                challenge_base_points: r.challenge_base_points,
                challenge_step_days: r.challenge_step_days.max(1),
                challenge_step_points: r.challenge_step_points,
                daily_variable_quests_count: (r.daily_variable_quests_count.max(1)) as usize,
                machine_rep_tier1_max: r.machine_rep_tier1_max,
                machine_rep_tier1_pts: r.machine_rep_tier1_pts,
                machine_rep_tier2_max: r.machine_rep_tier2_max,
                machine_rep_tier2_pts: r.machine_rep_tier2_pts,
                machine_load_slope: r.machine_load_slope,
                machine_load_cap_bw: r.machine_load_cap_bw,
            })
            .unwrap_or_default()
    } else {
        ScoringSettings::default()
    };

    let ex_rows = if results.len() >= 2 {
        results.swap_remove(1).results::<ExerciseDbRow>()?
    } else {
        vec![]
    };
    let mod_rows = if results.len() >= 2 {
        // After swap_remove(1) on len 3, original index 2 moved to index 1
        results.swap_remove(1).results::<ScoringModifierDbRow>()?
    } else {
        vec![]
    };

    let exercises: Vec<ExerciseConfig> = ex_rows
        .into_iter()
        .map(|r| ExerciseConfig {
            id: r.id,
            name: r.name,
            kind: match r.kind.as_str() {
                "variation" => ExerciseKind::Variation,
                "machine" => ExerciseKind::Machine,
                _ => ExerciseKind::Core,
            },
            base_points_mode: if r.base_points_mode == "fixed" {
                BasePointsMode::Fixed
            } else {
                BasePointsMode::Dynamic
            },
            fixed_base_points: r.fixed_base_points,
            base_exercise: r.base_exercise,
            variation_scaler: r.variation_scaler,
            secondary_base_exercise: r.secondary_base_exercise,
            secondary_weight: r.secondary_weight,
            categories: MovementCategory::parse_csv(&r.categories),
            sort_order: r.sort_order,
            is_active: r.is_active == 1,
            is_isometric: r.is_isometric == 1,
            form_cue: r
                .form_cue
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            guide_url: sanitize_guide_url(r.guide_url),
        })
        .collect();

    let modifiers: Vec<ModifierConfig> = mod_rows
        .into_iter()
        .map(|r| ModifierConfig {
            id: r.id,
            name: r.name,
            multiplier: r.multiplier,
            standalone_difficulty_cap: r.standalone_difficulty_cap,
            sort_order: r.sort_order,
            is_active: r.is_active == 1,
        })
        .collect();

    Ok(ScoringConfig {
        settings,
        exercises,
        modifiers,
    })
}

pub async fn list_athletes(db: &D1Database, active_only: bool) -> Result<Vec<AthleteRow>> {
    let sql = if active_only {
        "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, best_streak, repairable_streak, repair_expires_date, created_at FROM athletes WHERE is_active = 1 ORDER BY id ASC"
    } else {
        "SELECT id, display_name, kanidm_sub, kanidm_username, is_active, wins, daily_goals_met, current_streak, best_streak, repairable_streak, repair_expires_date, created_at FROM athletes ORDER BY id ASC"
    };
    db.prepare(sql).all().await?.results::<AthleteRow>()
}

pub async fn load_athlete_load_prefs(
    db: &D1Database,
    athlete_id: i64,
) -> Result<Option<AthleteLoadPrefs>> {
    let rows = db
        .prepare(
            "SELECT bodyweight_kg, load_input_mode \
             FROM athlete_load_prefs WHERE athlete_id = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_f64(athlete_id as f64)])?
        .all()
        .await?
        .results::<AthleteLoadPrefs>()?;
    Ok(rows.into_iter().next())
}

pub async fn save_athlete_load_prefs(
    db: &D1Database,
    athlete_id: i64,
    bodyweight_update: Option<Option<f64>>,
    mode_update: Option<&str>,
) -> Result<()> {
    let existing = load_athlete_load_prefs(db, athlete_id).await?;
    let next_bw = match bodyweight_update {
        Some(bw) => bw,
        None => existing.as_ref().and_then(|p| p.bodyweight_kg),
    };
    let next_mode = match mode_update {
        Some("kg") => "kg",
        Some("pct") => "pct",
        _ => existing
            .as_ref()
            .map(|p| p.load_input_mode.as_str())
            .filter(|m| *m == "kg" || *m == "pct")
            .unwrap_or("pct"),
    };
    let now_iso = now_utc_iso();
    db.prepare(
        "INSERT INTO athlete_load_prefs (athlete_id, bodyweight_kg, load_input_mode, updated_at) \
         VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(athlete_id) DO UPDATE SET \
           bodyweight_kg = excluded.bodyweight_kg, \
           load_input_mode = excluded.load_input_mode, \
           updated_at = excluded.updated_at",
    )
    .bind(&[
        JsValue::from_f64(athlete_id as f64),
        opt_f64_js(next_bw),
        JsValue::from_str(next_mode),
        JsValue::from_str(&now_iso),
    ])?
    .run()
    .await?;
    Ok(())
}

pub async fn get_athlete_maxes(
    db: &D1Database,
    athletes: &[AthleteRow],
    scoring: &ScoringConfig,
) -> Result<Vec<AthleteMaxes>> {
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

    let core_exercises = scoring.core_exercises();
    Ok(athletes
        .iter()
        .map(|a| {
            let mut maxes = by_athlete.remove(&a.id).unwrap_or_default();
            for core in &core_exercises {
                maxes.entry(core.name.clone()).or_insert(None);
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
        "SELECT id, logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub, is_retroactive \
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
    scoring: &ScoringConfig,
) -> HashMap<i64, f64> {
    compute_day_points_filtered(logs, athlete_maxes, scoring, false)
}

/// Same as `compute_day_points_by_athlete`, excluding retroactive logs (`is_retroactive != 0`)
/// so backdated/edited logs can never grant a day win.
pub fn compute_win_eligible_day_points_by_athlete(
    logs: &[ActivityLogRow],
    athlete_maxes: &[AthleteMaxes],
    scoring: &ScoringConfig,
) -> HashMap<i64, f64> {
    compute_day_points_filtered(logs, athlete_maxes, scoring, true)
}

fn compute_day_points_filtered(
    logs: &[ActivityLogRow],
    athlete_maxes: &[AthleteMaxes],
    scoring: &ScoringConfig,
    exclude_retroactive: bool,
) -> HashMap<i64, f64> {
    let base_points = compute_base_points(scoring, athlete_maxes);
    let scalers = compute_personal_scalers(scoring, athlete_maxes);
    let mut totals: HashMap<i64, f64> = HashMap::new();

    for log in logs {
        if exclude_retroactive && log.is_retroactive != 0 {
            continue;
        }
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

pub fn build_points_matrix(
    active_athletes: &[AthleteRow],
    athlete_maxes: &[AthleteMaxes],
    scoring: &ScoringConfig,
) -> (Vec<String>, Vec<MatrixRow>) {
    let base_points = compute_base_points(scoring, athlete_maxes);
    let scalers = compute_personal_scalers(scoring, athlete_maxes);
    let matrix_athletes: Vec<String> = active_athletes
        .iter()
        .map(|a| a.display_name.clone())
        .collect();
    let matrix_rows: Vec<MatrixRow> = scoring
        .active_calisthenics_exercises()
        .into_iter()
        .map(|ex| {
            let bp = base_points.get(&ex.name).copied().unwrap_or(0.0);
            let cells = active_athletes
                .iter()
                .map(
                    |a| match scalers.get(&(a.id, ex.name.clone())).copied().flatten() {
                        Some(sc) => fmt_num(points_per_exercise_display(scoring, bp, sc)),
                        None => "—".to_string(),
                    },
                )
                .collect();
            MatrixRow {
                exercise: ex.name.clone(),
                base_points_fmt: fmt_num(bp),
                cells,
            }
        })
        .collect();
    (matrix_athletes, matrix_rows)
}

#[derive(Debug, Deserialize)]
struct RecentSetRow {
    logged_at: String,
    item_name: String,
    reps: f64,
    modifiers: String,
    added_load_pct: f64,
}

fn summarize_last_logged_set(rows: &[RecentSetRow]) -> Option<LastSetPrefill> {
    let first = rows.first()?;
    let mut sets = 1_i64;
    for row in rows.iter().skip(1) {
        if row.logged_at == first.logged_at
            && row.item_name == first.item_name
            && (row.reps - first.reps).abs() < 1e-6
            && row.modifiers == first.modifiers
            && (row.added_load_pct - first.added_load_pct).abs() < 1e-6
        {
            sets += 1;
        } else {
            break;
        }
    }
    Some(LastSetPrefill {
        exercise: first.item_name.clone(),
        sets: sets.clamp(1, 20),
        reps: first.reps.max(0.0),
        added_load_pct: (first.added_load_pct * 100.0).max(0.0),
        modifiers: parse_modifiers(&first.modifiers),
    })
}

pub async fn load_last_logged_set(
    db: &D1Database,
    athlete_id: i64,
) -> Result<Option<LastSetPrefill>> {
    let rows = db
        .prepare(
            "SELECT logged_at, item_name, reps, modifiers, added_load_pct \
             FROM activity_logs \
             WHERE athlete_id = ?1 AND entry_type = 'exercise' AND deleted_at IS NULL \
             ORDER BY logged_at DESC, id DESC LIMIT 20",
        )
        .bind(&[JsValue::from_f64(athlete_id as f64)])?
        .all()
        .await?
        .results::<RecentSetRow>()?;

    Ok(summarize_last_logged_set(&rows))
}

pub async fn load_nav_daily_status(
    db: &D1Database,
    athlete: Option<&AthleteRow>,
    scoring_opt: Option<&ScoringConfig>,
) -> Result<Option<NavDailyStatus>> {
    let Some(me) = athlete else {
        return Ok(None);
    };
    let owned_scoring;
    let scoring = match scoring_opt {
        Some(s) => s,
        None => {
            owned_scoring = load_scoring_config(db).await?;
            &owned_scoring
        }
    };
    let active_athletes = list_athletes(db, true).await?;
    let athlete_maxes = get_athlete_maxes(db, &active_athletes, scoring).await?;
    let today = today_berlin();
    let logs = get_logs_for_date(db, &today).await?;
    let points_by_id = compute_day_points_by_athlete(&logs, &athlete_maxes, scoring);
    let my_pts = points_by_id.get(&me.id).copied().unwrap_or(0.0);
    let (current_streak, repairable_streak, is_repair_day) = active_athletes
        .iter()
        .find(|a| a.id == me.id)
        .map(|a| {
            (
                a.current_streak,
                a.repairable_streak,
                a.repair_expires_date.as_deref() == Some(today.as_str()),
            )
        })
        .unwrap_or((
            me.current_streak,
            me.repairable_streak,
            me.repair_expires_date.as_deref() == Some(today.as_str()),
        ));
    Ok(Some(NavDailyStatus::from_values_with_repair(
        my_pts,
        current_streak,
        repairable_streak,
        is_repair_day,
        scoring,
    )))
}

pub fn apply_settled_snapshot_overlay(
    points_by_id: &mut HashMap<i64, f64>,
    goal_met_by_id: &mut HashMap<i64, bool>,
    streak_processed_at: Option<&str>,
    snapshot_json: &str,
) {
    let Some(entries) =
        crate::history::parse_settled_snapshot_scores(streak_processed_at, snapshot_json)
    else {
        return;
    };
    for e in entries {
        points_by_id.insert(e.athlete_id, e.points);
        goal_met_by_id.insert(e.athlete_id, e.goal_met);
    }
}

pub async fn build_dashboard_data(
    db: &D1Database,
    date: &str,
    my_athlete_id: Option<i64>,
    scoring: &ScoringConfig,
) -> Result<DashboardData> {
    let today = today_berlin();
    let is_today = date == today;
    let prev_date = prev_ymd(date);
    let next_date = next_ymd(date);
    let has_next_date = date < today.as_str();
    let daily_goal = scoring.settings.daily_goal_points;

    let (all_athletes, active_athletes, date_maxes) = if is_today {
        let active = list_athletes(db, true).await?;
        let maxes = get_athlete_maxes(db, &active, scoring).await?;
        (active.clone(), active, maxes)
    } else {
        let all = list_athletes(db, false).await?;
        let active: Vec<AthleteRow> = all.iter().filter(|a| a.is_active == 1).cloned().collect();
        let maxes = crate::history::load_maxes_for_date(db, date, &today, scoring).await?;
        (all, active, maxes)
    };

    let logs = get_logs_for_date(db, date).await?;
    let mut points_by_id = compute_day_points_by_athlete(&logs, &date_maxes, scoring);
    let mut goal_met_by_id: HashMap<i64, bool> = points_by_id
        .iter()
        .map(|(&aid, &pts)| (aid, pts >= daily_goal))
        .collect();

    // Look up authoritative 21:30 / rollover winner and settled score snapshot for `date`
    // so post-21:30 workouts never overwrite the official Day Winner badge and settled past days
    // match Profile heatmaps & Wrapped.
    #[derive(Deserialize)]
    struct DayWinRow {
        winner_athlete_ids: String,
        winner_points: f64,
        scores_snapshot_json: String,
        win_processed_at: Option<String>,
        streak_processed_at: Option<String>,
    }
    let rollover_row = db
        .prepare(
            "SELECT winner_athlete_ids, winner_points, scores_snapshot_json, win_processed_at, streak_processed_at \
             FROM daily_rollovers WHERE tournament_date = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_str(date)])?
        .all()
        .await?
        .results::<DayWinRow>()?
        .into_iter()
        .next();

    let mut settled_winner_ids: Option<Vec<i64>> = None;
    let mut settled_winner_points = 0.0_f64;
    if let Some(r) = rollover_row {
        if !crate::cron::is_imported_watermark_json(&r.scores_snapshot_json)
            && r.win_processed_at.is_some()
        {
            let ids: Vec<i64> = serde_json::from_str(&r.winner_athlete_ids).unwrap_or_default();
            settled_winner_ids = Some(ids);
            settled_winner_points = r.winner_points;
        }
        if !is_today {
            apply_settled_snapshot_overlay(
                &mut points_by_id,
                &mut goal_met_by_id,
                r.streak_processed_at.as_deref(),
                &r.scores_snapshot_json,
            );
        }
    }

    let display_athletes: Vec<&AthleteRow> = if is_today {
        active_athletes.iter().collect()
    } else {
        all_athletes
            .iter()
            .filter(|a| a.is_active == 1 || points_by_id.get(&a.id).copied().unwrap_or(0.0) > 0.0)
            .collect()
    };

    // Per-athlete exercise/quest chips for the day
    let mut chips_by_aid: HashMap<i64, BTreeMap<String, f64>> = HashMap::new();
    for log in &logs {
        let label = match log.entry_type.as_str() {
            "quest" => format!("Q: {}", log.item_name),
            "challenge" => {
                if log.item_name.starts_with("EMOM:") {
                    log.item_name.clone()
                } else {
                    "Burpees".to_string()
                }
            }
            _ => log.item_name.clone(),
        };
        let val = if log.entry_type == "exercise" {
            log.reps
        } else {
            1.0
        };
        *chips_by_aid
            .entry(log.athlete_id)
            .or_default()
            .entry(label)
            .or_insert(0.0) += val;
    }

    let sender_goal_met = my_athlete_id
        .and_then(|id| goal_met_by_id.get(&id).copied())
        .unwrap_or(false);
    let nudge_window = is_today && crate::push::is_peer_nudge_window(Utc::now());
    let eligible_target_ids: Vec<i64> = if nudge_window {
        display_athletes
            .iter()
            .filter(|a| {
                let pts = points_by_id.get(&a.id).copied().unwrap_or(0.0);
                let is_repair_day = a.repair_expires_date.as_deref() == Some(today.as_str());
                let (goal_met, _, _) = compute_live_streak_with_repair(
                    &scoring.settings,
                    a.current_streak,
                    pts,
                    a.repairable_streak,
                    is_repair_day,
                );
                Some(a.id) != my_athlete_id && !goal_met && a.current_streak > 0
            })
            .map(|a| a.id)
            .collect()
    } else {
        Vec::new()
    };
    let (nudged_targets, push_athletes) = if nudge_window && !eligible_target_ids.is_empty() {
        #[derive(Deserialize)]
        struct TargetRow {
            target_athlete_id: i64,
        }
        #[derive(Deserialize)]
        struct AthleteIdRow {
            athlete_id: i64,
        }
        let nudged_rows = db
            .prepare("SELECT target_athlete_id FROM daily_nudges WHERE tournament_date = ?1")
            .bind(&[JsValue::from_str(date)])?
            .all()
            .await?
            .results::<TargetRow>()?;
        let nudged: std::collections::HashSet<i64> = nudged_rows
            .into_iter()
            .map(|r| r.target_athlete_id)
            .collect();
        let un_nudged_target_ids: Vec<i64> = eligible_target_ids
            .iter()
            .copied()
            .filter(|id| !nudged.contains(id))
            .collect();
        let has_push: std::collections::HashSet<i64> =
            if my_athlete_id.is_some() && sender_goal_met && !un_nudged_target_ids.is_empty() {
                let placeholders: Vec<String> = (1..=un_nudged_target_ids.len())
                    .map(|i| format!("?{i}"))
                    .collect();
                let sql = format!(
                    "SELECT DISTINCT athlete_id FROM push_subscriptions WHERE athlete_id IN ({})",
                    placeholders.join(", ")
                );
                let params: Vec<JsValue> = un_nudged_target_ids
                    .iter()
                    .map(|&id| JsValue::from_f64(id as f64))
                    .collect();
                db.prepare(&sql)
                    .bind(&params)?
                    .all()
                    .await?
                    .results::<AthleteIdRow>()?
                    .into_iter()
                    .map(|r| r.athlete_id)
                    .collect()
            } else {
                std::collections::HashSet::new()
            };
        (nudged, has_push)
    } else {
        (
            std::collections::HashSet::new(),
            std::collections::HashSet::new(),
        )
    };

    // Live streaks map
    let mut live_streak_by_id: HashMap<i64, i64> = HashMap::new();
    let mut streaks: Vec<StreakEntry> = display_athletes
        .iter()
        .map(|a| {
            let pts = points_by_id.get(&a.id).copied().unwrap_or(0.0);
            let (goal_met, live_streak) = if is_today {
                let is_repair_day = a.repair_expires_date.as_deref() == Some(today.as_str());
                let (met, ls, _) = compute_live_streak_with_repair(
                    &scoring.settings,
                    a.current_streak,
                    pts,
                    a.repairable_streak,
                    is_repair_day,
                );
                (met, ls)
            } else {
                let met = goal_met_by_id
                    .get(&a.id)
                    .copied()
                    .unwrap_or(pts >= daily_goal);
                (met, a.current_streak)
            };
            live_streak_by_id.insert(a.id, live_streak);
            let nudge_state = crate::push::compute_peer_nudge_state(
                is_today,
                nudge_window,
                my_athlete_id,
                sender_goal_met,
                a.id,
                goal_met,
                a.current_streak,
                push_athletes.contains(&a.id),
                nudged_targets.contains(&a.id),
            );
            StreakEntry {
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                goal_met,
                live_streak,
                nudge_state,
            }
        })
        .collect();
    streaks.sort_by(|a, b| {
        b.live_streak
            .cmp(&a.live_streak)
            .then_with(|| b.goal_met.cmp(&a.goal_met))
            .then_with(|| a.athlete_id.cmp(&b.athlete_id))
    });

    // Leaderboard (athletes with > 0 points today, sorted descending)
    let mut lb_items: Vec<(&AthleteRow, f64)> = display_athletes
        .iter()
        .copied()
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

    let leader_points = lb_items.first().map(|(_, p)| *p).unwrap_or(0.0);
    let scale_max = leader_points.max(daily_goal).max(1.0);
    let goal_line_pct = (daily_goal / scale_max) * 100.0;

    let win_settled = settled_winner_ids.is_some();
    let winner_summary = settled_winner_ids.as_ref().and_then(|ids| {
        if ids.is_empty() {
            return None;
        }
        let names: Vec<&str> = all_athletes
            .iter()
            .filter(|a| ids.contains(&a.id))
            .map(|a| a.display_name.as_str())
            .collect();
        if names.is_empty() {
            None
        } else {
            Some(format!(
                "{} ({} pts)",
                names.join(", "),
                fmt_rounded(settled_winner_points)
            ))
        }
    });

    let fallback_win_pts_by_id = if settled_winner_ids.is_none() && !is_today {
        compute_win_eligible_day_points_by_athlete(&logs, &date_maxes, scoring)
    } else {
        HashMap::new()
    };
    let fallback_max_win_pts = fallback_win_pts_by_id
        .values()
        .copied()
        .fold(0.0_f64, f64::max);

    let leaderboard: Vec<LeaderboardEntry> = lb_items
        .iter()
        .enumerate()
        .map(|(idx, (a, pts))| {
            let gap = leader_points - *pts;
            let gap_label = if idx == 0 {
                "Leader".to_string()
            } else {
                format!("-{} pts", fmt_rounded(gap))
            };
            let chips = chips_by_aid
                .get(&a.id)
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| {
                            if k.starts_with("Q: ") || k == "Burpees" {
                                k.clone()
                            } else {
                                format!("{k} {}", fmt_rounded(*v))
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let is_winner = match settled_winner_ids.as_ref() {
                Some(ids) => ids.contains(&a.id),
                None => {
                    let elig = fallback_win_pts_by_id.get(&a.id).copied().unwrap_or(0.0);
                    !is_today
                        && fallback_max_win_pts > 0.0
                        && (elig - fallback_max_win_pts).abs() < 1e-6
                }
            };

            LeaderboardEntry {
                rank: idx + 1,
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                points_fmt: fmt_rounded(*pts),
                goal_met: goal_met_by_id
                    .get(&a.id)
                    .copied()
                    .unwrap_or(*pts >= daily_goal),
                is_me: my_athlete_id == Some(a.id),
                is_winner,
                bar_pct: ((*pts / scale_max) * 100.0).min(100.0),
                gap_label,
                live_streak: live_streak_by_id.get(&a.id).copied().unwrap_or(0),
                exercise_chips: chips,
            }
        })
        .collect();

    // Live terminal feed (latest 10 entries for date)
    let base_points = compute_base_points(scoring, &date_maxes);
    let scalers = compute_personal_scalers(scoring, &date_maxes);
    let name_by_id: HashMap<i64, &str> = all_athletes
        .iter()
        .map(|a| (a.id, a.display_name.as_str()))
        .collect();

    let feed: Vec<FeedItem> = logs
        .iter()
        .take(10)
        .map(|log| {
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
            let summary = match log.entry_type.as_str() {
                "quest" => format!("Quest: {}", log.item_name),
                "challenge" => format!("Challenge: {}", log.item_name),
                _ => {
                    let mod_note = if log.modifiers != "Standard" && !log.modifiers.is_empty() {
                        format!(" ({})", log.modifiers)
                    } else {
                        String::new()
                    };
                    let load_note = if log.added_load_pct > 0.0 {
                        if scoring.is_machine_exercise(&log.item_name) {
                            format!(" @ {}% BW", fmt_pct_display(log.added_load_pct * 100.0))
                        } else {
                            format!(" +{}%", fmt_pct_display(log.added_load_pct * 100.0))
                        }
                    } else {
                        String::new()
                    };
                    format!(
                        "{} {}{}{}",
                        fmt_rounded(log.reps),
                        log.item_name,
                        mod_note,
                        load_note
                    )
                }
            };
            FeedItem {
                time_hhmm: format_berlin_hhmm(&log.logged_at),
                athlete_name: name_by_id
                    .get(&log.athlete_id)
                    .copied()
                    .unwrap_or("Athlete")
                    .to_string(),
                summary,
                points_fmt: format!("+{}", fmt_rounded(pts)),
            }
        })
        .collect();

    let my_today_points = my_athlete_id
        .and_then(|id| points_by_id.get(&id).copied())
        .unwrap_or(0.0);
    let streak_repair_banner = if is_today {
        my_athlete_id.and_then(|aid| {
            let a = active_athletes.iter().find(|x| x.id == aid)?;
            if a.repairable_streak > 0 && a.repair_expires_date.as_deref() == Some(today.as_str()) {
                Some(build_streak_repair_banner(
                    a.repairable_streak,
                    my_today_points,
                ))
            } else {
                None
            }
        })
    } else {
        None
    };
    let my_last_set_at_iso = if is_today {
        my_athlete_id.and_then(|aid| {
            logs.iter()
                .find(|l| {
                    l.athlete_id == aid && l.entry_type == "exercise" && l.is_retroactive == 0
                })
                .map(|l| l.logged_at.clone())
        })
    } else {
        None
    };

    Ok(DashboardData {
        date: date.to_string(),
        today_berlin: today,
        prev_date,
        next_date,
        has_next_date,
        is_today,
        win_settled,
        winner_summary,
        active_athletes,
        leaderboard,
        streaks,
        feed,
        goal_line_pct,
        my_today_points,
        streak_repair_banner,
        my_athlete_id_str: my_athlete_id.map(|id| id.to_string()).unwrap_or_default(),
        my_last_set_at_iso,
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
    scoring: &ScoringConfig,
) -> (f64, Option<f64>, Option<f64>, bool) {
    let breakdown = score_set(
        scoring,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_athletes_and_maxes() -> (Vec<AthleteRow>, Vec<AthleteMaxes>) {
        let athletes = vec![
            AthleteRow {
                id: 1,
                display_name: "Seb".to_string(),
                kanidm_sub: None,
                kanidm_username: None,
                is_active: 1,
                wins: 2,
                daily_goals_met: 5,
                current_streak: 3,
                best_streak: 3,
                repairable_streak: 0,
                repair_expires_date: None,
                created_at: "2026-01-01T00:00:00Z".to_string(),
            },
            AthleteRow {
                id: 2,
                display_name: "Alex".to_string(),
                kanidm_sub: None,
                kanidm_username: None,
                is_active: 1,
                wins: 0,
                daily_goals_met: 0,
                current_streak: 0,
                best_streak: 0,
                repairable_streak: 0,
                repair_expires_date: None,
                created_at: "2026-01-01T00:00:00Z".to_string(),
            },
        ];
        let maxes = vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([
                    ("Push-ups".to_string(), Some(50.0)),
                    ("Dips".to_string(), Some(25.0)),
                    ("Squats".to_string(), Some(100.0)),
                ]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Alex".to_string(),
                maxes: HashMap::from([
                    ("Push-ups".to_string(), None),
                    ("Dips".to_string(), None),
                    ("Squats".to_string(), Some(50.0)),
                ]),
            },
        ];
        (athletes, maxes)
    }

    #[test]
    fn test_date_navigation_and_validation() {
        // Leap day & year boundaries
        assert_eq!(prev_ymd("2024-03-01"), "2024-02-29");
        assert_eq!(next_ymd("2024-02-28"), "2024-02-29");
        assert_eq!(prev_ymd("2026-01-01"), "2025-12-31");
        assert_eq!(next_ymd("2025-12-31"), "2026-01-01");
        // Invalid input returned unchanged
        assert_eq!(prev_ymd("not-a-date"), "not-a-date");
        assert_eq!(next_ymd("not-a-date"), "not-a-date");

        assert!(is_valid_ymd("2024-02-29"));
        assert!(!is_valid_ymd("2025-02-29"));
        assert!(!is_valid_ymd("2026/12/16"));
        assert_eq!(date_to_excel_serial("2026-12-16"), Some(46372));
        assert_eq!(date_to_excel_serial("invalid"), None);
    }

    #[test]
    fn test_berlin_time_formatting_cet_cest_and_fallback() {
        // Winter (CET = UTC+1)
        assert_eq!(format_berlin_hhmm("2026-12-16T22:30:00Z"), "23:30");
        assert_eq!(
            format_berlin_datetime("2026-12-16T23:15:00Z"),
            "2026-12-17 00:15"
        );
        assert_eq!(format_berlin_date("2026-12-16T23:15:00Z"), "2026-12-17");

        // Summer (CEST = UTC+2)
        assert_eq!(format_berlin_hhmm("2026-07-10T22:30:00Z"), "00:30");
        assert_eq!(
            format_berlin_datetime("2026-07-10T22:30:00Z"),
            "2026-07-11 00:30"
        );
        assert_eq!(format_berlin_date("2026-07-10T22:30:00Z"), "2026-07-11");

        // Malformed timestamp fallbacks
        assert_eq!(format_berlin_hhmm("2026-12-16 09:45"), "09:45");
        assert_eq!(format_berlin_hhmm("short"), "—");
        assert_eq!(
            format_berlin_datetime("2026-12-16T09:45"),
            "2026-12-16 09:45"
        );
        assert_eq!(format_berlin_date("2026-12-16 bad"), "2026-12-16");
    }

    #[test]
    fn test_fmt_num_and_fmt_rounded() {
        assert_eq!(fmt_num(10.0), "10");
        assert_eq!(fmt_num(9.5), "9.5");
        assert_eq!(fmt_num(3.25), "3.25");
        assert_eq!(fmt_num(3.256), "3.26");
        assert_eq!(fmt_rounded(0.0), "0");
        assert_eq!(fmt_rounded(499.4), "499");
        assert_eq!(fmt_rounded(499.5), "500");
        assert_eq!(fmt_pct_display(0.0), "0");
        assert_eq!(fmt_pct_display(25.0), "25");
        assert_eq!(fmt_pct_display(12.5), "12.5");
        assert_eq!(fmt_pct_display(266.6666), "266.7");
        assert_eq!(fmt_pct_display(-5.0), "0");
    }

    #[test]
    fn test_nav_daily_status_from_values() {
        let cfg = ScoringConfig::default();

        // Below goal
        let partial = NavDailyStatus::from_values(250.0, 3, &cfg);
        assert!(!partial.goal_met);
        assert_eq!(partial.live_streak, 3);
        assert_eq!(partial.today_points_fmt, "250");
        assert_eq!(partial.remaining_fmt, "250");
        assert!((partial.goal_pct - 50.0).abs() < 1e-9);

        // Just under goal (0.2 pts remaining) floors displayed remaining to "1"
        let almost = NavDailyStatus::from_values(499.8, 3, &cfg);
        assert!(!almost.goal_met);
        assert_eq!(almost.remaining_fmt, "1");

        // Exceeding goal caps bar at 100%, marks goal_met, increments live_streak
        let done = NavDailyStatus::from_values(750.0, 3, &cfg);
        assert!(done.goal_met);
        assert_eq!(done.live_streak, 4);
        assert_eq!(done.remaining_fmt, "0");
        assert_eq!(done.goal_pct, 100.0);

        // Zero daily goal edge case
        let mut zero_cfg = cfg;
        zero_cfg.settings.daily_goal_points = 0.0;
        let zero_status = NavDailyStatus::from_values(0.0, 2, &zero_cfg);
        assert!(zero_status.goal_met);
        assert_eq!(zero_status.goal_pct, 100.0);
        assert_eq!(zero_status.live_streak, 3);
    }

    #[test]
    fn test_compute_day_points_matrix_and_preview() {
        let cfg = ScoringConfig::default();
        let (athletes, maxes) = sample_athletes_and_maxes();

        let logs = vec![
            ActivityLogRow {
                id: 1,
                logged_at: "2026-12-16T10:00:00Z".to_string(),
                tournament_date: "2026-12-16".to_string(),
                athlete_id: 1,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                modifiers: "Standard".to_string(),
                added_load_pct: 0.0,
                effective_reps: 10.0,
                created_by_sub: None,
                is_retroactive: 0,
            },
            ActivityLogRow {
                id: 2,
                logged_at: "2026-12-16T10:05:00Z".to_string(),
                tournament_date: "2026-12-16".to_string(),
                athlete_id: 1,
                entry_type: "quest".to_string(),
                item_name: "Wall Y-Raise".to_string(),
                reps: 150.0,
                modifiers: String::new(),
                added_load_pct: 0.0,
                effective_reps: 0.0,
                created_by_sub: None,
                is_retroactive: 0,
            },
            ActivityLogRow {
                id: 3,
                logged_at: "2026-12-16T10:10:00Z".to_string(),
                tournament_date: "2026-12-16".to_string(),
                athlete_id: 2,
                entry_type: "challenge".to_string(),
                item_name: "100 Days of Burpees".to_string(),
                reps: 100.0,
                modifiers: String::new(),
                added_load_pct: 0.0,
                effective_reps: 0.0,
                created_by_sub: None,
                is_retroactive: 0,
            },
            // Exercise with unset max for Alex contributes 0 points
            ActivityLogRow {
                id: 4,
                logged_at: "2026-12-16T10:15:00Z".to_string(),
                tournament_date: "2026-12-16".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                modifiers: "Standard".to_string(),
                added_load_pct: 0.0,
                effective_reps: 10.0,
                created_by_sub: None,
                is_retroactive: 0,
            },
        ];

        let totals = compute_day_points_by_athlete(&logs, &maxes, &cfg);
        // Seb: 10 eff reps * 9.5 base * 1.0 personal scaler + 150 quest = 245.0
        assert!((totals[&1] - 245.0).abs() < 1e-6);
        // Alex: 100 challenge + 0 (Dips max unset)
        assert!((totals[&2] - 100.0).abs() < 1e-6);

        let (names, rows) = build_points_matrix(&athletes, &maxes, &cfg);
        assert_eq!(names, vec!["Seb", "Alex"]);
        let dips_row = rows.iter().find(|r| r.exercise == "Dips").unwrap();
        assert_eq!(dips_row.base_points_fmt, "9.5");
        assert_eq!(dips_row.cells, vec!["9.5", "—"]);

        // compute_preview multiplies per-set by sets and clamps sets <= 0 to 1
        let (eff, per_set, total, _) = compute_preview(
            1,
            "Dips",
            10.0,
            3,
            &["Standard".to_string()],
            0.0,
            &maxes,
            &cfg,
        );
        assert!((eff - 10.0).abs() < 1e-6);
        assert!((per_set.unwrap() - 95.0).abs() < 1e-6);
        assert!((total.unwrap() - 285.0).abs() < 1e-6);

        let (_, per_set_zero, total_zero, _) = compute_preview(
            1,
            "Dips",
            10.0,
            0,
            &["Standard".to_string()],
            0.0,
            &maxes,
            &cfg,
        );
        assert_eq!(per_set_zero, total_zero);

        // Unset max returns None points
        let (_, alex_per_set, alex_total, _) = compute_preview(
            2,
            "Dips",
            10.0,
            2,
            &["Standard".to_string()],
            0.0,
            &maxes,
            &cfg,
        );
        assert!(alex_per_set.is_none());
        assert!(alex_total.is_none());

        // Machine logs add directly via effective_reps * 1.0 * 1.0 and are excluded from points matrix
        assert!(!rows.iter().any(|r| r.exercise == "Machine Legs"));
        let mut logs_with_machine = logs;
        logs_with_machine.push(ActivityLogRow {
            id: 5,
            logged_at: "2026-12-16T10:20:00Z".to_string(),
            tournament_date: "2026-12-16".to_string(),
            athlete_id: 1,
            entry_type: "exercise".to_string(),
            item_name: "Machine Legs".to_string(),
            reps: 10.0,
            modifiers: "Standard".to_string(),
            added_load_pct: 1.0,
            effective_reps: 34.2,
            created_by_sub: None,
            is_retroactive: 0,
        });
        let totals_m = compute_day_points_by_athlete(&logs_with_machine, &maxes, &cfg);
        assert!((totals_m[&1] - (245.0 + 34.2)).abs() < 1e-6);
    }

    #[test]
    fn test_summarize_last_logged_set_groups_matching_batch() {
        assert_eq!(summarize_last_logged_set(&[]), None);

        let rows = vec![
            RecentSetRow {
                logged_at: "2026-12-17T20:10:00Z".to_string(),
                item_name: "Pull-ups".to_string(),
                reps: 12.0,
                modifiers: "Explosive, Rings".to_string(),
                added_load_pct: 0.15,
            },
            RecentSetRow {
                logged_at: "2026-12-17T20:10:00Z".to_string(),
                item_name: "Pull-ups".to_string(),
                reps: 12.0,
                modifiers: "Explosive, Rings".to_string(),
                added_load_pct: 0.15,
            },
            RecentSetRow {
                logged_at: "2026-12-17T20:10:00Z".to_string(),
                item_name: "Pull-ups".to_string(),
                reps: 12.0,
                modifiers: "Explosive, Rings".to_string(),
                added_load_pct: 0.15,
            },
            // Earlier set should not be counted into the batch
            RecentSetRow {
                logged_at: "2026-12-17T19:50:00Z".to_string(),
                item_name: "Pull-ups".to_string(),
                reps: 12.0,
                modifiers: "Explosive, Rings".to_string(),
                added_load_pct: 0.15,
            },
        ];

        let last = summarize_last_logged_set(&rows).expect("should summarize last set");
        assert_eq!(last.exercise, "Pull-ups");
        assert_eq!(last.sets, 3);
        assert!((last.reps - 12.0).abs() < 1e-6);
        assert!((last.added_load_pct - 15.0).abs() < 1e-6);
        assert_eq!(
            last.modifiers,
            vec!["Explosive".to_string(), "Rings".to_string()]
        );
    }

    #[test]
    fn test_retroactive_timestamps_and_win_eligible_filter() {
        // CET (UTC+1): 23:55 Berlin == 22:55 UTC
        assert_eq!(
            berlin_date_to_retroactive_utc_iso("2026-12-15"),
            "2026-12-15T22:55:00Z"
        );
        // CEST (UTC+2): 23:55 Berlin == 21:55 UTC
        assert_eq!(
            berlin_date_to_retroactive_utc_iso("2026-07-15"),
            "2026-07-15T21:55:00Z"
        );
        // Shifting date preserves Berlin local HH:MM:SS across CET/CEST
        assert_eq!(
            shift_logged_at_to_berlin_date("2026-12-16T18:30:15Z", "2026-12-15"),
            "2026-12-15T18:30:15Z"
        );
        assert_eq!(
            shift_logged_at_to_berlin_date("2026-12-16T18:30:15Z", "2026-07-15"),
            "2026-07-15T17:30:15Z"
        );

        let cfg = ScoringConfig::default();
        let (_, maxes) = sample_athletes_and_maxes();
        let logs = vec![
            ActivityLogRow {
                id: 1,
                logged_at: "2026-12-15T18:00:00Z".to_string(),
                tournament_date: "2026-12-15".to_string(),
                athlete_id: 1,
                entry_type: "quest".to_string(),
                item_name: "Normal".to_string(),
                reps: 300.0,
                modifiers: "Standard".to_string(),
                added_load_pct: 0.0,
                effective_reps: 300.0,
                created_by_sub: None,
                is_retroactive: 0,
            },
            ActivityLogRow {
                id: 2,
                logged_at: "2026-12-15T22:55:00Z".to_string(),
                tournament_date: "2026-12-15".to_string(),
                athlete_id: 1,
                entry_type: "quest".to_string(),
                item_name: "Backfilled".to_string(),
                reps: 250.0,
                modifiers: "Standard".to_string(),
                added_load_pct: 0.0,
                effective_reps: 250.0,
                created_by_sub: None,
                is_retroactive: 1,
            },
        ];
        let all_pts = compute_day_points_by_athlete(&logs, &maxes, &cfg);
        let win_pts = compute_win_eligible_day_points_by_athlete(&logs, &maxes, &cfg);
        assert!((all_pts[&1] - 550.0).abs() < 1e-6);
        assert!((win_pts[&1] - 300.0).abs() < 1e-6);
    }

    #[test]
    fn test_apply_settled_snapshot_overlay_ignores_unsettled_and_watermark() {
        let mut points_by_id = HashMap::from([(1, 480.0), (2, 300.0)]);
        let mut goal_met_by_id = HashMap::from([(1, false), (2, false)]);
        let settled_json = r#"[{"athlete_id":1,"display_name":"Seb","points":540.0,"goal_met":true,"winner":false},{"athlete_id":2,"display_name":"Felix","points":310.0,"goal_met":false,"winner":false}]"#;

        // 21:30 win-only row (streak_processed_at = None) must not overwrite
        apply_settled_snapshot_overlay(&mut points_by_id, &mut goal_met_by_id, None, settled_json);
        assert!((points_by_id[&1] - 480.0).abs() < 1e-6);
        assert!(!goal_met_by_id[&1]);

        // Imported watermark must not overwrite even when streak_processed_at is Some
        apply_settled_snapshot_overlay(
            &mut points_by_id,
            &mut goal_met_by_id,
            Some("2026-12-17T00:05:00Z"),
            r#"{"imported": true}"#,
        );
        assert!((points_by_id[&1] - 480.0).abs() < 1e-6);
        assert!(!goal_met_by_id[&1]);

        // Settled non-watermark snapshot overrides both points_by_id and goal_met_by_id
        apply_settled_snapshot_overlay(
            &mut points_by_id,
            &mut goal_met_by_id,
            Some("2026-12-17T00:05:00Z"),
            settled_json,
        );
        assert!((points_by_id[&1] - 540.0).abs() < 1e-6);
        assert!(goal_met_by_id[&1]);
        assert!((points_by_id[&2] - 310.0).abs() < 1e-6);
        assert!(!goal_met_by_id[&2]);
    }

    #[test]
    fn test_sanitize_guide_url() {
        assert_eq!(sanitize_guide_url(None), None);
        assert_eq!(sanitize_guide_url(Some("   ".to_string())), None);
        assert_eq!(
            sanitize_guide_url(Some("  https://example.com/guide  ".to_string())),
            Some("https://example.com/guide".to_string())
        );
        assert_eq!(
            sanitize_guide_url(Some("HTTP://example.com/guide".to_string())),
            Some("HTTP://example.com/guide".to_string())
        );
        assert_eq!(
            sanitize_guide_url(Some("javascript:alert(1)".to_string())),
            None
        );
        assert_eq!(
            sanitize_guide_url(Some("ftp://example.com".to_string())),
            None
        );
        assert_eq!(sanitize_guide_url(Some("äöü".to_string())), None);
    }

    #[test]
    fn test_build_streak_repair_banner_rounding_and_restore() {
        let near = build_streak_repair_banner(15, 4999.7);
        assert!(!near.repaired);
        assert_eq!(near.cur_pts_fmt, "4999");
        assert_eq!(near.remaining_fmt, "1");
        assert_eq!(near.restored_streak, 17);

        let done = build_streak_repair_banner(15, 5000.0);
        assert!(done.repaired);
        assert_eq!(done.cur_pts_fmt, "5000");
        assert_eq!(done.remaining_fmt, "0");
        assert_eq!(done.restored_streak, 17);
    }
}

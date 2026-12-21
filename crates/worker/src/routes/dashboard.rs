use crate::auth::AuthUser;
use crate::cron::reconcile_settled_day_streaks;
use crate::db::{
    berlin_date_to_retroactive_utc_iso, build_dashboard_data, compute_day_points_by_athlete,
    compute_preview, fmt_num, fmt_pct_display, fmt_rounded, get_athlete_maxes, get_logs_for_date,
    is_valid_ymd, list_athletes, load_athlete_load_prefs, load_nav_daily_status,
    load_recent_logged_sets, load_scoring_config, now_utc_iso, opt_f64_js, save_athlete_load_prefs,
    today_berlin, ActivityLogRow, AthleteLoadPrefs, AthleteRow, DashboardData, LastSetPrefill,
    NavDailyStatus,
};
use crate::history::{load_maxes_for_date, load_settled_day_snapshot};
use crate::push::maybe_enqueue_overtake_pushes;
use crate::routes::{
    render_daily_status_oob, render_error, render_html, render_html_with_oob,
    render_html_with_oob_and_trigger, NavContext,
};
use crate::wrapped::{load_homepage_banners, load_nav_wrapped_link, WrappedBannerView};
use askama::Template;
use fitness_scoring::{
    high_rep_bonus_threshold, parse_modifiers, reps_needed_for_points, resolve_exercise_spec,
    AthleteMaxes, ScoringConfig,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use url::Url;
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Env, Request, Response, Result};

#[derive(Debug, Clone)]
pub struct QuickChipView {
    pub label: String,
    pub query_string: String,
    pub is_selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassTargetView {
    pub athlete_name: String,
    pub target_rank: usize,
    pub reps: u32,
    pub is_hang: bool,
}

#[derive(Debug, Clone)]
pub struct LogFormView {
    pub active_athletes: Vec<AthleteRow>,
    pub default_athlete_id: i64,
    pub can_select_any_athlete: bool,
    pub is_own_athlete: bool,
    pub selected_exercise: String,
    pub is_hang: bool,
    pub is_machine: bool,
    pub sets: i64,
    pub reps: String,
    pub load_mode: String,
    pub added_load_pct: f64,
    pub added_load_pct_fmt: String,
    pub added_load_kg_fmt: String,
    pub bodyweight_kg_fmt: String,
    pub load_active: bool,
    pub load_badge_label: String,
    pub load_computed_label: String,
    pub selected_modifiers: Vec<String>,
    pub core_exercises: Vec<String>,
    pub variation_exercises: Vec<String>,
    pub machine_exercises: Vec<String>,
    pub modifiers: Vec<(String, String)>,
    pub quick_chips: Vec<QuickChipView>,
    pub today: String,
    pub target_date: String,
}

impl LogFormView {
    pub fn has_mod(&self, name: &str) -> bool {
        self.selected_modifiers
            .iter()
            .any(|m| m.eq_ignore_ascii_case(name))
    }

    pub fn is_pct_chip_selected(&self, pct: &i64) -> bool {
        (self.added_load_pct - (*pct as f64)).abs() < 1e-6
    }

    pub fn is_kg_mode(&self) -> bool {
        self.load_mode == "kg"
    }
}

#[derive(Debug, Clone)]
pub struct SetPreviewView {
    pub is_machine: bool,
    pub load_mult_fmt: String,
    pub machine_missing_msg: Option<String>,
    pub eff_reps_fmt: String,
    pub per_set_fmt: String,
    pub total_pts_fmt: String,
    pub sets: i64,
    pub high_rep_bonus: bool,
    pub has_max: bool,
    pub cur_today_fmt: String,
    pub proj_today_fmt: String,
    pub daily_goal_fmt: String,
    pub proj_goal_met: bool,
    pub already_goal_met: bool,
    pub reps_to_goal: Option<u32>,
    pub pass_target: Option<PassTargetView>,
    pub bonus_threshold: Option<u32>,
    pub beats_max_prev: Option<String>,
    pub cta_label: String,
    pub target_date: String,
    pub is_retroactive_date: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepeatPayload {
    pub athlete_id: i64,
    pub exercise: String,
    pub sets: i64,
    pub reps: String,
    pub added_load_pct: String,
    pub modifiers: String,
    pub tournament_date: Option<String>,
}

impl RepeatPayload {
    pub fn hx_vals_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }
}

#[derive(Debug, Clone)]
pub struct PrBannerView {
    pub athlete_id: i64,
    pub athlete_name: String,
    pub exercise: String,
    pub prev_max_fmt: String,
    pub new_max_fmt: String,
    pub delta_fmt: String,
    pub motivation: &'static str,
    pub beat_max_quest_id: Option<i64>,
    pub beat_max_quest_name: String,
    pub beat_max_quest_points: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UndoPayload {
    pub ids: String,
    pub revert_athlete_id: Option<i64>,
    pub revert_exercise: Option<String>,
    pub revert_prev_max: Option<String>,
    pub revert_max_log_id: Option<i64>,
    pub tournament_date: Option<String>,
}

impl UndoPayload {
    pub fn hx_vals_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| format!("{{\"ids\":\"{}\"}}", self.ids))
    }
}

#[derive(Template)]
#[template(path = "dashboard.html")]
struct DashboardTemplate {
    nav: NavContext,
    wrapped_banners: Vec<WrappedBannerView>,
    data: DashboardData,
    form: LogFormView,
    preview: SetPreviewView,
    daily_goal_fmt: String,
    flash_msg: Option<String>,
    flash_kind: String,
    pr_banner: Option<PrBannerView>,
    goal_celebration: Option<String>,
    undo: Option<UndoPayload>,
    repeat: Option<RepeatPayload>,
}

#[derive(Template)]
#[template(path = "partials/log_form.html")]
struct LogFormPartial {
    form: LogFormView,
    preview: SetPreviewView,
}

#[derive(Template)]
#[template(path = "partials/dashboard_body.html")]
struct DashboardBodyPartial {
    data: DashboardData,
    daily_goal_fmt: String,
    flash_msg: Option<String>,
    flash_kind: String,
    pr_banner: Option<PrBannerView>,
    goal_celebration: Option<String>,
    undo: Option<UndoPayload>,
    repeat: Option<RepeatPayload>,
}

#[derive(Template)]
#[template(path = "partials/set_preview.html")]
struct SetPreviewPartial {
    preview: SetPreviewView,
}

#[derive(Template)]
#[template(path = "partials/log_cta_oob.html")]
struct LogCtaOobPartial {
    cta_label: String,
}

#[derive(Template)]
#[template(path = "partials/quick_chips.html")]
struct QuickChipsPartial {
    quick_chips: Vec<QuickChipView>,
    oob: bool,
}

fn build_quick_chips(
    recent_sets: &[LastSetPrefill],
    athlete_id: i64,
    selected_exercise: &str,
    selected_reps: &str,
    selected_sets: i64,
    selected_load_pct: f64,
    selected_modifiers: &[String],
    scoring: &ScoringConfig,
) -> Vec<QuickChipView> {
    let normalize_mods = |mods: &[String]| -> Vec<String> {
        let mut out: Vec<String> = mods
            .iter()
            .filter(|m| m.as_str() != "Standard")
            .map(|m| m.to_ascii_lowercase())
            .collect();
        out.sort();
        out.dedup();
        out
    };
    let sel_mods = normalize_mods(selected_modifiers);
    let sel_reps_val = selected_reps.parse::<f64>().ok();

    recent_sets
        .iter()
        .filter(|s| {
            scoring
                .exercises
                .iter()
                .any(|e| e.is_active && e.name == s.exercise)
        })
        .take(3)
        .map(|s| {
            let is_machine = scoring.is_machine_exercise(&s.exercise);
            let is_hang = s.exercise == "Hang (sec)";
            let sets = s.sets.clamp(1, 20);
            let reps_fmt = fmt_rounded(s.reps);
            let sets_prefix = if sets > 1 {
                format!("{sets}×")
            } else {
                String::new()
            };
            let reps_unit = if is_hang { "s" } else { "" };
            let load_suffix = if s.added_load_pct > 1e-6 {
                if is_machine {
                    format!(" @ {}%", fmt_pct_display(s.added_load_pct))
                } else {
                    format!(" (+{}%)", fmt_pct_display(s.added_load_pct))
                }
            } else {
                String::new()
            };
            let active_mods: Vec<String> = s
                .modifiers
                .iter()
                .filter(|m| {
                    m.as_str() != "Standard"
                        && scoring
                            .modifiers
                            .iter()
                            .any(|sm| sm.is_active && sm.name.eq_ignore_ascii_case(m))
                })
                .cloned()
                .collect();
            let mods_param = if active_mods.is_empty() {
                "Standard".to_string()
            } else {
                active_mods.join(",")
            };
            let mode = if is_machine {
                "machine"
            } else {
                "calisthenics"
            };
            let query_string = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("athlete_id", &athlete_id.to_string())
                .append_pair("mode", mode)
                .append_pair("exercise", &s.exercise)
                .append_pair("reps", &fmt_num(s.reps))
                .append_pair("sets", &sets.to_string())
                .append_pair("added_load_pct", &fmt_num(s.added_load_pct))
                .append_pair("modifiers", &mods_param)
                .finish();
            let is_selected = s.exercise == selected_exercise
                && sets == selected_sets
                && sel_reps_val
                    .map(|r| (r - s.reps).abs() < 1e-6)
                    .unwrap_or(false)
                && (s.added_load_pct - selected_load_pct).abs() < 0.05
                && normalize_mods(&active_mods) == sel_mods;

            QuickChipView {
                label: format!(
                    "{sets_prefix}{reps_fmt}{reps_unit} {}{load_suffix}",
                    s.exercise
                ),
                query_string,
                is_selected,
            }
        })
        .collect()
}

fn render_quick_chips_oob(quick_chips: Vec<QuickChipView>) -> Result<String> {
    QuickChipsPartial {
        quick_chips,
        oob: true,
    }
    .render()
    .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))
}

fn find_next_athlete_to_pass(
    athlete_id: i64,
    day_points: &HashMap<i64, f64>,
    athletes: &[AthleteRow],
) -> Option<(String, usize, f64)> {
    let my_pts = day_points.get(&athlete_id).copied().unwrap_or(0.0);
    let mut ranked: Vec<(&AthleteRow, f64)> = athletes
        .iter()
        .filter_map(|a| {
            let pts = day_points.get(&a.id).copied().unwrap_or(0.0);
            (pts > 0.0).then_some((a, pts))
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.id.cmp(&b.0.id)));

    let mut target: Option<(usize, &AthleteRow, f64)> = None;
    for (idx, (a, pts)) in ranked.iter().enumerate() {
        if a.id == athlete_id || *pts <= my_pts + 1e-6 {
            continue;
        }
        match target {
            None => target = Some((idx + 1, a, *pts)),
            Some((_, prev_a, prev_pts)) => {
                if *pts < prev_pts - 1e-6 || ((*pts - prev_pts).abs() <= 1e-6 && a.id < prev_a.id) {
                    target = Some((idx + 1, a, *pts));
                }
            }
        }
    }

    target.map(|(rank, a, pts)| {
        let needed = (pts - my_pts).floor() + 1.0;
        (a.display_name.clone(), rank, needed)
    })
}

fn parse_form_pairs(body: &str) -> (HashMap<String, String>, Vec<String>) {
    let mut single = HashMap::new();
    let mut modifiers = Vec::new();
    for (k, v) in url::form_urlencoded::parse(body.as_bytes()).into_owned() {
        if k == "modifiers" {
            for part in parse_modifiers(&v) {
                if part != "Standard" && !modifiers.contains(&part) {
                    modifiers.push(part);
                }
            }
        } else {
            single.insert(k, v);
        }
    }
    if modifiers.is_empty() {
        modifiers.push("Standard".to_string());
    }
    (single, modifiers)
}

fn resolve_target_athlete(
    user: &AuthUser,
    requested_id: Option<i64>,
    athletes: &[AthleteRow],
) -> Option<i64> {
    if user.is_organizer {
        if let Some(id) = requested_id {
            if athletes.iter().any(|a| a.id == id) {
                return Some(id);
            }
        }
    }
    user.athlete.as_ref().map(|a| a.id).or_else(|| {
        if user.is_organizer {
            athletes.first().map(|a| a.id)
        } else {
            None
        }
    })
}

pub(crate) fn resolve_target_date(user: &AuthUser, requested: Option<&str>, today: &str) -> String {
    if user.is_organizer {
        if let Some(d) = requested.map(str::trim).filter(|s| !s.is_empty()) {
            if is_valid_ymd(d) && d <= today {
                return d.to_string();
            }
        }
    }
    today.to_string()
}

fn parse_nonneg_f64(raw: Option<&String>) -> Option<f64> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    let normalized = s.replace(',', ".");
    let v: f64 = normalized.parse().ok()?;
    if v.is_finite() && v >= 0.0 {
        Some(v)
    } else {
        None
    }
}

fn parse_positive_f64(raw: Option<&String>) -> Option<f64> {
    parse_nonneg_f64(raw).filter(|v| *v > 0.0)
}

fn normalize_load_mode(raw: Option<&str>) -> &'static str {
    if raw == Some("kg") {
        "kg"
    } else {
        "pct"
    }
}

#[derive(Debug, Clone, PartialEq)]
enum ResolvedLoad {
    Pct(f64),
    MissingBodyweight,
}

fn resolve_load_from_form(form: &HashMap<String, String>) -> ResolvedLoad {
    let mode = normalize_load_mode(form.get("load_mode").map(String::as_str));
    if mode == "kg" {
        let kg = parse_nonneg_f64(form.get("added_load_kg")).unwrap_or(0.0);
        if kg <= 0.0 {
            return ResolvedLoad::Pct(0.0);
        }
        match parse_positive_f64(form.get("bodyweight_kg")) {
            Some(bw) => ResolvedLoad::Pct((kg / bw) * 100.0),
            None => ResolvedLoad::MissingBodyweight,
        }
    } else {
        let pct = parse_nonneg_f64(form.get("added_load_pct")).unwrap_or(0.0);
        ResolvedLoad::Pct(pct)
    }
}

fn resolve_log_form_defaults(
    last_set: Option<LastSetPrefill>,
    scoring: &ScoringConfig,
) -> (String, i64, String, f64, f64, Vec<String>) {
    if let Some(last) = last_set {
        let is_active_exercise = scoring
            .exercises
            .iter()
            .any(|e| e.is_active && e.name == last.exercise);
        if is_active_exercise {
            let sets = last.sets.clamp(1, 20);
            let reps_val = if last.reps.is_finite() && last.reps > 0.0 {
                last.reps
            } else {
                10.0
            };
            let load_pct = if last.added_load_pct.is_finite() && last.added_load_pct > 0.0 {
                last.added_load_pct
            } else {
                0.0
            };
            let active_mods: Vec<String> = last
                .modifiers
                .into_iter()
                .filter(|m| {
                    m != "Standard"
                        && scoring
                            .modifiers
                            .iter()
                            .any(|sm| sm.is_active && sm.name.eq_ignore_ascii_case(m))
                })
                .collect();
            let mods = if active_mods.is_empty() {
                vec!["Standard".to_string()]
            } else {
                active_mods
            };
            return (
                last.exercise,
                sets,
                fmt_num(reps_val),
                reps_val,
                load_pct,
                mods,
            );
        }
    }
    (
        scoring.default_exercise_name().to_string(),
        1,
        "10".to_string(),
        10.0,
        0.0,
        vec!["Standard".to_string()],
    )
}

#[allow(clippy::too_many_arguments)]
fn build_log_form_view(
    active_athletes: Vec<AthleteRow>,
    default_athlete_id: i64,
    can_select_any_athlete: bool,
    is_own_athlete: bool,
    selected_exercise: String,
    sets: i64,
    reps: String,
    added_load_pct: f64,
    saved_prefs: Option<&AthleteLoadPrefs>,
    selected_modifiers: Vec<String>,
    quick_chips: Vec<QuickChipView>,
    today: String,
    target_date: String,
    scoring: &ScoringConfig,
) -> LogFormView {
    let is_hang = selected_exercise == "Hang (sec)";
    let is_machine = scoring.is_machine_exercise(&selected_exercise);
    let pct_clean = added_load_pct.max(0.0);
    let bodyweight_kg = if is_own_athlete {
        saved_prefs
            .and_then(|p| p.bodyweight_kg)
            .filter(|v| v.is_finite() && *v > 0.0)
    } else {
        None
    };
    let preferred_mode = if is_own_athlete {
        saved_prefs.map(|p| p.load_input_mode.as_str())
    } else {
        None
    };
    let load_mode = if is_machine {
        if pct_clean <= 1e-6 || bodyweight_kg.is_some() {
            "kg"
        } else {
            "pct"
        }
    } else if pct_clean > 1e-6 && bodyweight_kg.is_none() && preferred_mode == Some("kg") {
        "pct"
    } else {
        normalize_load_mode(preferred_mode)
    };
    let added_load_kg = match bodyweight_kg {
        Some(bw) if pct_clean > 1e-6 => ((pct_clean / 100.0) * bw * 10.0).round() / 10.0,
        _ => 0.0,
    };

    let pct_display = fmt_pct_display(pct_clean);
    let kg_display = fmt_num(added_load_kg);
    let load_active = is_machine || pct_clean > 1e-6;

    let (load_badge_label, load_computed_label) = if is_machine && load_mode == "kg" {
        if added_load_kg > 1e-6 {
            if bodyweight_kg.is_some() {
                (
                    format!("Load: {kg_display} kg ({pct_display}%)"),
                    format!("= {pct_display}% BW"),
                )
            } else {
                (
                    format!("Load: {kg_display} kg"),
                    "Enter bodyweight".to_string(),
                )
            }
        } else {
            ("Load".to_string(), "Enter weight".to_string())
        }
    } else if load_mode == "kg" {
        if added_load_kg > 1e-6 {
            if bodyweight_kg.is_some() {
                (
                    format!("Load: +{kg_display} kg ({pct_display}%)"),
                    format!("= +{pct_display}% BW"),
                )
            } else {
                (
                    format!("Load: +{kg_display} kg"),
                    "Enter bodyweight".to_string(),
                )
            }
        } else {
            ("+ Load".to_string(), "= 0% BW".to_string())
        }
    } else if is_machine {
        (format!("Load: {pct_display}%"), String::new())
    } else if load_active {
        (format!("Load: +{pct_display}%"), String::new())
    } else {
        ("+ Load".to_string(), String::new())
    };

    LogFormView {
        active_athletes,
        default_athlete_id,
        can_select_any_athlete,
        is_own_athlete,
        selected_exercise,
        is_hang,
        is_machine,
        sets,
        reps,
        load_mode: load_mode.to_string(),
        added_load_pct: pct_clean,
        added_load_pct_fmt: fmt_pct_display(pct_clean),
        added_load_kg_fmt: kg_display,
        bodyweight_kg_fmt: bodyweight_kg.map(fmt_num).unwrap_or_default(),
        load_active,
        load_badge_label,
        load_computed_label,
        selected_modifiers,
        core_exercises: scoring
            .active_core_exercises()
            .into_iter()
            .map(|e| e.name.clone())
            .collect(),
        variation_exercises: scoring
            .active_variation_exercises()
            .into_iter()
            .map(|e| e.name.clone())
            .collect(),
        machine_exercises: scoring
            .active_machine_exercises()
            .into_iter()
            .map(|e| e.name.clone())
            .collect(),
        modifiers: scoring
            .active_modifiers()
            .into_iter()
            .map(|m| (m.name.clone(), m.display_label()))
            .collect(),
        quick_chips,
        today,
        target_date,
    }
}

const PR_MOTIVATIONS: [&str; 5] = [
    "New ceiling unlocked — your profile max and progression chart updated automatically.",
    "Stronger than yesterday! Your core max just leveled up.",
    "New personal best locked in — keep riding the momentum!",
    "Limit broken! Your max has been bumped automatically.",
    "Beast mode! That PR is now recorded in your max history.",
];

#[allow(clippy::too_many_arguments)]
async fn build_set_preview(
    db: &D1Database,
    athlete_id: i64,
    exercise: &str,
    sets: i64,
    reps: f64,
    load_pct_val: f64,
    missing_bodyweight: bool,
    modifiers: &[String],
    athlete_maxes: &[AthleteMaxes],
    active_athletes: &[AthleteRow],
    logs_for_target_opt: Option<&[ActivityLogRow]>,
    target_date: &str,
    today: &str,
    scoring: &ScoringConfig,
) -> Result<SetPreviewView> {
    let is_machine = scoring.is_machine_exercise(exercise);
    let machine_missing_msg = if is_machine {
        if missing_bodyweight {
            Some("Enter bodyweight (kg)".to_string())
        } else if load_pct_val <= 1e-6 {
            Some("Enter machine weight (> 0)".to_string())
        } else {
            None
        }
    } else {
        None
    };
    let clean_modifiers_owned;
    let effective_modifiers = if is_machine {
        clean_modifiers_owned = vec!["Standard".to_string()];
        clean_modifiers_owned.as_slice()
    } else {
        modifiers
    };

    let added_load_pct = load_pct_val.max(0.0) / 100.0;
    let breakdown = fitness_scoring::score_set(
        scoring,
        athlete_id,
        exercise,
        reps,
        effective_modifiers,
        added_load_pct,
        athlete_maxes,
    );
    let (eff_reps, per_set, total, high_rep_bonus) = if machine_missing_msg.is_some() {
        (0.0, None, None, false)
    } else {
        let ps = breakdown.points;
        let tot = ps.map(|p| p * (sets.max(1) as f64));
        (
            breakdown.effective_reps,
            ps,
            tot,
            breakdown.high_rep_bonus_applied,
        )
    };
    let load_mult_fmt = if machine_missing_msg.is_some() {
        "—".to_string()
    } else {
        format!("{:.2}", breakdown.load_scaler)
    };

    let is_retroactive_date = target_date < today;
    let snapshot_pts = if is_retroactive_date {
        load_settled_day_snapshot(db, target_date)
            .await?
            .and_then(|entries| {
                entries
                    .into_iter()
                    .find(|e| e.athlete_id == athlete_id)
                    .map(|e| e.points)
            })
    } else {
        None
    };
    let (cur_today, owned_day_points) = match snapshot_pts {
        Some(pts) => (pts, None),
        None => {
            let owned_logs;
            let logs_for_day = match logs_for_target_opt {
                Some(l) => l,
                None => {
                    owned_logs = get_logs_for_date(db, target_date).await?;
                    &owned_logs
                }
            };
            let day_points = compute_day_points_by_athlete(logs_for_day, athlete_maxes, scoring);
            let cur = day_points.get(&athlete_id).copied().unwrap_or(0.0);
            (cur, Some(day_points))
        }
    };
    let proj_today = cur_today + total.unwrap_or(0.0);
    let daily_goal = scoring.settings.daily_goal_points;
    let already_goal_met = cur_today >= daily_goal;
    let proj_goal_met = proj_today >= daily_goal;

    let reps_to_goal = if !already_goal_met && machine_missing_msg.is_none() {
        reps_needed_for_points(
            scoring,
            athlete_id,
            exercise,
            effective_modifiers,
            added_load_pct,
            daily_goal - cur_today,
            athlete_maxes,
        )
    } else {
        None
    };

    let pass_target = if already_goal_met
        && !is_retroactive_date
        && machine_missing_msg.is_none()
        && !crate::cron::is_berlin_win_cutoff_reached(chrono::Utc::now())
    {
        owned_day_points.as_ref().and_then(|pts_map| {
            let (name, rank, needed_pts) =
                find_next_athlete_to_pass(athlete_id, pts_map, active_athletes)?;
            let reps_needed = reps_needed_for_points(
                scoring,
                athlete_id,
                exercise,
                effective_modifiers,
                added_load_pct,
                needed_pts,
                athlete_maxes,
            )?;
            Some(PassTargetView {
                athlete_name: name,
                target_rank: rank,
                reps: reps_needed,
                is_hang: exercise == "Hang (sec)",
            })
        })
    } else {
        None
    };

    let (base_ex, _) = resolve_exercise_spec(scoring, exercise);
    let athlete_base_max = athlete_maxes
        .iter()
        .find(|a| a.athlete_id == athlete_id)
        .and_then(|a| a.maxes.get(base_ex).copied().flatten());
    let bonus_threshold = high_rep_bonus_threshold(
        scoring,
        exercise,
        effective_modifiers,
        added_load_pct,
        athlete_base_max,
    );

    let beats_max_prev = if !is_retroactive_date && scoring.is_core_exercise(exercise) && reps > 0.0
    {
        athlete_base_max
            .filter(|pm| reps > *pm + 1e-6)
            .map(fmt_rounded)
    } else {
        None
    };

    let reps_unit = if exercise == "Hang (sec)" { "s" } else { "" };
    let qty_prefix = if sets > 1 {
        format!("{sets} × {}{reps_unit}", fmt_rounded(reps))
    } else {
        format!("{}{reps_unit}", fmt_rounded(reps))
    };
    let cta_label = match total {
        Some(t) if reps > 0.0 => format!("Log {qty_prefix} {exercise} (+{} pts)", fmt_rounded(t)),
        _ if reps > 0.0 => format!("Log {qty_prefix} {exercise}"),
        _ => format!("Log {exercise}"),
    };

    Ok(SetPreviewView {
        is_machine,
        load_mult_fmt,
        machine_missing_msg,
        eff_reps_fmt: fmt_rounded(eff_reps * (sets as f64)),
        per_set_fmt: per_set.map(fmt_rounded).unwrap_or_else(|| "—".to_string()),
        total_pts_fmt: total.map(fmt_rounded).unwrap_or_else(|| "—".to_string()),
        sets,
        high_rep_bonus,
        has_max: per_set.is_some(),
        cur_today_fmt: fmt_rounded(cur_today),
        proj_today_fmt: fmt_rounded(proj_today),
        daily_goal_fmt: fmt_rounded(daily_goal),
        proj_goal_met,
        already_goal_met,
        reps_to_goal,
        pass_target,
        bonus_threshold,
        beats_max_prev,
        cta_label,
        target_date: target_date.to_string(),
        is_retroactive_date,
    })
}

fn format_logged_button_label(sets: i64, total_pts: Option<f64>) -> String {
    let prefix = if sets > 1 {
        format!("Logged {sets} sets!")
    } else {
        "Logged!".to_string()
    };
    match total_pts {
        Some(t) => format!("{prefix} +{} pts", fmt_rounded(t)),
        None => prefix,
    }
}

fn build_set_logged_trigger_json(
    sets: i64,
    total_pts: Option<f64>,
    logged_at_iso: Option<&str>,
    is_today_own_set: bool,
) -> String {
    let label = format_logged_button_label(sets, total_pts);
    serde_json::json!({
        "ft:setLogged": {
            "label": label,
            "loggedAt": logged_at_iso,
            "isTodayOwnSet": is_today_own_set,
        }
    })
    .to_string()
}

fn render_preview_oob_bundle(
    preview: &SetPreviewView,
    include_preview_box: bool,
) -> Result<String> {
    let mut out = String::new();
    if include_preview_box {
        let box_html = SetPreviewPartial {
            preview: preview.clone(),
        }
        .render()
        .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))?;
        out.push_str("<div id=\"set-preview\" hx-swap-oob=\"innerHTML\">");
        out.push_str(&box_html);
        out.push_str("</div>\n");
    }
    let cta_html = LogCtaOobPartial {
        cta_label: preview.cta_label.clone(),
    }
    .render()
    .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))?;
    out.push_str(&cta_html);
    Ok(out)
}

pub async fn get_dashboard(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let url: Url = req.url()?;
    let requested_date = url
        .query_pairs()
        .find(|(k, _)| k == "date")
        .map(|(_, v)| v.into_owned())
        .filter(|d| is_valid_ymd(d))
        .unwrap_or_else(today_berlin);

    let scoring = load_scoring_config(db).await?;
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let data = build_dashboard_data(db, &requested_date, my_athlete_id, &scoring).await?;
    let default_athlete_id = my_athlete_id
        .or_else(|| data.active_athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let athlete_maxes = get_athlete_maxes(db, &data.active_athletes, &scoring).await?;
    let recent_sets = load_recent_logged_sets(db, default_athlete_id, 3).await?;
    let last_set = recent_sets.first().cloned();
    let is_own_athlete = my_athlete_id == Some(default_athlete_id);
    let saved_prefs = if is_own_athlete {
        load_athlete_load_prefs(db, default_athlete_id).await?
    } else {
        None
    };
    let (
        default_exercise,
        default_sets,
        default_reps_str,
        default_reps_val,
        default_load_pct,
        default_mods,
    ) = resolve_log_form_defaults(last_set, &scoring);
    let quick_chips = build_quick_chips(
        &recent_sets,
        default_athlete_id,
        &default_exercise,
        &default_reps_str,
        default_sets,
        default_load_pct,
        &default_mods,
        &scoring,
    );
    let today = today_berlin();
    let preview = build_set_preview(
        db,
        default_athlete_id,
        &default_exercise,
        default_sets,
        default_reps_val,
        default_load_pct,
        false,
        &default_mods,
        &athlete_maxes,
        &data.active_athletes,
        None,
        &today,
        &today,
        &scoring,
    )
    .await?;

    let form = build_log_form_view(
        data.active_athletes.clone(),
        default_athlete_id,
        user.is_organizer,
        is_own_athlete,
        default_exercise,
        default_sets,
        default_reps_str,
        default_load_pct,
        saved_prefs.as_ref(),
        default_mods,
        quick_chips,
        today.clone(),
        today,
        &scoring,
    );

    let nav_status = if let Some(me) = user.athlete.as_ref() {
        let today = today_berlin();
        let today_pts = if data.is_today {
            data.my_today_points
        } else {
            let today_logs = get_logs_for_date(db, &today).await?;
            compute_day_points_by_athlete(&today_logs, &athlete_maxes, &scoring)
                .get(&me.id)
                .copied()
                .unwrap_or(0.0)
        };
        let cur_streak = data
            .active_athletes
            .iter()
            .find(|a| a.id == me.id)
            .map(|a| a.current_streak)
            .unwrap_or(me.current_streak);
        Some(NavDailyStatus::from_values(today_pts, cur_streak, &scoring))
    } else {
        None
    };

    let wrapped_banners = load_homepage_banners(db, user.is_organizer)
        .await
        .unwrap_or_default();
    let wrapped_link = load_nav_wrapped_link(db, user.is_organizer)
        .await
        .unwrap_or(None);

    let tpl = DashboardTemplate {
        nav: NavContext::from_user_with_status(user, "dashboard", nav_status)
            .with_wrapped_link(wrapped_link),
        wrapped_banners,
        daily_goal_fmt: fmt_rounded(scoring.settings.daily_goal_points),
        data,
        form,
        preview,
        flash_msg: None,
        flash_kind: "ok".to_string(),
        pr_banner: None,
        goal_celebration: None,
        undo: None,
        repeat: None,
    };
    render_html(&tpl, 200)
}

pub async fn get_log_form_partial(
    req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let url = req.url()?;
    let params: HashMap<String, String> = url.query_pairs().into_owned().collect();

    let scoring = load_scoring_config(db).await?;
    let active_athletes = list_athletes(db, true).await?;
    let requested_id = params.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let athlete_id = resolve_target_athlete(user, requested_id, &active_athletes)
        .or_else(|| active_athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let recent_sets = load_recent_logged_sets(db, athlete_id, 3).await?;
    let last_set = recent_sets.first().cloned();
    let (default_exercise, default_sets, default_reps, _, default_load_pct, default_mods) =
        resolve_log_form_defaults(last_set, &scoring);

    let requested_mode = params.get("mode").map(String::as_str);
    let requested_exercise = params
        .get("exercise")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let (selected_exercise, added_load_pct, selected_modifiers) =
        match (requested_exercise, requested_mode) {
            (Some(ex), _) => {
                let load =
                    parse_nonneg_f64(params.get("added_load_pct")).unwrap_or(default_load_pct);
                let mods = if scoring.is_machine_exercise(ex) {
                    vec!["Standard".to_string()]
                } else {
                    params
                        .get("modifiers")
                        .map(|s| parse_modifiers(s))
                        .unwrap_or(default_mods)
                };
                (ex.to_string(), load, mods)
            }
            (None, Some("machine")) => {
                let ex = if scoring.is_machine_exercise(&default_exercise) {
                    default_exercise
                } else {
                    scoring
                        .default_machine_exercise_name()
                        .unwrap_or_else(|| scoring.default_exercise_name())
                        .to_string()
                };
                (ex, 0.0, vec!["Standard".to_string()])
            }
            (None, Some("calisthenics")) => {
                let ex = if scoring.is_machine_exercise(&default_exercise) {
                    scoring.default_exercise_name().to_string()
                } else {
                    default_exercise
                };
                (ex, 0.0, vec!["Standard".to_string()])
            }
            (None, _) => {
                let load =
                    parse_nonneg_f64(params.get("added_load_pct")).unwrap_or(default_load_pct);
                let mods = params
                    .get("modifiers")
                    .map(|s| parse_modifiers(s))
                    .unwrap_or(default_mods);
                (default_exercise, load, mods)
            }
        };
    let sets = params
        .get("sets")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(default_sets)
        .clamp(1, 20);
    let reps = params
        .get("reps")
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_reps);

    let is_own_athlete = user.athlete.as_ref().map(|a| a.id) == Some(athlete_id);
    let saved_prefs = if is_own_athlete {
        load_athlete_load_prefs(db, athlete_id).await?
    } else {
        None
    };

    let today = today_berlin();
    let target_date = resolve_target_date(
        user,
        params.get("tournament_date").map(String::as_str),
        &today,
    );
    let target_maxes = if target_date < today {
        load_maxes_for_date(db, &target_date, &today, &scoring).await?
    } else {
        get_athlete_maxes(db, &active_athletes, &scoring).await?
    };
    let quick_chips = build_quick_chips(
        &recent_sets,
        athlete_id,
        &selected_exercise,
        &reps,
        sets,
        added_load_pct,
        &selected_modifiers,
        &scoring,
    );
    let reps_val = reps.parse::<f64>().unwrap_or(0.0).max(0.0);
    let preview = build_set_preview(
        db,
        athlete_id,
        &selected_exercise,
        sets,
        reps_val,
        added_load_pct,
        false,
        &selected_modifiers,
        &target_maxes,
        &active_athletes,
        None,
        &target_date,
        &today,
        &scoring,
    )
    .await?;

    let tpl = LogFormPartial {
        form: build_log_form_view(
            active_athletes,
            athlete_id,
            user.is_organizer,
            is_own_athlete,
            selected_exercise,
            sets,
            reps,
            added_load_pct,
            saved_prefs.as_ref(),
            selected_modifiers,
            quick_chips,
            today,
            target_date,
            &scoring,
        ),
        preview,
    };
    render_html(&tpl, 200)
}

pub async fn post_save_load_prefs(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let Some(me) = user.athlete.as_ref() else {
        return Ok(Response::empty()?.with_status(204));
    };
    let body = req.text().await?;
    let (form, _) = parse_form_pairs(&body);

    let mode_update = form
        .get("load_mode")
        .map(String::as_str)
        .filter(|m| *m == "kg" || *m == "pct");

    let bw_update = if let Some(raw_bw) = form.get("bodyweight_kg") {
        let trimmed = raw_bw.trim();
        if trimmed.is_empty() {
            Some(None)
        } else {
            parse_positive_f64(Some(raw_bw))
                .filter(|v| *v <= 1000.0)
                .map(Some)
        }
    } else {
        None
    };

    if mode_update.is_some() || bw_update.is_some() {
        save_athlete_load_prefs(db, me.id, bw_update, mode_update).await?;
    }
    Ok(Response::empty()?.with_status(204))
}

pub async fn post_preview(mut req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let body = req.text().await?;
    let (form, modifiers) = parse_form_pairs(&body);

    let athletes_rows = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let Some(athlete_id) = resolve_target_athlete(user, requested_id, &athletes_rows) else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Ask an organizer to link your Kanidm account to an athlete profile.",
        );
    };

    let scoring = load_scoring_config(db).await?;
    let exercise = form
        .get("exercise")
        .map(String::as_str)
        .unwrap_or_else(|| scoring.default_exercise_name());
    let sets: i64 = form
        .get("sets")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let reps: f64 = form
        .get("reps")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
        .max(0.0);
    let (load_pct_val, missing_bodyweight) = match resolve_load_from_form(&form) {
        ResolvedLoad::Pct(p) => (p, false),
        ResolvedLoad::MissingBodyweight => (0.0, true),
    };

    let today = today_berlin();
    let target_date = resolve_target_date(
        user,
        form.get("tournament_date").map(String::as_str),
        &today,
    );
    let target_maxes = if target_date < today {
        load_maxes_for_date(db, &target_date, &today, &scoring).await?
    } else {
        get_athlete_maxes(db, &athletes_rows, &scoring).await?
    };
    let preview = build_set_preview(
        db,
        athlete_id,
        exercise,
        sets,
        reps,
        load_pct_val,
        missing_bodyweight,
        &modifiers,
        &target_maxes,
        &athletes_rows,
        None,
        &target_date,
        &today,
        &scoring,
    )
    .await?;

    let oob_html = render_preview_oob_bundle(&preview, false)?;
    let tpl = SetPreviewPartial { preview };
    render_html_with_oob(&tpl, &oob_html, 200)
}

pub async fn post_log_set(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let body = req.text().await?;
    let (form, modifiers) = parse_form_pairs(&body);

    let athletes_rows = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let Some(athlete_id) = resolve_target_athlete(user, requested_id, &athletes_rows) else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Your Kanidm account is not linked to an athlete profile yet. Ask an organizer to link you in /admin.",
        );
    };

    let scoring = load_scoring_config(db).await?;
    let exercise = form
        .get("exercise")
        .map(String::as_str)
        .unwrap_or_else(|| scoring.default_exercise_name())
        .trim();
    let is_machine = scoring.is_machine_exercise(exercise);
    let modifiers = if is_machine {
        vec!["Standard".to_string()]
    } else {
        modifiers
    };
    let sets: i64 = form
        .get("sets")
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let reps: f64 = form.get("reps").and_then(|s| s.parse().ok()).unwrap_or(0.0);

    if reps <= 0.0 || !reps.is_finite() {
        let today = today_berlin();
        let data =
            build_dashboard_data(db, &today, user.athlete.as_ref().map(|a| a.id), &scoring).await?;
        let tpl = DashboardBodyPartial {
            daily_goal_fmt: fmt_rounded(scoring.settings.daily_goal_points),
            data,
            flash_msg: Some("Reps must be greater than 0.".to_string()),
            flash_kind: "error".to_string(),
            pr_banner: None,
            goal_celebration: None,
            undo: None,
            repeat: None,
        };
        return render_html(&tpl, 200);
    }

    let added_load_pct_val = match resolve_load_from_form(&form) {
        ResolvedLoad::Pct(p) => p,
        ResolvedLoad::MissingBodyweight => {
            let today = today_berlin();
            let data =
                build_dashboard_data(db, &today, user.athlete.as_ref().map(|a| a.id), &scoring)
                    .await?;
            let msg = if is_machine {
                "Enter your bodyweight (kg) to calculate machine load."
            } else {
                "Enter your bodyweight (kg) in the Load picker to calculate added load."
            };
            let tpl = DashboardBodyPartial {
                daily_goal_fmt: fmt_rounded(scoring.settings.daily_goal_points),
                data,
                flash_msg: Some(msg.to_string()),
                flash_kind: "error".to_string(),
                pr_banner: None,
                goal_celebration: None,
                undo: None,
                repeat: None,
            };
            return render_html(&tpl, 200);
        }
    };
    if is_machine && added_load_pct_val <= 1e-6 {
        let today = today_berlin();
        let data =
            build_dashboard_data(db, &today, user.athlete.as_ref().map(|a| a.id), &scoring).await?;
        let tpl = DashboardBodyPartial {
            daily_goal_fmt: fmt_rounded(scoring.settings.daily_goal_points),
            data,
            flash_msg: Some("Enter the machine weight (> 0) to log a machine set.".to_string()),
            flash_kind: "error".to_string(),
            pr_banner: None,
            goal_celebration: None,
            undo: None,
            repeat: None,
        };
        return render_html(&tpl, 200);
    }
    let added_load_pct: f64 = added_load_pct_val / 100.0;

    if user.athlete.as_ref().map(|a| a.id) == Some(athlete_id) {
        let mode_update = if is_machine {
            None
        } else {
            form.get("load_mode")
                .map(String::as_str)
                .filter(|m| *m == "kg" || *m == "pct")
        };
        let bw_update = parse_positive_f64(form.get("bodyweight_kg"))
            .filter(|v| *v <= 1000.0)
            .map(Some);
        if mode_update.is_some() || bw_update.is_some() {
            let _ = save_athlete_load_prefs(db, athlete_id, bw_update, mode_update).await;
        }
    }

    let now_iso = now_utc_iso();
    let today = today_berlin();
    let target_date = resolve_target_date(
        user,
        form.get("tournament_date").map(String::as_str),
        &today,
    );
    let is_past_date = target_date < today;
    let logged_at_iso = if is_past_date {
        berlin_date_to_retroactive_utc_iso(&target_date)
    } else {
        now_iso.clone()
    };
    let is_retroactive: i64 = if is_past_date { 1 } else { 0 };
    let mut target_maxes = if is_past_date {
        load_maxes_for_date(db, &target_date, &today, &scoring).await?
    } else {
        get_athlete_maxes(db, &athletes_rows, &scoring).await?
    };

    // Snapshot athlete's pre-set daily points so we can detect crossing the daily goal
    let pre_logs = get_logs_for_date(db, &target_date).await?;
    let pre_day_pts = compute_day_points_by_athlete(&pre_logs, &target_maxes, &scoring);
    let cur_target_pts = pre_day_pts.get(&athlete_id).copied().unwrap_or(0.0);

    let athlete_name = athletes_rows
        .iter()
        .find(|a| a.id == athlete_id)
        .map(|a| a.display_name.as_str())
        .unwrap_or("Athlete");

    // Auto-increase core max only when logging for today (not retroactive past-date edits)
    let mut revert_athlete_id: Option<i64> = None;
    let mut revert_exercise: Option<String> = None;
    let mut revert_prev_max: Option<String> = None;
    let mut revert_max_log_id: Option<i64> = None;
    let mut pr_banner: Option<PrBannerView> = None;
    let mut initial_max_note: Option<String> = None;

    if !is_past_date && scoring.is_core_exercise(exercise) {
        let prev_max = target_maxes
            .iter()
            .find(|a| a.athlete_id == athlete_id)
            .and_then(|a| a.maxes.get(exercise).copied().flatten());
        let should_bump = prev_max.map(|pm| reps > pm + 1e-6).unwrap_or(true);
        if should_bump {
            #[derive(Deserialize)]
            struct MaxLogIdRow {
                id: i64,
            }
            db.prepare(
                "INSERT INTO athlete_maxes (athlete_id, exercise, max_reps, updated_at) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(athlete_id, exercise) DO UPDATE SET max_reps = ?3, updated_at = ?4",
            )
            .bind(&[
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(exercise),
                JsValue::from_f64(reps),
                JsValue::from_str(&now_iso),
            ])?
            .run()
            .await?;

            let max_log_rows = db
                .prepare(
                    "INSERT INTO max_logs (athlete_id, exercise, max_reps, logged_at) \
                     VALUES (?1, ?2, ?3, ?4) RETURNING id",
                )
                .bind(&[
                    JsValue::from_f64(athlete_id as f64),
                    JsValue::from_str(exercise),
                    JsValue::from_f64(reps),
                    JsValue::from_str(&now_iso),
                ])?
                .all()
                .await?
                .results::<MaxLogIdRow>()?;

            revert_athlete_id = Some(athlete_id);
            revert_exercise = Some(exercise.to_string());
            revert_prev_max = Some(match prev_max {
                Some(pm) => pm.to_string(),
                None => String::new(),
            });
            revert_max_log_id = max_log_rows.first().map(|r| r.id);

            target_maxes = get_athlete_maxes(db, &athletes_rows, &scoring).await?;

            if let Some(pm) = prev_max {
                #[derive(Deserialize)]
                struct QuestIdNamePoints {
                    id: i64,
                    name: String,
                    points: i64,
                }
                #[derive(Deserialize)]
                struct CountRow {
                    cnt: i64,
                }
                let qrows = db
                    .prepare(
                        "SELECT id, name, points FROM quests WHERE is_active = 1 AND LOWER(name) LIKE '%beat%max%' LIMIT 1",
                    )
                    .all()
                    .await?
                    .results::<QuestIdNamePoints>()?;
                let mut beat_max_quest_id = None;
                let mut beat_max_quest_name = "Beat a Max".to_string();
                let mut beat_max_quest_points = 1000_i64;
                if let Some(q) = qrows.into_iter().next() {
                    beat_max_quest_name = q.name.clone();
                    beat_max_quest_points = q.points;
                    let claimed = db
                        .prepare(
                            "SELECT COUNT(*) AS cnt FROM activity_logs \
                             WHERE tournament_date = ?1 AND athlete_id = ?2 AND entry_type = 'quest' AND item_name = ?3 AND deleted_at IS NULL",
                        )
                        .bind(&[
                            JsValue::from_str(&today),
                            JsValue::from_f64(athlete_id as f64),
                            JsValue::from_str(&q.name),
                        ])?
                        .all()
                        .await?
                        .results::<CountRow>()?;
                    if claimed.first().map(|r| r.cnt).unwrap_or(0) == 0 {
                        beat_max_quest_id = Some(q.id);
                    }
                }

                let m_idx = (reps.round() as usize + athlete_id as usize) % PR_MOTIVATIONS.len();
                pr_banner = Some(PrBannerView {
                    athlete_id,
                    athlete_name: athlete_name.to_string(),
                    exercise: exercise.to_string(),
                    prev_max_fmt: fmt_rounded(pm),
                    new_max_fmt: fmt_rounded(reps),
                    delta_fmt: fmt_rounded(reps - pm),
                    motivation: PR_MOTIVATIONS[m_idx],
                    beat_max_quest_id,
                    beat_max_quest_name,
                    beat_max_quest_points,
                });
            } else {
                initial_max_note = Some(format!(
                    " · Initial {} max auto-set to {}",
                    exercise,
                    fmt_rounded(reps)
                ));
            }
        }
    }

    let (eff_reps_per_set, per_set_pts, total_pts, _) = compute_preview(
        athlete_id,
        exercise,
        reps,
        sets,
        &modifiers,
        added_load_pct,
        &target_maxes,
        &scoring,
    );

    let modifiers_str = modifiers.join(", ");

    let mut stmts: Vec<D1PreparedStatement> = Vec::with_capacity(sets as usize);
    for _ in 0..sets {
        stmts.push(
            db.prepare(
                "INSERT INTO activity_logs (logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub, is_retroactive) \
                 VALUES (?1, ?2, ?3, 'exercise', ?4, ?5, ?6, ?7, ?8, ?9, ?10) RETURNING id",
            )
            .bind(&[
                JsValue::from_str(&logged_at_iso),
                JsValue::from_str(&target_date),
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(exercise),
                JsValue::from_f64(reps),
                JsValue::from_str(&modifiers_str),
                JsValue::from_f64(added_load_pct),
                JsValue::from_f64(eff_reps_per_set),
                JsValue::from_str(&user.sub),
                JsValue::from_f64(is_retroactive as f64),
            ])?,
        );
    }
    let results = db.batch(stmts).await?;
    #[derive(Deserialize)]
    struct IdRow {
        id: i64,
    }
    let mut inserted_ids = Vec::new();
    for r in results {
        if let Ok(rows) = r.results::<IdRow>() {
            for row in rows {
                inserted_ids.push(row.id.to_string());
            }
        }
    }
    let undo = if inserted_ids.is_empty() {
        None
    } else {
        Some(UndoPayload {
            ids: inserted_ids.join(","),
            revert_athlete_id,
            revert_exercise,
            revert_prev_max,
            revert_max_log_id,
            tournament_date: is_past_date.then(|| target_date.clone()),
        })
    };

    let reconcile_note = if is_past_date {
        reconcile_settled_day_streaks(db, &[(athlete_id, target_date.clone())])
            .await?
            .format_note()
    } else {
        None
    };

    let pts_note = match (per_set_pts, total_pts) {
        (Some(_), Some(t)) => format!(" (+{} pts)", fmt_rounded(t)),
        _ => " (set your core max in Profiles for points)".to_string(),
    };
    let date_note = if is_past_date {
        format!(" on {target_date} (retroactive · no day win)")
    } else {
        String::new()
    };
    let rec_suffix = reconcile_note
        .map(|n| format!(" — {n}"))
        .unwrap_or_default();
    let flash = format!(
        "Logged {} × {} {} for {}{}{}{}{}",
        sets,
        fmt_rounded(reps),
        exercise,
        athlete_name,
        date_note,
        pts_note,
        initial_max_note.unwrap_or_default(),
        rec_suffix
    );

    let data = build_dashboard_data(
        db,
        &target_date,
        user.athlete.as_ref().map(|a| a.id),
        &scoring,
    )
    .await?;
    let post_logs = get_logs_for_date(db, &target_date).await?;
    let post_day_pts = compute_day_points_by_athlete(&post_logs, &target_maxes, &scoring);
    let new_target_pts = post_day_pts.get(&athlete_id).copied().unwrap_or(0.0);
    if !is_past_date {
        if let Err(err) = maybe_enqueue_overtake_pushes(
            env,
            db,
            &target_date,
            athlete_id,
            athlete_name,
            &pre_day_pts,
            &post_day_pts,
        )
        .await
        {
            worker::console_error!("Failed to enqueue overtake push after set log: {:?}", err);
        }
    }
    let daily_goal = scoring.settings.daily_goal_points;
    let daily_goal_fmt = fmt_rounded(daily_goal);
    let goal_celebration = if cur_target_pts < daily_goal && new_target_pts >= daily_goal {
        if is_past_date {
            Some(format!(
                "{} reached the {}-point daily goal on {} ({} pts).",
                athlete_name,
                daily_goal_fmt,
                target_date,
                fmt_rounded(new_target_pts)
            ))
        } else {
            Some(format!(
                "{} crushed the {}-point daily goal ({} pts today) — streak protected!",
                athlete_name,
                daily_goal_fmt,
                fmt_rounded(new_target_pts)
            ))
        }
    } else {
        None
    };

    let repeat = Some(RepeatPayload {
        athlete_id,
        exercise: exercise.to_string(),
        sets,
        reps: fmt_num(reps),
        added_load_pct: fmt_num(added_load_pct_val),
        modifiers: modifiers.join(","),
        tournament_date: is_past_date.then(|| target_date.clone()),
    });

    let my_nav_status = if is_past_date {
        load_nav_daily_status(db, user.athlete.as_ref(), Some(&scoring)).await?
    } else {
        user.athlete.as_ref().map(|me| {
            let my_pts = post_day_pts.get(&me.id).copied().unwrap_or(0.0);
            let cur_streak = data
                .active_athletes
                .iter()
                .find(|a| a.id == me.id)
                .map(|a| a.current_streak)
                .unwrap_or(me.current_streak);
            NavDailyStatus::from_values(my_pts, cur_streak, &scoring)
        })
    };

    let updated_preview = build_set_preview(
        db,
        athlete_id,
        exercise,
        sets,
        reps,
        added_load_pct_val,
        false,
        &modifiers,
        &target_maxes,
        &data.active_athletes,
        Some(&post_logs),
        &target_date,
        &today,
        &scoring,
    )
    .await?;

    let recent_sets = load_recent_logged_sets(db, athlete_id, 3).await?;
    let quick_chips = build_quick_chips(
        &recent_sets,
        athlete_id,
        exercise,
        &fmt_num(reps),
        sets,
        added_load_pct_val,
        &modifiers,
        &scoring,
    );

    let mut oob = render_daily_status_oob(my_nav_status)?;
    oob.push('\n');
    oob.push_str(&render_preview_oob_bundle(&updated_preview, true)?);
    oob.push('\n');
    oob.push_str(&render_quick_chips_oob(quick_chips)?);

    let tpl = DashboardBodyPartial {
        daily_goal_fmt,
        data,
        flash_msg: Some(flash),
        flash_kind: "ok".to_string(),
        pr_banner,
        goal_celebration,
        undo,
        repeat,
    };
    let is_today_own_set = !is_past_date && user.athlete.as_ref().map(|a| a.id) == Some(athlete_id);
    let trigger_json = build_set_logged_trigger_json(
        sets,
        total_pts,
        is_today_own_set.then_some(logged_at_iso.as_str()),
        is_today_own_set,
    );
    render_html_with_oob_and_trigger(&tpl, &oob, Some(&trigger_json), 200)
}

pub async fn post_undo_sets(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let ids: Vec<i64> = form
        .get("ids")
        .map(|s| {
            s.split(',')
                .filter_map(|p| p.trim().parse::<i64>().ok())
                .collect()
        })
        .unwrap_or_default();

    let today = today_berlin();
    let now_iso = now_utc_iso();
    let my_aid = user.athlete.as_ref().map(|a| a.id);

    let mut undone = 0usize;
    let mut affected_past: Vec<(i64, String)> = Vec::new();
    if !ids.is_empty() {
        #[derive(Deserialize)]
        struct UndoneMeta {
            athlete_id: i64,
            tournament_date: String,
        }
        let mut stmts = Vec::new();
        for id in ids {
            if user.is_organizer {
                stmts.push(
                    db.prepare("UPDATE activity_logs SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL RETURNING athlete_id, tournament_date")
                        .bind(&[JsValue::from_str(&now_iso), JsValue::from_f64(id as f64)])?,
                );
                undone += 1;
            } else if let Some(aid) = my_aid {
                stmts.push(
                    db.prepare(
                        "UPDATE activity_logs SET deleted_at = ?1 WHERE id = ?2 AND athlete_id = ?3 AND tournament_date = ?4 AND deleted_at IS NULL RETURNING athlete_id, tournament_date",
                    )
                    .bind(&[
                        JsValue::from_str(&now_iso),
                        JsValue::from_f64(id as f64),
                        JsValue::from_f64(aid as f64),
                        JsValue::from_str(&today),
                    ])?,
                );
                undone += 1;
            }
        }
        if !stmts.is_empty() {
            let batch_res = db.batch(stmts).await?;
            for res in batch_res {
                if let Ok(rows) = res.results::<UndoneMeta>() {
                    for row in rows {
                        if row.tournament_date < today {
                            affected_past.push((row.athlete_id, row.tournament_date));
                        }
                    }
                }
            }
        }
    }

    let reconcile_note = if !affected_past.is_empty() {
        reconcile_settled_day_streaks(db, &affected_past)
            .await?
            .format_note()
    } else {
        None
    };

    let scoring = load_scoring_config(db).await?;
    let mut max_reverted = false;
    let revert_athlete_id = form
        .get("revert_athlete_id")
        .and_then(|s| s.trim().parse::<i64>().ok());
    let revert_exercise = form
        .get("revert_exercise")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && scoring.is_core_exercise(s));
    if let (Some(aid), Some(ex)) = (revert_athlete_id, revert_exercise) {
        let authorized = user.is_organizer || my_aid == Some(aid);
        if authorized {
            let prev_max = form
                .get("revert_prev_max")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<f64>().ok());
            db.prepare(
                "UPDATE athlete_maxes SET max_reps = ?1, updated_at = ?2 WHERE athlete_id = ?3 AND exercise = ?4",
            )
            .bind(&[
                opt_f64_js(prev_max),
                JsValue::from_str(&now_iso),
                JsValue::from_f64(aid as f64),
                JsValue::from_str(ex),
            ])?
            .run()
            .await?;

            if let Some(ml_id) = form
                .get("revert_max_log_id")
                .and_then(|s| s.trim().parse::<i64>().ok())
            {
                db.prepare("DELETE FROM max_logs WHERE id = ?1 AND athlete_id = ?2")
                    .bind(&[
                        JsValue::from_f64(ml_id as f64),
                        JsValue::from_f64(aid as f64),
                    ])?
                    .run()
                    .await?;
            }
            max_reverted = true;
        }
    }

    let rec_suffix = reconcile_note
        .map(|n| format!(" — {n}"))
        .unwrap_or_default();
    let flash_msg = if max_reverted {
        format!("Undid {undone} logged set(s) and restored previous max.{rec_suffix}")
    } else {
        format!("Undid {undone} logged set(s).{rec_suffix}")
    };

    let view_date = resolve_target_date(
        user,
        form.get("tournament_date").map(String::as_str),
        &today,
    );
    let data = build_dashboard_data(db, &view_date, my_aid, &scoring).await?;
    let target_maxes = if view_date < today {
        load_maxes_for_date(db, &view_date, &today, &scoring).await?
    } else {
        get_athlete_maxes(db, &data.active_athletes, &scoring).await?
    };
    let post_logs = get_logs_for_date(db, &view_date).await?;
    let post_day_pts = compute_day_points_by_athlete(&post_logs, &target_maxes, &scoring);
    let my_nav_status = if view_date != today {
        load_nav_daily_status(db, user.athlete.as_ref(), Some(&scoring)).await?
    } else {
        user.athlete.as_ref().map(|me| {
            let my_pts = post_day_pts.get(&me.id).copied().unwrap_or(0.0);
            let cur_streak = data
                .active_athletes
                .iter()
                .find(|a| a.id == me.id)
                .map(|a| a.current_streak)
                .unwrap_or(me.current_streak);
            NavDailyStatus::from_values(my_pts, cur_streak, &scoring)
        })
    };

    let form_athlete_id = form
        .get("athlete_id")
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(|req_id| resolve_target_athlete(user, Some(req_id), &data.active_athletes))
        .or(my_aid)
        .or_else(|| data.active_athletes.first().map(|a| a.id))
        .unwrap_or(1);
    let form_ex = form
        .get("exercise")
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| scoring.default_exercise_name());
    let form_sets = form
        .get("sets")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1)
        .clamp(1, 20);
    let form_reps = form
        .get("reps")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(10.0)
        .max(0.0);
    let (form_load, form_missing_bw) = match resolve_load_from_form(&form) {
        ResolvedLoad::Pct(p) => (p, false),
        ResolvedLoad::MissingBodyweight => (0.0, true),
    };
    let (_, form_mods) = parse_form_pairs(&body);

    let updated_preview = build_set_preview(
        db,
        form_athlete_id,
        form_ex,
        form_sets,
        form_reps,
        form_load,
        form_missing_bw,
        &form_mods,
        &target_maxes,
        &data.active_athletes,
        Some(&post_logs),
        &view_date,
        &today,
        &scoring,
    )
    .await?;

    let recent_sets = load_recent_logged_sets(db, form_athlete_id, 3).await?;
    let quick_chips = build_quick_chips(
        &recent_sets,
        form_athlete_id,
        form_ex,
        &fmt_num(form_reps),
        form_sets,
        form_load,
        &form_mods,
        &scoring,
    );

    let mut oob = render_daily_status_oob(my_nav_status)?;
    oob.push('\n');
    oob.push_str(&render_preview_oob_bundle(&updated_preview, true)?);
    oob.push('\n');
    oob.push_str(&render_quick_chips_oob(quick_chips)?);

    let tpl = DashboardBodyPartial {
        daily_goal_fmt: fmt_rounded(scoring.settings.daily_goal_points),
        data,
        flash_msg: Some(flash_msg),
        flash_kind: "accent".to_string(),
        pr_banner: None,
        goal_celebration: None,
        undo: None,
        repeat: None,
    };
    render_html_with_oob_and_trigger(&tpl, &oob, Some("{\"ft:setUndone\":{}}"), 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn athlete(id: i64, name: &str) -> AthleteRow {
        AthleteRow {
            id,
            display_name: name.to_string(),
            kanidm_sub: None,
            kanidm_username: None,
            is_active: 1,
            wins: 0,
            daily_goals_met: 0,
            current_streak: 0,
            best_streak: 0,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    fn auth_user(is_organizer: bool, linked: Option<AthleteRow>) -> AuthUser {
        AuthUser {
            sub: "sub-1".to_string(),
            username: "tester".to_string(),
            display_name: "Tester".to_string(),
            groups: vec![],
            is_player: true,
            is_organizer,
            athlete: linked,
            is_dev_mode: false,
        }
    }

    #[test]
    fn test_parse_form_pairs_modifiers_and_dedup() {
        let (fields, mods) = parse_form_pairs(
            "exercise=Pull-ups&reps=12&modifiers=Standard&modifiers=Explosive,Rings&modifiers=Explosive",
        );
        assert_eq!(fields.get("exercise").map(String::as_str), Some("Pull-ups"));
        assert_eq!(fields.get("reps").map(String::as_str), Some("12"));
        assert_eq!(mods, vec!["Explosive", "Rings"]);

        let (_, default_mods) = parse_form_pairs("exercise=Squats&modifiers=Standard");
        assert_eq!(default_mods, vec!["Standard"]);
    }

    #[test]
    fn test_resolve_target_athlete_authorization() {
        let athletes = vec![athlete(1, "Seb"), athlete(2, "Oliver")];

        // Regular player always resolves to own athlete, ignoring requested_id
        let player = auth_user(false, Some(athletes[0].clone()));
        assert_eq!(resolve_target_athlete(&player, Some(2), &athletes), Some(1));

        // Unlinked regular player cannot log for anyone
        let unlinked_player = auth_user(false, None);
        assert_eq!(
            resolve_target_athlete(&unlinked_player, Some(1), &athletes),
            None
        );

        // Organizer can pick any valid athlete, or falls back to own / first athlete
        let org = auth_user(true, Some(athletes[0].clone()));
        assert_eq!(resolve_target_athlete(&org, Some(2), &athletes), Some(2));
        assert_eq!(resolve_target_athlete(&org, Some(999), &athletes), Some(1));

        let unlinked_org = auth_user(true, None);
        assert_eq!(
            resolve_target_athlete(&unlinked_org, None, &athletes),
            Some(1)
        );

        // Date resolution: regular players always locked to today; organizers can pick <= today
        assert_eq!(
            resolve_target_date(&player, Some("2026-12-15"), "2026-12-17"),
            "2026-12-17"
        );
        assert_eq!(
            resolve_target_date(&org, Some("2026-12-15"), "2026-12-17"),
            "2026-12-15"
        );
        // Future dates and invalid dates fall back to today even for organizers
        assert_eq!(
            resolve_target_date(&org, Some("2026-12-18"), "2026-12-17"),
            "2026-12-17"
        );
        assert_eq!(
            resolve_target_date(&org, Some("not-a-date"), "2026-12-17"),
            "2026-12-17"
        );
    }

    #[test]
    fn test_log_form_and_payload_json_helpers() {
        let scoring = ScoringConfig::default();
        let prefs = AthleteLoadPrefs {
            bodyweight_kg: Some(80.0),
            load_input_mode: "kg".to_string(),
        };
        let form = build_log_form_view(
            vec![],
            1,
            false,
            true,
            "Hang (sec)".to_string(),
            1,
            "60".to_string(),
            250.0,
            Some(&prefs),
            vec!["Rings".to_string()],
            vec![],
            "2026-12-17".to_string(),
            "2026-12-17".to_string(),
            &scoring,
        );
        assert!(form.is_hang);
        assert!(form.has_mod("rings"));
        assert!(!form.has_mod("Explosive"));
        assert!(form.is_kg_mode());
        assert_eq!(form.added_load_pct_fmt, "250");
        assert_eq!(form.added_load_kg_fmt, "200");
        assert_eq!(form.bodyweight_kg_fmt, "80");
        assert_eq!(form.load_badge_label, "Load: +200 kg (250%)");
        assert_eq!(form.load_computed_label, "= +250% BW");

        // Organizer logging for someone else never sees saved bodyweight
        let other_form = build_log_form_view(
            vec![],
            2,
            true,
            false,
            "Calf Raises".to_string(),
            1,
            "20".to_string(),
            250.0,
            Some(&prefs),
            vec!["Standard".to_string()],
            vec![],
            "2026-12-17".to_string(),
            "2026-12-15".to_string(),
            &scoring,
        );
        assert!(!other_form.is_kg_mode());
        assert_eq!(other_form.bodyweight_kg_fmt, "");
        assert_eq!(other_form.load_badge_label, "Load: +250%");

        // Machine mode forces load tray open, defaults to kg when bodyweight is known or load is 0,
        // and omits the '+' prefix in machine load readouts.
        let mach_form = build_log_form_view(
            vec![],
            1,
            false,
            true,
            "Machine Legs".to_string(),
            3,
            "10".to_string(),
            100.0,
            Some(&prefs),
            vec!["Standard".to_string()],
            vec![],
            "2026-12-17".to_string(),
            "2026-12-17".to_string(),
            &scoring,
        );
        assert!(mach_form.is_machine);
        assert!(mach_form.load_active);
        assert!(mach_form.is_kg_mode());
        assert_eq!(mach_form.load_computed_label, "= 100% BW");
        assert_eq!(mach_form.machine_exercises.len(), 4);

        let repeat = RepeatPayload {
            athlete_id: 1,
            exercise: "Dips".to_string(),
            sets: 3,
            reps: "15".to_string(),
            added_load_pct: "250".to_string(),
            modifiers: "Rings".to_string(),
            tournament_date: Some("2026-12-15".to_string()),
        };
        let repeat_json: serde_json::Value = serde_json::from_str(&repeat.hx_vals_json()).unwrap();
        assert_eq!(repeat_json["exercise"], "Dips");
        assert_eq!(repeat_json["sets"], 3);
        assert_eq!(repeat_json["added_load_pct"], "250");
        assert_eq!(repeat_json["tournament_date"], "2026-12-15");

        let undo = UndoPayload {
            ids: "10,11".to_string(),
            revert_athlete_id: Some(1),
            revert_exercise: Some("Dips".to_string()),
            revert_prev_max: Some("20".to_string()),
            revert_max_log_id: Some(5),
            tournament_date: Some("2026-12-15".to_string()),
        };
        let undo_json: serde_json::Value = serde_json::from_str(&undo.hx_vals_json()).unwrap();
        assert_eq!(undo_json["ids"], "10,11");
        assert_eq!(undo_json["revert_max_log_id"], 5);
    }

    #[test]
    fn test_resolve_load_from_form_pct_and_kg_without_200_cap() {
        // Percentage mode allows > 200% (e.g. heavy calf raises) and decimals
        let (f_pct, _) = parse_form_pairs("load_mode=pct&added_load_pct=275.5");
        assert_eq!(resolve_load_from_form(&f_pct), ResolvedLoad::Pct(275.5));

        // Legacy/RepeatPayload without load_mode defaults to pct
        let (f_repeat, _) = parse_form_pairs("added_load_pct=320");
        assert_eq!(resolve_load_from_form(&f_repeat), ResolvedLoad::Pct(320.0));

        // Weight + bodyweight mode calculates exact % BW with no upper cap
        let (f_kg, _) = parse_form_pairs("load_mode=kg&added_load_kg=200&bodyweight_kg=80");
        assert_eq!(resolve_load_from_form(&f_kg), ResolvedLoad::Pct(250.0));

        // Decimal added weight (0.5kg increments) and comma decimal support
        let (f_half, _) = parse_form_pairs("load_mode=kg&added_load_kg=10.5&bodyweight_kg=70");
        assert_eq!(resolve_load_from_form(&f_half), ResolvedLoad::Pct(15.0));

        let (f_comma, _) = parse_form_pairs("load_mode=kg&added_load_kg=10,5&bodyweight_kg=70");
        assert_eq!(resolve_load_from_form(&f_comma), ResolvedLoad::Pct(15.0));

        // Zero added weight in kg mode does not require bodyweight
        let (f_zero, _) = parse_form_pairs("load_mode=kg&added_load_kg=0&bodyweight_kg=");
        assert_eq!(resolve_load_from_form(&f_zero), ResolvedLoad::Pct(0.0));

        // Positive added weight without bodyweight flags MissingBodyweight
        let (f_missing_bw, _) = parse_form_pairs("load_mode=kg&added_load_kg=50&bodyweight_kg=");
        assert_eq!(
            resolve_load_from_form(&f_missing_bw),
            ResolvedLoad::MissingBodyweight
        );
    }

    #[test]
    fn test_resolve_log_form_defaults_prefills_last_set() {
        let scoring = ScoringConfig::default();

        // No history falls back to default exercise, 1 set, 10 reps, 0% load, Standard
        let (ex, sets, reps_str, reps_val, load_pct, mods) =
            resolve_log_form_defaults(None, &scoring);
        assert_eq!(ex, scoring.default_exercise_name());
        assert_eq!(sets, 1);
        assert_eq!(reps_str, "10");
        assert!((reps_val - 10.0).abs() < 1e-6);
        assert!((load_pct - 0.0).abs() < 1e-6);
        assert_eq!(mods, vec!["Standard".to_string()]);

        // Active last set prefills exercise, sets, reps, load, and active modifiers
        let last = LastSetPrefill {
            exercise: "Dips".to_string(),
            sets: 3,
            reps: 15.0,
            added_load_pct: 20.0,
            modifiers: vec!["Rings".to_string(), "RemovedMod".to_string()],
        };
        let (ex, sets, reps_str, reps_val, load_pct, mods) =
            resolve_log_form_defaults(Some(last), &scoring);
        assert_eq!(ex, "Dips");
        assert_eq!(sets, 3);
        assert_eq!(reps_str, "15");
        assert!((reps_val - 15.0).abs() < 1e-6);
        assert!((load_pct - 20.0).abs() < 1e-6);
        assert_eq!(mods, vec!["Rings".to_string()]);

        // Inactive or unknown exercise falls back safely to default
        let stale = LastSetPrefill {
            exercise: "Nonexistent Exercise".to_string(),
            sets: 4,
            reps: 25.0,
            added_load_pct: 10.0,
            modifiers: vec!["Explosive".to_string()],
        };
        let (ex, sets, reps_str, _, load_pct, mods) =
            resolve_log_form_defaults(Some(stale), &scoring);
        assert_eq!(ex, scoring.default_exercise_name());
        assert_eq!(sets, 1);
        assert_eq!(reps_str, "10");
        assert!((load_pct - 0.0).abs() < 1e-6);
        assert_eq!(mods, vec!["Standard".to_string()]);
    }

    #[test]
    fn test_format_logged_button_label_and_trigger() {
        assert_eq!(format_logged_button_label(1, Some(50.4)), "Logged! +50 pts");
        assert_eq!(
            format_logged_button_label(3, Some(150.0)),
            "Logged 3 sets! +150 pts"
        );
        assert_eq!(format_logged_button_label(1, None), "Logged!");
        assert_eq!(format_logged_button_label(2, None), "Logged 2 sets!");

        let trigger =
            build_set_logged_trigger_json(2, Some(120.0), Some("2026-12-21T16:00:00Z"), true);
        assert!(trigger.is_ascii());
        let parsed: serde_json::Value = serde_json::from_str(&trigger).unwrap();
        assert_eq!(parsed["ft:setLogged"]["label"], "Logged 2 sets! +120 pts");
        assert_eq!(parsed["ft:setLogged"]["loggedAt"], "2026-12-21T16:00:00Z");
        assert_eq!(parsed["ft:setLogged"]["isTodayOwnSet"], true);
    }

    #[test]
    fn test_find_next_athlete_to_pass() {
        let athletes = vec![
            athlete(1, "Seb"),
            athlete(2, "Oliver"),
            athlete(3, "Leon"),
            athlete(4, "Zero"),
        ];
        let mut pts = HashMap::new();
        pts.insert(1, 520.0);
        pts.insert(2, 610.5);
        pts.insert(3, 800.0);
        pts.insert(4, 0.0);

        // Athlete #3 trailing #2 by 90.5 -> need 91 pts to strictly pass
        let next = find_next_athlete_to_pass(1, &pts, &athletes).unwrap();
        assert_eq!(next.0, "Oliver");
        assert_eq!(next.1, 2);
        assert!((next.2 - 91.0).abs() < 1e-6);

        // Leader has nobody to pass
        assert_eq!(find_next_athlete_to_pass(3, &pts, &athletes), None);

        // Tied with leader -> nobody strictly ahead
        pts.insert(1, 800.0);
        assert_eq!(find_next_athlete_to_pass(1, &pts, &athletes), None);

        // Athlete below someone with a tie at next tier picks lowest id
        pts.insert(1, 500.0);
        pts.insert(2, 610.0);
        pts.insert(3, 610.0);
        let next_tie = find_next_athlete_to_pass(1, &pts, &athletes).unwrap();
        assert_eq!(next_tie.0, "Oliver");
        assert_eq!(next_tie.1, 1);
        assert!((next_tie.2 - 111.0).abs() < 1e-6);
    }

    #[test]
    fn test_build_quick_chips_labels_and_selection() {
        let scoring = ScoringConfig::default();
        let recent = vec![
            LastSetPrefill {
                exercise: "Push-ups".to_string(),
                sets: 1,
                reps: 20.0,
                added_load_pct: 0.0,
                modifiers: vec!["Standard".to_string()],
            },
            LastSetPrefill {
                exercise: "Pull-ups".to_string(),
                sets: 3,
                reps: 10.0,
                added_load_pct: 15.0,
                modifiers: vec!["Rings".to_string()],
            },
            LastSetPrefill {
                exercise: "Hang (sec)".to_string(),
                sets: 1,
                reps: 45.0,
                added_load_pct: 0.0,
                modifiers: vec!["Standard".to_string()],
            },
            LastSetPrefill {
                exercise: "Machine Push".to_string(),
                sets: 2,
                reps: 12.0,
                added_load_pct: 75.0,
                modifiers: vec!["Standard".to_string()],
            },
        ];

        let chips = build_quick_chips(
            &recent,
            7,
            "Pull-ups",
            "10",
            3,
            15.0,
            &["Rings".to_string()],
            &scoring,
        );
        assert_eq!(chips.len(), 3);
        assert_eq!(chips[0].label, "20 Push-ups");
        assert!(!chips[0].is_selected);
        assert_eq!(chips[1].label, "3×10 Pull-ups (+15%)");
        assert!(chips[1].is_selected);
        assert!(chips[1].query_string.contains("mode=calisthenics"));
        assert!(chips[1].query_string.contains("modifiers=Rings"));
        assert_eq!(chips[2].label, "45s Hang (sec)");

        let mach_chips = build_quick_chips(
            &recent[3..],
            7,
            "Machine Push",
            "12",
            2,
            75.0,
            &["Standard".to_string()],
            &scoring,
        );
        assert_eq!(mach_chips[0].label, "2×12 Machine Push @ 75%");
        assert!(mach_chips[0].is_selected);
        assert!(mach_chips[0].query_string.contains("mode=machine"));
    }
}

use crate::cron::{is_imported_watermark_json, SnapshotEntry};
use crate::db::{
    fmt_num, fmt_rounded, format_berlin_date, get_athlete_maxes, list_athletes,
    load_scoring_config, now_utc_iso, opt_str_js, today_berlin, ActivityLogRow, AthleteRow,
};
use crate::history::{
    compute_active_streak_adjusted_dates, compute_best_streak, load_all_max_logs,
    load_first_activity_dates, load_last_settled_date, merge_rollover_snapshots,
    score_logs_with_historical_maxes, CompactHistLog, HistoricalDaySummary, MaxLogEvent,
};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Timelike};
use chrono_tz::Europe::Berlin;
use fitness_scoring::{
    compute_effective_reps, compute_live_streak_with_repair, exercise_categories, parse_modifiers,
    AthleteMaxes, MovementCategory, ScoringConfig,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use wasm_bindgen::JsValue;
use worker::{D1Database, D1PreparedStatement, Result};

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct WrappedEditionRow {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub subtitle: String,
    pub period_start: String,
    pub period_end: String,
    pub status: String,
    pub group_payload_json: String,
    pub generated_at: String,
    pub published_at: Option<String>,
    pub created_by_sub: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct WrappedEditionSummary {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub subtitle: String,
    pub period_start: String,
    pub period_end: String,
    pub status: String,
    pub generated_at: String,
    pub published_at: Option<String>,
    #[serde(default)]
    pub athlete_count: i64,
}

#[derive(Debug, Clone)]
pub struct WrappedBannerView {
    pub edition_id: i64,
    pub slug: String,
    pub title: String,
    pub subtitle: String,
    pub period_label: String,
    pub is_test: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeriodBucketStat {
    pub label: String,
    pub points: f64,
    pub goal_days: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopExerciseStat {
    pub name: String,
    pub sets: usize,
    pub total_reps: f64,
    pub is_hang: bool,
    pub points: f64,
    pub pct_of_top: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryStat {
    pub name: String,
    pub key: String,
    pub points: f64,
    pub pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaxImprovementStat {
    pub exercise: String,
    pub start_max: f64,
    pub end_max: f64,
    pub delta: f64,
    pub pct_gain: f64,
    pub spark_points: Vec<(String, f64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeakDayItem {
    pub label: String,
    pub summary: String,
    pub points: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeakDayStat {
    pub date: String,
    pub points: f64,
    pub multiple_of_goal: f64,
    pub top_items: Vec<PeakDayItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchetypeInfo {
    pub title: String,
    pub badge: String,
    pub tagline: String,
    pub accent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HallOfFameHighlight {
    pub title: String,
    pub category: String,
    pub achieved_date: String,
    pub result_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PodiumEntry {
    pub rank: usize,
    pub athlete_id: i64,
    pub display_name: String,
    pub total_points: f64,
    pub wins: usize,
    pub goals_met: usize,
    pub best_streak: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuperlativeAward {
    pub title: String,
    pub icon: String,
    pub winner_names: String,
    pub metric_value: String,
    pub subtitle: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupWrappedPayload {
    pub period_start: String,
    pub period_end: String,
    pub period_days: usize,
    pub daily_goal: f64,
    pub total_points: f64,
    pub total_sets: usize,
    pub total_reps: f64,
    pub total_hang_secs: f64,
    pub total_goals_met: usize,
    pub total_quests_claimed: usize,
    pub active_athletes_count: usize,
    pub podium: Vec<PodiumEntry>,
    pub superlatives: Vec<SuperlativeAward>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AthleteWrappedPayload {
    pub athlete_id: i64,
    pub display_name: String,
    pub total_points: f64,
    pub group_points_share_pct: f64,
    pub rank_by_points: usize,
    pub total_sets: usize,
    pub total_reps: f64,
    pub total_hang_secs: f64,
    pub active_days: usize,
    pub goals_met: usize,
    pub goal_hit_rate_pct: f64,
    pub wins: usize,
    pub best_streak: i64,
    pub period_buckets: Vec<PeriodBucketStat>,
    pub top_exercises: Vec<TopExerciseStat>,
    pub categories: Vec<CategoryStat>,
    pub weighted_sets: usize,
    pub max_load_pct_bw: f64,
    pub favorite_modifier: Option<String>,
    pub favorite_modifier_sets: usize,
    pub high_rep_bonuses: usize,
    pub pr_count: usize,
    pub top_improvement: Option<MaxImprovementStat>,
    pub peak_day: Option<PeakDayStat>,
    pub hourly_counts: Vec<usize>,
    pub peak_hour: Option<u32>,
    pub peak_hour_label: String,
    pub favorite_weekday: Option<String>,
    pub quests_claimed: usize,
    pub quest_points: f64,
    pub favorite_quest: Option<String>,
    #[serde(default)]
    pub favorite_quest_count: usize,
    pub burpee_days: usize,
    pub burpee_points: f64,
    pub hof_highlights: Vec<HallOfFameHighlight>,
    pub archetype: ArchetypeInfo,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WrappedRolloverRow {
    pub tournament_date: String,
    pub winner_athlete_ids: String,
    pub winner_points: f64,
    pub scores_snapshot_json: String,
    #[serde(default)]
    pub streak_processed_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WrappedHallOfFameRow {
    pub athlete_id: i64,
    pub category: String,
    pub title: String,
    pub achieved_date: String,
    pub result_text: String,
}

pub fn slugify_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut prev_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "wrapped".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

pub fn format_period_label(start: &str, end: &str) -> String {
    match (
        NaiveDate::parse_from_str(start, "%Y-%m-%d"),
        NaiveDate::parse_from_str(end, "%Y-%m-%d"),
    ) {
        (Ok(s), Ok(e)) => {
            if s.year() == e.year() {
                format!("{} – {}", s.format("%b %-d"), e.format("%b %-d, %Y"))
            } else {
                format!("{} – {}", s.format("%b %-d, %Y"), e.format("%b %-d, %Y"))
            }
        }
        _ => format!("{start} – {end}"),
    }
}

pub fn format_duration_secs(secs: f64) -> String {
    let total = secs.round().max(0.0) as u64;
    if total < 60 {
        format!("{total}s")
    } else if total < 3600 {
        let m = total / 60;
        let s = total % 60;
        if s == 0 {
            format!("{m}m")
        } else {
            format!("{m}m {s}s")
        }
    } else {
        let h = total / 3600;
        let m = (total % 3600) / 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    }
}

fn berlin_hour(iso_utc: &str) -> Option<u32> {
    DateTime::parse_from_rfc3339(iso_utc)
        .ok()
        .map(|dt| dt.with_timezone(&Berlin).hour())
}

fn weekday_name(d: NaiveDate) -> &'static str {
    match d.weekday() {
        chrono::Weekday::Mon => "Monday",
        chrono::Weekday::Tue => "Tuesday",
        chrono::Weekday::Wed => "Wednesday",
        chrono::Weekday::Thu => "Thursday",
        chrono::Weekday::Fri => "Friday",
        chrono::Weekday::Sat => "Saturday",
        chrono::Weekday::Sun => "Sunday",
    }
}

fn is_timed_exercise(scoring: &ScoringConfig, name: &str) -> bool {
    scoring.is_isometric_exercise(name)
        || name.eq_ignore_ascii_case("Hang (sec)")
        || name.to_ascii_lowercase().ends_with("(sec)")
}

fn build_period_buckets(
    start_date: NaiveDate,
    end_date: NaiveDate,
    day_summaries: Option<&HashMap<String, HistoricalDaySummary>>,
    adjusted_dates: &HashSet<String>,
) -> Vec<PeriodBucketStat> {
    let total_days = ((end_date - start_date).num_days() + 1).max(1) as usize;
    let spans_multiple_years = start_date.year() != end_date.year();

    if total_days > 62 {
        // Monthly buckets from start month to end month
        let mut buckets: Vec<((i32, u32), PeriodBucketStat)> = Vec::new();
        let mut cur_y = start_date.year();
        let mut cur_m = start_date.month();
        while (cur_y, cur_m) <= (end_date.year(), end_date.month()) {
            let first = NaiveDate::from_ymd_opt(cur_y, cur_m, 1).unwrap_or(start_date);
            let label = if spans_multiple_years {
                first.format("%b '%y").to_string()
            } else {
                first.format("%b").to_string()
            };
            buckets.push((
                (cur_y, cur_m),
                PeriodBucketStat {
                    label,
                    points: 0.0,
                    goal_days: 0,
                },
            ));
            if cur_m == 12 {
                cur_y += 1;
                cur_m = 1;
            } else {
                cur_m += 1;
            }
        }
        let idx_by_ym: HashMap<(i32, u32), usize> = buckets
            .iter()
            .enumerate()
            .map(|(i, (ym, _))| (*ym, i))
            .collect();
        let mut counted_goals: HashSet<String> = HashSet::new();
        if let Some(map) = day_summaries {
            for (d_str, s) in map {
                if let Ok(nd) = NaiveDate::parse_from_str(d_str, "%Y-%m-%d") {
                    if nd >= start_date && nd <= end_date {
                        if let Some(&idx) = idx_by_ym.get(&(nd.year(), nd.month())) {
                            buckets[idx].1.points += s.points;
                            if s.goal_met {
                                buckets[idx].1.goal_days += 1;
                                counted_goals.insert(d_str.clone());
                            }
                        }
                    }
                }
            }
        }
        for d_str in adjusted_dates {
            if counted_goals.contains(d_str) {
                continue;
            }
            if let Ok(nd) = NaiveDate::parse_from_str(d_str, "%Y-%m-%d") {
                if nd >= start_date && nd <= end_date {
                    if let Some(&idx) = idx_by_ym.get(&(nd.year(), nd.month())) {
                        buckets[idx].1.goal_days += 1;
                    }
                }
            }
        }
        buckets.into_iter().map(|(_, b)| b).collect()
    } else {
        // Weekly buckets (7-day chunks starting at start_date)
        let num_weeks = total_days.div_ceil(7).max(1);
        let mut buckets: Vec<PeriodBucketStat> = (0..num_weeks)
            .map(|w| {
                let w_start = start_date + Duration::days((w * 7) as i64);
                PeriodBucketStat {
                    label: w_start.format("%-d %b").to_string(),
                    points: 0.0,
                    goal_days: 0,
                }
            })
            .collect();
        let mut counted_goals: HashSet<String> = HashSet::new();
        if let Some(map) = day_summaries {
            for (d_str, s) in map {
                if let Ok(nd) = NaiveDate::parse_from_str(d_str, "%Y-%m-%d") {
                    if nd >= start_date && nd <= end_date {
                        let offset = (nd - start_date).num_days().max(0) as usize;
                        let idx = (offset / 7).min(buckets.len() - 1);
                        buckets[idx].points += s.points;
                        if s.goal_met {
                            buckets[idx].goal_days += 1;
                            counted_goals.insert(d_str.clone());
                        }
                    }
                }
            }
        }
        for d_str in adjusted_dates {
            if counted_goals.contains(d_str) {
                continue;
            }
            if let Ok(nd) = NaiveDate::parse_from_str(d_str, "%Y-%m-%d") {
                if nd >= start_date && nd <= end_date {
                    let offset = (nd - start_date).num_days().max(0) as usize;
                    let idx = (offset / 7).min(buckets.len() - 1);
                    buckets[idx].goal_days += 1;
                }
            }
        }
        buckets
    }
}

fn compute_athlete_max_progress(
    athlete_id: i64,
    core_names: &[String],
    all_max_logs: &[MaxLogEvent],
    current_maxes: &[AthleteMaxes],
    period_start: &str,
    period_end: &str,
    today_str: &str,
) -> (usize, Option<MaxImprovementStat>) {
    let cur_map = current_maxes
        .iter()
        .find(|m| m.athlete_id == athlete_id)
        .map(|m| &m.maxes);

    let mut events_by_ex: HashMap<&str, Vec<(String, f64)>> = HashMap::new();
    for ev in all_max_logs {
        if ev.athlete_id == athlete_id && ev.max_reps > 0.0 && ev.max_reps.is_finite() {
            let d = format_berlin_date(&ev.logged_at);
            events_by_ex
                .entry(ev.exercise.as_str())
                .or_default()
                .push((d, ev.max_reps));
        }
    }

    let mut pr_count = 0usize;
    let mut best_imp: Option<MaxImprovementStat> = None;

    for ex in core_names {
        let evs = events_by_ex.get(ex.as_str()).cloned().unwrap_or_default();

        // Count PRs beaten during [period_start, period_end]
        let mut running_best = 0.0_f64;
        let mut baseline: Option<f64> = None;
        let mut end_val: Option<f64> = None;
        let mut spark_points: Vec<(String, f64)> = Vec::new();

        for (d, val) in &evs {
            if d.as_str() < period_start {
                if *val > running_best {
                    running_best = *val;
                }
                baseline = Some(*val);
            } else if d.as_str() <= period_end {
                if running_best > 0.0 && *val > running_best + 1e-6 {
                    pr_count += 1;
                }
                if *val > running_best {
                    running_best = *val;
                }
                if baseline.is_none() {
                    baseline = Some(*val);
                }
                end_val = Some(*val);
                spark_points.push((d.clone(), *val));
            }
        }

        // If period extends to today or beyond and athlete_maxes has a current max, reflect it
        if period_end >= today_str {
            if let Some(cur) = cur_map.and_then(|m| m.get(ex)).copied().flatten() {
                if cur > 0.0 {
                    if end_val.is_none() {
                        end_val = Some(cur);
                    }
                    if baseline.is_none() {
                        baseline = Some(cur);
                    }
                }
            }
        }

        if let (Some(start_m), Some(end_m)) = (baseline, end_val) {
            let delta = end_m - start_m;
            if start_m > 0.0 && delta > 1e-6 {
                let pct_gain = (delta / start_m) * 100.0;
                // Ensure sparkline starts at baseline if baseline came before period_start
                let mut pts = Vec::new();
                if spark_points
                    .first()
                    .map(|(_, v)| (*v - start_m).abs() > 1e-6)
                    .unwrap_or(true)
                {
                    pts.push((period_start.to_string(), start_m));
                }
                pts.extend(spark_points);
                if pts.len() < 2 {
                    pts.push((period_end.to_string(), end_m));
                }
                let candidate = MaxImprovementStat {
                    exercise: ex.clone(),
                    start_max: start_m,
                    end_max: end_m,
                    delta,
                    pct_gain,
                    spark_points: pts,
                };
                let replace = match &best_imp {
                    None => true,
                    Some(prev) => {
                        candidate.pct_gain > prev.pct_gain + 1e-6
                            || ((candidate.pct_gain - prev.pct_gain).abs() <= 1e-6
                                && candidate.delta > prev.delta)
                    }
                };
                if replace {
                    best_imp = Some(candidate);
                }
            }
        }
    }

    (pr_count, best_imp)
}

fn fresh_challenger_archetype() -> ArchetypeInfo {
    ArchetypeInfo {
        title: "The Fresh Challenger".to_string(),
        badge: "READY TO LAUNCH".to_string(),
        tagline: "Every legendary streak starts with set number one. Your chapter is up next."
            .to_string(),
        accent: "violet".to_string(),
    }
}

struct ModTrait {
    key: &'static str,
    word: &'static str,
    badge: &'static str,
    accent: &'static str,
    score: f64,
    clause: String,
}

struct RoleTrait {
    key: &'static str,
    word: &'static str,
    badge: &'static str,
    score: f64,
    clause: String,
}

struct SquadBenchmarks {
    max_points: f64,
    max_wins: f64,
    max_streak: f64,
    max_weighted: f64,
    max_peak_mult: f64,
    max_quests: f64,
    max_prs: f64,
    max_high_rep: f64,
    max_sets_per_day: f64,
}

fn score_athlete_modifiers(
    p: &AthleteWrappedPayload,
    effective_period_days: usize,
    bench: &SquadBenchmarks,
) -> Vec<ModTrait> {
    let total_timed: usize = p.hourly_counts.iter().sum();
    let late_count: usize = if p.hourly_counts.len() == 24 {
        p.hourly_counts[20..24].iter().sum::<usize>() + p.hourly_counts[0..2].iter().sum::<usize>()
    } else {
        0
    };
    let dawn_count: usize = if p.hourly_counts.len() == 24 {
        p.hourly_counts[5..10].iter().sum()
    } else {
        0
    };
    let late_ratio = if total_timed > 0 {
        late_count as f64 / total_timed as f64
    } else {
        0.0
    };
    let dawn_ratio = if total_timed > 0 {
        dawn_count as f64 / total_timed as f64
    } else {
        0.0
    };

    let min_iron_streak: i64 = if effective_period_days > 35 {
        30
    } else {
        14.min(effective_period_days as i64)
    };
    let min_iron_goals: usize = 14.min(effective_period_days);
    let iron_eligible = p.goal_hit_rate_pct >= 80.0
        && p.best_streak >= min_iron_streak
        && p.goals_met >= min_iron_goals;

    let mut mods = Vec::with_capacity(12);

    if iron_eligible {
        let streak_rel = (p.best_streak as f64 / bench.max_streak.max(1.0)).min(1.0);
        let score = 0.85 + (p.goal_hit_rate_pct / 100.0) * 0.45 + streak_rel * 0.45;
        mods.push(ModTrait {
            key: "iron",
            word: "Iron",
            badge: "UNBREAKABLE",
            accent: "green",
            score,
            clause: format!(
                "{}% consistency and a {}-day best streak",
                fmt_rounded(p.goal_hit_rate_pct),
                p.best_streak
            ),
        });
    }

    if p.wins >= 2 {
        let win_rel = (p.wins as f64 / bench.max_wins.max(1.0)).min(1.0);
        let win_rate = p.wins as f64 / (p.active_days.max(1) as f64);
        let score = 0.65 + win_rel * 0.85 + (win_rate * 0.8).min(0.4);
        mods.push(ModTrait {
            key: "crowned",
            word: "Crowned",
            badge: "21:30 VICTOR",
            accent: "gold",
            score,
            clause: format!("{} official 21:30 daily victories", p.wins),
        });
    }

    if p.weighted_sets >= 5 || p.max_load_pct_bw >= 10.0 {
        let w_rel = (p.weighted_sets as f64 / bench.max_weighted.max(1.0)).min(1.0);
        let load_bonus = (p.max_load_pct_bw / 40.0).min(0.6);
        let score = 0.60 + w_rel * 0.80 + load_bonus;
        mods.push(ModTrait {
            key: "weighted",
            word: "Weighted",
            badge: "EXTRA GRAVITY",
            accent: "red",
            score,
            clause: format!(
                "{} weighted sets up to +{}% BW",
                p.weighted_sets,
                fmt_num(p.max_load_pct_bw)
            ),
        });
    }

    if let Some(pd) = &p.peak_day {
        if pd.multiple_of_goal >= 5.0 {
            let peak_rel = (pd.multiple_of_goal / bench.max_peak_mult.max(1.0)).min(1.0);
            let score = 0.58 + peak_rel * 0.85 + (pd.multiple_of_goal / 35.0).min(0.45);
            mods.push(ModTrait {
                key: "volcanic",
                word: "Volcanic",
                badge: "PEAK SURGE",
                accent: "red",
                score,
                clause: format!(
                    "an explosive {}-pt peak day ({:.1}× daily goal)",
                    fmt_rounded(pd.points),
                    pd.multiple_of_goal
                ),
            });
        }
    }

    if total_timed >= 4 && late_ratio >= 0.30 {
        let score = 0.55 + late_ratio * 1.15;
        mods.push(ModTrait {
            key: "midnight",
            word: "Midnight",
            badge: "LATE CLOSER",
            accent: "violet",
            score,
            clause: format!(
                "{}% of logged sessions hitting after 20:00 Berlin",
                fmt_rounded(late_ratio * 100.0)
            ),
        });
    }

    if total_timed >= 4 && dawn_ratio >= 0.25 {
        let score = 0.55 + dawn_ratio * 1.25;
        mods.push(ModTrait {
            key: "dawn",
            word: "Dawn",
            badge: "EARLY BIRD",
            accent: "gold",
            score,
            clause: format!(
                "{}% of sessions banked before 10:00 morning",
                fmt_rounded(dawn_ratio * 100.0)
            ),
        });
    }

    if p.total_sets >= 8 && p.high_rep_bonuses >= 3 {
        let hr_ratio = p.high_rep_bonuses as f64 / (p.total_sets.max(1) as f64);
        let hr_rel = (p.high_rep_bonuses as f64 / bench.max_high_rep.max(1.0)).min(1.0);
        if hr_ratio >= 0.14 || hr_rel >= 0.7 {
            let score = 0.55 + hr_ratio * 1.1 + hr_rel * 0.55;
            mods.push(ModTrait {
                key: "relentless",
                word: "Relentless",
                badge: "FATIGUE BURNER",
                accent: "gold",
                score,
                clause: format!("{} high-rep fatigue bonuses triggered", p.high_rep_bonuses),
            });
        }
    }

    if p.total_sets >= 8 && p.favorite_modifier.is_some() && p.favorite_modifier_sets >= 3 {
        let mod_ratio = p.favorite_modifier_sets as f64 / (p.total_sets.max(1) as f64);
        if mod_ratio >= 0.10 {
            let mod_name = p.favorite_modifier.as_deref().unwrap_or("Advanced");
            let score = 0.55 + mod_ratio * 1.3;
            mods.push(ModTrait {
                key: "aerial",
                word: "Gravity-Defying",
                badge: "MODIFIER PRO",
                accent: "blue",
                score,
                clause: format!(
                    "{} {} sets earning multipliers the hard way",
                    p.favorite_modifier_sets, mod_name
                ),
            });
        }
    }

    if let Some(imp) = &p.top_improvement {
        if imp.pct_gain >= 15.0 || p.pr_count >= 3 {
            let pr_rel = (p.pr_count as f64 / bench.max_prs.max(1.0)).min(1.0);
            let score = 0.58 + (imp.pct_gain / 80.0).min(0.65) + pr_rel * 0.55;
            mods.push(ModTrait {
                key: "rising",
                word: "Rising",
                badge: "PR BREAKER",
                accent: "green",
                score,
                clause: format!(
                    "+{}% {} max glow-up ({} PRs beaten)",
                    fmt_rounded(imp.pct_gain),
                    imp.exercise,
                    p.pr_count
                ),
            });
        }
    }

    let quest_share = if p.total_points > 0.0 {
        (p.quest_points + p.burpee_points) / p.total_points
    } else {
        0.0
    };
    if p.quests_claimed >= 2 && (quest_share >= 0.15 || p.quests_claimed >= 10) {
        let q_rel = (p.quests_claimed as f64 / bench.max_quests.max(1.0)).min(1.0);
        let score = 0.55 + quest_share * 1.15 + q_rel * 0.55;
        mods.push(ModTrait {
            key: "tactical",
            word: "Tactical",
            badge: "QUEST MASTER",
            accent: "gold",
            score,
            clause: format!(
                "{} quests claimed ({}% of your points)",
                p.quests_claimed,
                fmt_rounded(quest_share * 100.0)
            ),
        });
    }

    // Universal active-athlete modifiers so every roster size has clean, truthful traits
    let pts_per_day = p.total_points / (p.active_days.max(1) as f64);
    mods.push(ModTrait {
        key: "steady",
        word: "Steady",
        badge: "STEADY PACE",
        accent: "blue",
        score: 0.36 + (p.goal_hit_rate_pct / 100.0) * 0.30,
        clause: format!(
            "{} active day{} and {} goals cleared",
            p.active_days,
            if p.active_days == 1 { "" } else { "s" },
            p.goals_met
        ),
    });
    mods.push(ModTrait {
        key: "surging",
        word: "Surging",
        badge: "HIGH TEMPO",
        accent: "gold",
        score: 0.32 + (pts_per_day / 2500.0).min(0.45),
        clause: format!("{} pts per active day on average", fmt_rounded(pts_per_day)),
    });
    mods.push(ModTrait {
        key: "unfettered",
        word: "Unfettered",
        badge: "FREEFORM",
        accent: "violet",
        score: 0.24,
        clause: format!(
            "{} total points logged on your own terms",
            fmt_rounded(p.total_points)
        ),
    });

    mods
}

fn score_athlete_roles(
    p: &AthleteWrappedPayload,
    effective_period_days: usize,
    bench: &SquadBenchmarks,
) -> Vec<RoleTrait> {
    let min_iron_streak: i64 = if effective_period_days > 35 {
        30
    } else {
        14.min(effective_period_days as i64)
    };
    let min_iron_goals: usize = 14.min(effective_period_days);
    let iron_eligible = p.goal_hit_rate_pct >= 80.0
        && p.best_streak >= min_iron_streak
        && p.goals_met >= min_iron_goals;

    let cat_pct = |k: &str| -> f64 {
        p.categories
            .iter()
            .find(|c| c.key == k)
            .map(|c| c.pct)
            .unwrap_or(0.0)
    };
    let push_pct = cat_pct("push");
    let pull_pct = cat_pct("pull");
    let legs_pct = cat_pct("legs");
    let core_pct = cat_pct("core");

    let mut roles = Vec::with_capacity(12);

    if iron_eligible {
        let streak_rel = (p.best_streak as f64 / bench.max_streak.max(1.0)).min(1.0);
        roles.push(RoleTrait {
            key: "metronome",
            word: "Metronome",
            badge: "STREAK ENGINE",
            score: 0.78 + streak_rel * 0.65 + (p.goal_hit_rate_pct / 100.0) * 0.25,
            clause: "you showed up like clockwork from start to finish".to_string(),
        });
    }

    let pts_rel = (p.total_points / bench.max_points.max(1.0)).min(1.0);
    if pts_rel >= 0.35 || p.rank_by_points <= 3 {
        roles.push(RoleTrait {
            key: "juggernaut",
            word: "Juggernaut",
            badge: "VOLUME LEADER",
            score: 0.60 + pts_rel * 0.85,
            clause: format!(
                "you powered through {} total points (#{} in the squad)",
                fmt_rounded(p.total_points),
                p.rank_by_points
            ),
        });
    }

    if push_pct >= 20.0 {
        roles.push(RoleTrait {
            key: "powerhouse",
            word: "Powerhouse",
            badge: "PUSH ENGINE",
            score: 0.48 + (push_pct / 60.0).min(0.95),
            clause: format!(
                "pushing movements carried {}% of your exercise score",
                fmt_rounded(push_pct)
            ),
        });
    }

    if pull_pct >= 20.0 {
        roles.push(RoleTrait {
            key: "sentinel",
            word: "Sentinel",
            badge: "PULL SPECIALIST",
            score: 0.48 + (pull_pct / 60.0).min(0.95),
            clause: format!(
                "pull-ups, chin-ups & hangs drove {}% of your exercise score",
                fmt_rounded(pull_pct)
            ),
        });
    }

    if legs_pct >= 18.0 {
        roles.push(RoleTrait {
            key: "strider",
            word: "Strider",
            badge: "LEG ENGINE",
            score: 0.48 + (legs_pct / 55.0).min(0.95),
            clause: format!(
                "lower-body work powered {}% of your exercise score",
                fmt_rounded(legs_pct)
            ),
        });
    }

    if core_pct >= 15.0 {
        roles.push(RoleTrait {
            key: "architect",
            word: "Architect",
            badge: "CORE STEEL",
            score: 0.48 + (core_pct / 45.0).min(0.95),
            clause: format!(
                "core control delivered {}% of your exercise score",
                fmt_rounded(core_pct)
            ),
        });
    }

    if p.categories.len() == 4 && p.categories.iter().all(|c| c.pct >= 10.0) {
        let min_cat = p
            .categories
            .iter()
            .map(|c| c.pct)
            .fold(f64::INFINITY, f64::min);
        roles.push(RoleTrait {
            key: "allrounder",
            word: "All-Rounder",
            badge: "FULL-BODY",
            score: 0.62 + (min_cat / 25.0).min(0.75),
            clause: "push, pull, legs, and core stayed balanced with zero weak links".to_string(),
        });
    }

    let sets_per_day = p.total_sets as f64 / (p.active_days.max(1) as f64);
    if p.total_sets >= 10 {
        let spd_rel = (sets_per_day / bench.max_sets_per_day.max(1.0)).min(1.0);
        roles.push(RoleTrait {
            key: "machine",
            word: "Machine",
            badge: "REP ENGINE",
            score: 0.46 + spd_rel * 0.80,
            clause: format!(
                "you averaged {:.1} sets per active day across {} total sets",
                sets_per_day, p.total_sets
            ),
        });
    }

    let quest_share = if p.total_points > 0.0 {
        (p.quest_points + p.burpee_points) / p.total_points
    } else {
        0.0
    };
    if p.quests_claimed >= 2 || p.burpee_days >= 2 {
        let q_rel = (p.quests_claimed as f64 / bench.max_quests.max(1.0)).min(1.0);
        roles.push(RoleTrait {
            key: "hunter",
            word: "Hunter",
            badge: "BONUS SEEKER",
            score: 0.48 + quest_share * 0.95 + q_rel * 0.45,
            clause: format!(
                "you hunted down {} daily quests across the board",
                p.quests_claimed
            ),
        });
    }

    let total_timed: usize = p.hourly_counts.iter().sum();
    let late_count: usize = if p.hourly_counts.len() == 24 {
        p.hourly_counts[20..24].iter().sum::<usize>() + p.hourly_counts[0..2].iter().sum::<usize>()
    } else {
        0
    };
    let late_ratio = if total_timed > 0 {
        late_count as f64 / total_timed as f64
    } else {
        0.0
    };
    if (total_timed >= 4 && late_ratio >= 0.25) || p.wins >= 2 {
        roles.push(RoleTrait {
            key: "closer",
            word: "Closer",
            badge: "CLUTCH FINISHER",
            score: 0.45 + late_ratio * 0.85 + (p.wins as f64 / bench.max_wins.max(1.0)) * 0.35,
            clause: "you came alive when the scoreboard mattered most".to_string(),
        });
    }

    if p.pr_count >= 2
        || p.top_improvement
            .as_ref()
            .map(|i| i.pct_gain >= 20.0)
            .unwrap_or(false)
    {
        let pr_rel = (p.pr_count as f64 / bench.max_prs.max(1.0)).min(1.0);
        roles.push(RoleTrait {
            key: "prodigy",
            word: "Prodigy",
            badge: "FAST CLIMBER",
            score: 0.50 + pr_rel * 0.80,
            clause: format!(
                "you kept raising your ceiling with {} core max upgrades",
                p.pr_count
            ),
        });
    }

    roles.push(RoleTrait {
        key: "grinder",
        word: "Grinder",
        badge: "CONTENDER",
        score: 0.28,
        clause: "set after set, you kept the tournament scoreboard moving".to_string(),
    });

    roles
}

/// Assigns a unique two-element `"The <Modifier> <Role>"` archetype to every active athlete
/// in the squad based on their strongest personal & relative traits.
fn assign_unique_archetypes(payloads: &mut [AthleteWrappedPayload], effective_period_days: usize) {
    let bench = SquadBenchmarks {
        max_points: payloads
            .iter()
            .map(|p| p.total_points)
            .fold(0.0_f64, f64::max)
            .max(1.0),
        max_wins: payloads
            .iter()
            .map(|p| p.wins as f64)
            .fold(0.0_f64, f64::max)
            .max(1.0),
        max_streak: payloads
            .iter()
            .map(|p| p.best_streak as f64)
            .fold(0.0_f64, f64::max)
            .max(1.0),
        max_weighted: payloads
            .iter()
            .map(|p| p.weighted_sets as f64)
            .fold(0.0_f64, f64::max)
            .max(1.0),
        max_peak_mult: payloads
            .iter()
            .filter_map(|p| p.peak_day.as_ref().map(|d| d.multiple_of_goal))
            .fold(0.0_f64, f64::max)
            .max(1.0),
        max_quests: payloads
            .iter()
            .map(|p| p.quests_claimed as f64)
            .fold(0.0_f64, f64::max)
            .max(1.0),
        max_prs: payloads
            .iter()
            .map(|p| p.pr_count as f64)
            .fold(0.0_f64, f64::max)
            .max(1.0),
        max_high_rep: payloads
            .iter()
            .map(|p| p.high_rep_bonuses as f64)
            .fold(0.0_f64, f64::max)
            .max(1.0),
        max_sets_per_day: payloads
            .iter()
            .filter(|p| p.active_days > 0)
            .map(|p| p.total_sets as f64 / p.active_days as f64)
            .fold(0.0_f64, f64::max)
            .max(1.0),
    };

    // Process active athletes in deterministic leaderboard order (highest total points first)
    let mut active_indices: Vec<usize> = payloads
        .iter()
        .enumerate()
        .filter(|(_, p)| p.active_days > 0 && p.total_points > 0.0)
        .map(|(i, _)| i)
        .collect();
    active_indices.sort_by(|&i, &j| {
        payloads[j]
            .total_points
            .total_cmp(&payloads[i].total_points)
            .then_with(|| payloads[i].athlete_id.cmp(&payloads[j].athlete_id))
    });

    for p in payloads.iter_mut() {
        if p.active_days == 0 || p.total_points <= 0.0 {
            p.archetype = fresh_challenger_archetype();
        }
    }

    let mut used_titles: HashSet<String> = HashSet::new();
    let mut used_mods: HashSet<&'static str> = HashSet::new();
    let mut used_roles: HashSet<&'static str> = HashSet::new();

    for idx in active_indices {
        let mods = score_athlete_modifiers(&payloads[idx], effective_period_days, &bench);
        let roles = score_athlete_roles(&payloads[idx], effective_period_days, &bench);

        let mut best_choice: Option<(f64, &ModTrait, &RoleTrait, String)> = None;
        for m in &mods {
            for r in &roles {
                let title = format!("The {} {}", m.word, r.word);
                if used_titles.contains(&title) {
                    continue;
                }
                let mut adj_score = m.score + r.score;
                // Encourage distinct modifiers and roles across the squad so everyone feels unique
                if used_mods.contains(m.key) {
                    adj_score -= 0.55;
                }
                if used_roles.contains(r.key) {
                    adj_score -= 0.45;
                }
                let replace = match &best_choice {
                    None => true,
                    Some((prev_s, _, _, prev_t)) => {
                        adj_score > *prev_s + 1e-9
                            || ((adj_score - *prev_s).abs() <= 1e-9 && title < *prev_t)
                    }
                };
                if replace {
                    best_choice = Some((adj_score, m, r, title));
                }
            }
        }

        if let Some((_, m, r, title)) = best_choice {
            used_titles.insert(title.clone());
            used_mods.insert(m.key);
            used_roles.insert(r.key);
            let badge = if m.badge == r.badge {
                m.badge.to_string()
            } else {
                format!("{} · {}", m.badge, r.badge)
            };
            let tagline = format!("With {}, {}.", m.clause, r.clause);
            payloads[idx].archetype = ArchetypeInfo {
                title,
                badge,
                tagline,
                accent: m.accent.to_string(),
            };
        } else {
            payloads[idx].archetype = fresh_challenger_archetype();
        }
    }
}

/// Pure, deterministic Wrapped aggregation engine.
/// Reuses `history::score_logs_with_historical_maxes`, `merge_rollover_snapshots`,
/// `compute_best_streak`, and `fitness_scoring` without duplicating any scoring math.
#[allow(clippy::too_many_arguments)]
pub fn compute_wrapped_data(
    athletes: &[AthleteRow],
    logs: &[ActivityLogRow],
    active_current_maxes: &[AthleteMaxes],
    all_current_maxes: &[AthleteMaxes],
    all_max_logs: &[MaxLogEvent],
    first_activity_by_aid: &HashMap<i64, String>,
    rollovers: &[WrappedRolloverRow],
    hof_entries: &[WrappedHallOfFameRow],
    scoring: &ScoringConfig,
    period_start: &str,
    period_end: &str,
    today_str: &str,
    last_settled_date: NaiveDate,
    is_full_history: bool,
) -> (GroupWrappedPayload, Vec<AthleteWrappedPayload>) {
    let start_date = NaiveDate::parse_from_str(period_start, "%Y-%m-%d")
        .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
    let end_date = NaiveDate::parse_from_str(period_end, "%Y-%m-%d").unwrap_or(start_date);
    let today_date = NaiveDate::parse_from_str(today_str, "%Y-%m-%d").unwrap_or(end_date);
    let period_days = ((end_date - start_date).num_days() + 1).max(1) as usize;
    let daily_goal = scoring.settings.daily_goal_points;

    // Filter logs strictly to [period_start, period_end]
    let period_logs: Vec<&ActivityLogRow> = logs
        .iter()
        .filter(|l| {
            l.tournament_date.as_str() >= period_start && l.tournament_date.as_str() <= period_end
        })
        .collect();

    // Effective active tournament span inside [period_start, period_end] so pre-tournament
    // calendar months (e.g. Jan–Jun before a July launch) don't artificially deflate hit rate.
    let earliest_period_log_date = period_logs
        .iter()
        .filter_map(|l| NaiveDate::parse_from_str(&l.tournament_date, "%Y-%m-%d").ok())
        .min();
    let effective_start = earliest_period_log_date
        .map(|d| d.max(start_date))
        .unwrap_or(start_date);
    let effective_period_days = ((end_date - effective_start).num_days() + 1).max(1) as usize;

    let compact_logs: Vec<CompactHistLog> = period_logs
        .iter()
        .map(|l| CompactHistLog {
            tournament_date: l.tournament_date.clone(),
            athlete_id: l.athlete_id,
            entry_type: l.entry_type.clone(),
            item_name: l.item_name.clone(),
            reps: l.reps,
            effective_reps: l.effective_reps,
            is_retroactive: l.is_retroactive,
        })
        .collect();

    let hist_bundle = score_logs_with_historical_maxes(
        &compact_logs,
        active_current_maxes,
        all_current_maxes,
        all_max_logs,
        first_activity_by_aid,
        scoring,
        today_str,
    );

    // Authoritative rollover snapshots within [period_start, period_end]
    let period_rollovers: Vec<&WrappedRolloverRow> = rollovers
        .iter()
        .filter(|r| {
            r.tournament_date.as_str() >= period_start && r.tournament_date.as_str() <= period_end
        })
        .collect();

    let snapshot_pairs: Vec<(String, String)> = period_rollovers
        .iter()
        .filter(|r| r.streak_processed_at.is_some())
        .map(|r| (r.tournament_date.clone(), r.scores_snapshot_json.clone()))
        .collect();

    let summaries_by_aid = merge_rollover_snapshots(
        &hist_bundle.points_by_athlete_date,
        &snapshot_pairs,
        daily_goal,
    );

    // Collect historical streak-adjusted dates recorded via `streak_after` in settled rollovers
    // inside `[period_start, period_end]` so even previously broken streaks stay bridged accurately.
    let mut rollover_adjusted_by_aid: HashMap<i64, HashSet<String>> = HashMap::new();
    for r in period_rollovers
        .iter()
        .filter(|r| r.streak_processed_at.is_some())
    {
        if is_imported_watermark_json(&r.scores_snapshot_json) {
            continue;
        }
        let Ok(r_date) = NaiveDate::parse_from_str(&r.tournament_date, "%Y-%m-%d") else {
            continue;
        };
        let Ok(entries) = serde_json::from_str::<Vec<SnapshotEntry>>(&r.scores_snapshot_json)
        else {
            continue;
        };
        for e in entries {
            let streak = e.streak_after.unwrap_or(0);
            if streak <= 0 {
                continue;
            }
            let dmap = summaries_by_aid.get(&e.athlete_id);
            let adj = compute_active_streak_adjusted_dates(streak, r_date, dmap);
            let target = rollover_adjusted_by_aid.entry(e.athlete_id).or_default();
            for d in adj {
                if d.as_str() >= period_start && d.as_str() <= period_end {
                    target.insert(d);
                }
            }
        }
    }

    // Daily wins in period: authoritative rollovers + inferred pre-import past wins (non-retroactive)
    let mut recorded_dates: HashSet<String> = HashSet::new();
    let mut win_dates_by_aid: HashMap<i64, HashSet<String>> = HashMap::new();
    for r in &period_rollovers {
        let ids: Vec<i64> = serde_json::from_str(&r.winner_athlete_ids).unwrap_or_default();
        if ids.is_empty()
            && r.winner_points <= 0.0
            && is_imported_watermark_json(&r.scores_snapshot_json)
        {
            continue;
        }
        recorded_dates.insert(r.tournament_date.clone());
        for id in ids {
            win_dates_by_aid
                .entry(id)
                .or_default()
                .insert(r.tournament_date.clone());
        }
    }
    for (date, scores) in &hist_bundle.win_eligible_by_date {
        if date.as_str() >= today_str || recorded_dates.contains(date) {
            continue;
        }
        let max_pts = scores.values().copied().fold(0.0_f64, f64::max);
        if max_pts <= 0.0 {
            continue;
        }
        for (&aid, &pts) in scores {
            if (pts - max_pts).abs() < 1e-6 {
                win_dates_by_aid
                    .entry(aid)
                    .or_default()
                    .insert(date.clone());
            }
        }
    }

    // Group logs by athlete_id with their historically-scored points
    let mut logs_by_aid: HashMap<i64, Vec<(&ActivityLogRow, f64)>> = HashMap::new();
    for (idx, log) in period_logs.iter().enumerate() {
        let pts = hist_bundle.points_per_log.get(idx).copied().unwrap_or(0.0);
        logs_by_aid
            .entry(log.athlete_id)
            .or_default()
            .push((*log, pts));
    }

    let mut hof_by_aid: HashMap<i64, Vec<HallOfFameHighlight>> = HashMap::new();
    for h in hof_entries {
        if h.achieved_date.as_str() >= period_start && h.achieved_date.as_str() <= period_end {
            hof_by_aid
                .entry(h.athlete_id)
                .or_default()
                .push(HallOfFameHighlight {
                    title: h.title.clone(),
                    category: h.category.clone(),
                    achieved_date: h.achieved_date.clone(),
                    result_text: h.result_text.clone(),
                });
        }
    }

    let core_names: Vec<String> = scoring
        .core_exercises()
        .into_iter()
        .map(|e| e.name.clone())
        .collect();

    // Include all active athletes plus any inactive athletes who logged during the period
    let target_athletes: Vec<&AthleteRow> = athletes
        .iter()
        .filter(|a| {
            a.is_active == 1
                || logs_by_aid.contains_key(&a.id)
                || summaries_by_aid
                    .get(&a.id)
                    .map(|m| m.values().any(|s| s.points > 0.0))
                    .unwrap_or(false)
        })
        .collect();

    let mut payloads: Vec<AthleteWrappedPayload> = Vec::with_capacity(target_athletes.len());
    let mut night_owl_counts: HashMap<i64, usize> = HashMap::new();

    for athlete in &target_athletes {
        let aid = athlete.id;
        let dmap = summaries_by_aid.get(&aid);
        let my_logs = logs_by_aid.get(&aid).map(Vec::as_slice).unwrap_or(&[]);

        // Daily totals from authoritative summaries
        let mut total_points = 0.0_f64;
        let mut active_days = 0usize;
        let mut goals_met = 0usize;
        let mut peak_date: Option<(String, f64)> = None;
        let mut weekday_pts: HashMap<&'static str, f64> = HashMap::new();

        if let Some(map) = dmap {
            for (d_str, summary) in map {
                if d_str.as_str() < period_start || d_str.as_str() > period_end {
                    continue;
                }
                if summary.points > 0.0 {
                    total_points += summary.points;
                    active_days += 1;
                    if let Ok(nd) = NaiveDate::parse_from_str(d_str, "%Y-%m-%d") {
                        *weekday_pts.entry(weekday_name(nd)).or_insert(0.0) += summary.points;
                    }
                    let is_better = match &peak_date {
                        None => true,
                        Some((prev_d, prev_p)) => {
                            summary.points > *prev_p + 1e-6
                                || ((summary.points - *prev_p).abs() <= 1e-6 && d_str < prev_d)
                        }
                    };
                    if is_better {
                        peak_date = Some((d_str.clone(), summary.points));
                    }
                }
                if summary.goal_met {
                    goals_met += 1;
                }
            }
        }

        // Historical settled rollover streak-adjusted dates (from `streak_after` snapshots),
        // kept separate from active-streak adjusted dates so `compute_best_streak` never glues
        // a pre-streak day onto the front of an admin-authoritative `current_streak`.
        let rollover_adjusted = rollover_adjusted_by_aid.remove(&aid).unwrap_or_default();
        let mut period_adjusted = rollover_adjusted.clone();
        for d in
            compute_active_streak_adjusted_dates(athlete.current_streak, last_settled_date, dmap)
        {
            if d.as_str() >= period_start && d.as_str() <= period_end {
                period_adjusted.insert(d);
            }
        }

        let today_pts = dmap
            .and_then(|m| m.get(today_str))
            .map(|s| s.points)
            .unwrap_or(0.0);
        let is_repair_day = athlete.repair_expires_date.as_deref() == Some(today_str);
        let (today_goal_met, live_streak, repaired_today) = compute_live_streak_with_repair(
            &scoring.settings,
            athlete.current_streak,
            today_pts,
            athlete.repairable_streak,
            is_repair_day,
        );
        if repaired_today {
            for d in compute_active_streak_adjusted_dates(live_streak, today_date, dmap) {
                if d.as_str() >= period_start && d.as_str() <= period_end {
                    period_adjusted.insert(d);
                }
            }
        }
        let period_floor_streak = if athlete.current_streak > 0 {
            let active_start = last_settled_date - Duration::days(athlete.current_streak - 1);
            let active_end = if today_goal_met && today_date > last_settled_date {
                today_date
            } else {
                last_settled_date
            };
            let ov_start = active_start.max(start_date);
            let ov_end = active_end.min(end_date);
            if ov_end >= ov_start {
                ((ov_end - ov_start).num_days() + 1).min(live_streak)
            } else {
                0
            }
        } else if repaired_today && live_streak > 0 {
            let active_start = today_date - Duration::days(live_streak - 1);
            let ov_start = active_start.max(start_date);
            let ov_end = today_date.min(end_date);
            if ov_end >= ov_start {
                ((ov_end - ov_start).num_days() + 1).min(live_streak)
            } else {
                0
            }
        } else if today_goal_met && today_date >= start_date && today_date <= end_date {
            1
        } else {
            0
        };

        let wins = if is_full_history {
            athlete.wins.max(0) as usize
        } else {
            win_dates_by_aid.get(&aid).map(HashSet::len).unwrap_or(0)
        };

        if is_full_history {
            let live_today_goal = usize::from(
                today_goal_met && today_date <= end_date && today_date > last_settled_date,
            );
            goals_met = athlete.daily_goals_met.max(0) as usize + live_today_goal;
        } else {
            // Count streak-adjusted days inside bounded periods toward goals_met
            for adj_d in &period_adjusted {
                let already_met = dmap
                    .and_then(|m| m.get(adj_d))
                    .map(|s| s.goal_met)
                    .unwrap_or(false);
                if !already_met {
                    goals_met += 1;
                }
            }
        }

        let streak_floor = if is_full_history {
            period_floor_streak.max(athlete.best_streak)
        } else {
            period_floor_streak
        };
        let mut best_streak = compute_best_streak(dmap, &rollover_adjusted, streak_floor);
        if is_full_history && goals_met > 0 {
            best_streak = best_streak.min(goals_met as i64).max(streak_floor);
        }
        let goal_hit_rate_pct =
            ((goals_met as f64 / effective_period_days as f64) * 100.0).min(100.0);
        let period_buckets = build_period_buckets(start_date, end_date, dmap, &period_adjusted);

        let favorite_weekday = weekday_pts
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(w, _)| w.to_string());

        // Per-log breakdowns
        let mut total_sets = 0usize;
        let mut total_reps = 0.0_f64;
        let mut total_hang_secs = 0.0_f64;
        let mut weighted_sets = 0usize;
        let mut max_load_pct_bw = 0.0_f64;
        let mut high_rep_bonuses = 0usize;
        let mut ex_stats: HashMap<String, (usize, f64, f64)> = HashMap::new(); // (sets, reps, pts)
        let mut mod_counts: HashMap<String, usize> = HashMap::new();
        let mut cat_pts: [f64; 4] = [0.0; 4]; // Push, Pull, Legs, Core
        let mut hourly_counts = vec![0usize; 24];
        let mut quests_claimed = 0usize;
        let mut quest_points = 0.0_f64;
        let mut quest_counts: HashMap<String, usize> = HashMap::new();
        let mut burpee_days = 0usize;
        let mut burpee_points = 0.0_f64;

        for (log, pts) in my_logs {
            // Exclude retroactive 23:55 timestamps from clock histogram
            if log.is_retroactive == 0 {
                if let Some(h) = berlin_hour(&log.logged_at) {
                    hourly_counts[h as usize] += 1;
                }
            }

            match log.entry_type.as_str() {
                "exercise" => {
                    total_sets += 1;
                    if is_timed_exercise(scoring, &log.item_name) {
                        total_hang_secs += log.reps.max(0.0);
                    } else {
                        total_reps += log.reps.max(0.0);
                    }

                    let entry = ex_stats
                        .entry(log.item_name.clone())
                        .or_insert((0, 0.0, 0.0));
                    entry.0 += 1;
                    entry.1 += log.reps.max(0.0);
                    entry.2 += *pts;

                    let mods = parse_modifiers(&log.modifiers);
                    for m in &mods {
                        if !m.eq_ignore_ascii_case("Standard") {
                            *mod_counts.entry(m.clone()).or_insert(0) += 1;
                        }
                    }

                    if log.added_load_pct > 1e-6 {
                        weighted_sets += 1;
                        let pct = log.added_load_pct * 100.0;
                        if pct > max_load_pct_bw {
                            max_load_pct_bw = pct;
                        }
                    }

                    // Detect high-rep fatigue bonus via scoring crate (without duplicating math)
                    if !scoring.is_machine_exercise(&log.item_name) {
                        let (no_bonus_eff, _, _, _, _, _) = compute_effective_reps(
                            scoring,
                            &log.item_name,
                            log.reps,
                            &mods,
                            log.added_load_pct,
                            None,
                        );
                        if no_bonus_eff > 0.0 && log.effective_reps > no_bonus_eff + 1e-2 {
                            high_rep_bonuses += 1;
                        }
                    }

                    let cats = exercise_categories(scoring, &log.item_name);
                    if !cats.is_empty() && *pts > 0.0 {
                        let share = *pts / (cats.len() as f64);
                        for c in cats {
                            let idx = match c {
                                MovementCategory::Push => 0,
                                MovementCategory::Pull => 1,
                                MovementCategory::Legs => 2,
                                MovementCategory::Core => 3,
                            };
                            cat_pts[idx] += share;
                        }
                    }
                }
                "quest" => {
                    quests_claimed += 1;
                    quest_points += *pts;
                    *quest_counts.entry(log.item_name.clone()).or_insert(0) += 1;
                }
                "challenge" if log.item_name == "100 Days of Burpees" => {
                    burpee_days += 1;
                    burpee_points += *pts;
                }
                _ => {}
            }
        }

        // Night owl metric: 21:00..03:59 Berlin non-retroactive logs
        let my_night_count: usize =
            hourly_counts[21..24].iter().sum::<usize>() + hourly_counts[0..4].iter().sum::<usize>();
        if my_night_count > 0 {
            night_owl_counts.insert(aid, my_night_count);
        }

        let mut ex_vec: Vec<(String, usize, f64, f64)> = ex_stats
            .into_iter()
            .map(|(name, (sets, reps, pts))| (name, sets, reps, pts))
            .collect();
        ex_vec.sort_by(|a, b| {
            b.3.total_cmp(&a.3)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.0.cmp(&b.0))
        });
        let top_ex_pts = ex_vec.first().map(|e| e.3).unwrap_or(0.0).max(1.0);
        let top_exercises: Vec<TopExerciseStat> = ex_vec
            .into_iter()
            .take(5)
            .map(|(name, sets, reps, pts)| TopExerciseStat {
                is_hang: is_timed_exercise(scoring, &name),
                name,
                sets,
                total_reps: reps,
                points: pts,
                pct_of_top: ((pts / top_ex_pts) * 100.0).clamp(0.0, 100.0),
            })
            .collect();

        let total_cat_pts: f64 = cat_pts.iter().sum();
        let categories = [
            ("Push", "push", cat_pts[0]),
            ("Pull", "pull", cat_pts[1]),
            ("Legs", "legs", cat_pts[2]),
            ("Core", "core", cat_pts[3]),
        ]
        .into_iter()
        .map(|(name, key, pts)| CategoryStat {
            name: name.to_string(),
            key: key.to_string(),
            points: pts,
            pct: if total_cat_pts > 0.0 {
                (pts / total_cat_pts) * 100.0
            } else {
                0.0
            },
        })
        .collect::<Vec<_>>();

        let (favorite_modifier, favorite_modifier_sets) = mod_counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            .map(|(k, v)| (Some(k), v))
            .unwrap_or((None, 0));

        let (favorite_quest, favorite_quest_count) = quest_counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            .map(|(k, v)| (Some(k), v))
            .unwrap_or((None, 0));

        let peak_hour = hourly_counts
            .iter()
            .enumerate()
            .filter(|(_, &c)| c > 0)
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| a.0.cmp(&b.0)))
            .map(|(h, _)| h as u32);
        let peak_hour_label = match peak_hour {
            Some(h) => format!("{h:02}:00–{:02}:00", (h + 1) % 24),
            None => "—".to_string(),
        };

        // Peak day item breakdown
        let peak_day = peak_date.map(|(date, pts)| {
            let mut item_agg: BTreeMap<(String, String), (usize, f64, f64)> = BTreeMap::new();
            for (log, log_pts) in my_logs {
                if log.tournament_date == date {
                    let e = item_agg
                        .entry((log.entry_type.clone(), log.item_name.clone()))
                        .or_insert((0, 0.0, 0.0));
                    e.0 += 1;
                    e.1 += log.reps.max(0.0);
                    e.2 += *log_pts;
                }
            }
            let mut items: Vec<PeakDayItem> = item_agg
                .into_iter()
                .map(|((etype, name), (count, reps, item_pts))| {
                    let summary = match etype.as_str() {
                        "quest" => format!("Quest · {} pts", fmt_rounded(item_pts)),
                        "challenge" => format!("Challenge · {} pts", fmt_rounded(item_pts)),
                        _ => {
                            if is_timed_exercise(scoring, &name) {
                                format!("{count} sets · {}s", fmt_rounded(reps))
                            } else {
                                format!("{count} sets · {} reps", fmt_rounded(reps))
                            }
                        }
                    };
                    PeakDayItem {
                        label: name,
                        summary,
                        points: item_pts,
                    }
                })
                .collect();
            items.sort_by(|a, b| b.points.total_cmp(&a.points));
            items.truncate(4);
            PeakDayStat {
                date,
                points: pts,
                multiple_of_goal: if daily_goal > 0.0 {
                    pts / daily_goal
                } else {
                    0.0
                },
                top_items: items,
            }
        });

        let (pr_count, top_improvement) = compute_athlete_max_progress(
            aid,
            &core_names,
            all_max_logs,
            all_current_maxes,
            period_start,
            period_end,
            today_str,
        );

        payloads.push(AthleteWrappedPayload {
            athlete_id: aid,
            display_name: athlete.display_name.clone(),
            total_points,
            group_points_share_pct: 0.0, // filled below once group total is known
            rank_by_points: 0,           // filled below
            total_sets,
            total_reps,
            total_hang_secs,
            active_days,
            goals_met,
            goal_hit_rate_pct,
            wins,
            best_streak,
            period_buckets,
            top_exercises,
            categories,
            weighted_sets,
            max_load_pct_bw,
            favorite_modifier,
            favorite_modifier_sets,
            high_rep_bonuses,
            pr_count,
            top_improvement,
            peak_day,
            hourly_counts,
            peak_hour,
            peak_hour_label,
            favorite_weekday,
            quests_claimed,
            quest_points,
            favorite_quest,
            favorite_quest_count,
            burpee_days,
            burpee_points,
            hof_highlights: hof_by_aid.remove(&aid).unwrap_or_default(),
            archetype: fresh_challenger_archetype(), // assigned uniquely across squad below
        });
    }

    // Sort for ranking & podium
    let mut rank_order: Vec<usize> = (0..payloads.len()).collect();
    rank_order.sort_by(|&i, &j| {
        let a = &payloads[i];
        let b = &payloads[j];
        b.total_points
            .total_cmp(&a.total_points)
            .then_with(|| b.wins.cmp(&a.wins))
            .then_with(|| b.goals_met.cmp(&a.goals_met))
            .then_with(|| a.athlete_id.cmp(&b.athlete_id))
    });

    let group_total_points: f64 = payloads.iter().map(|p| p.total_points).sum();
    let group_total_sets: usize = payloads.iter().map(|p| p.total_sets).sum();
    let group_total_reps: f64 = payloads.iter().map(|p| p.total_reps).sum();
    let group_total_hang_secs: f64 = payloads.iter().map(|p| p.total_hang_secs).sum();
    let group_total_goals_met: usize = payloads.iter().map(|p| p.goals_met).sum();
    let group_total_quests: usize = payloads.iter().map(|p| p.quests_claimed).sum();
    let active_athletes_count = payloads.iter().filter(|p| p.active_days > 0).count();

    let mut podium = Vec::with_capacity(rank_order.len());
    for (pos, &idx) in rank_order.iter().enumerate() {
        let rank = pos + 1;
        payloads[idx].rank_by_points = rank;
        payloads[idx].group_points_share_pct = if group_total_points > 0.0 {
            (payloads[idx].total_points / group_total_points) * 100.0
        } else {
            0.0
        };
        let p = &payloads[idx];
        podium.push(PodiumEntry {
            rank,
            athlete_id: p.athlete_id,
            display_name: p.display_name.clone(),
            total_points: p.total_points,
            wins: p.wins,
            goals_met: p.goals_met,
            best_streak: p.best_streak,
        });
    }

    // Assign unique two-element ("The <Modifier> <Role>") archetypes across all active athletes
    assign_unique_archetypes(&mut payloads, effective_period_days);

    // Build Group Superlatives
    let mut superlatives: Vec<SuperlativeAward> = Vec::new();

    // 1. Points Champion
    if let Some(max_pts) = payloads
        .iter()
        .map(|p| p.total_points)
        .filter(|v| *v > 0.0)
        .reduce(f64::max)
    {
        let winners: Vec<&str> = payloads
            .iter()
            .filter(|p| (p.total_points - max_pts).abs() < 1e-6)
            .map(|p| p.display_name.as_str())
            .collect();
        superlatives.push(SuperlativeAward {
            title: "Points Champion".to_string(),
            icon: "trophy".to_string(),
            winner_names: winners.join(" & "),
            metric_value: format!("{} pts", fmt_rounded(max_pts)),
            subtitle: "Highest total score across the period".to_string(),
        });
    }

    // 2. Daily Win Leader
    if let Some(max_wins) = payloads.iter().map(|p| p.wins).filter(|&w| w > 0).max() {
        let winners: Vec<&str> = payloads
            .iter()
            .filter(|p| p.wins == max_wins)
            .map(|p| p.display_name.as_str())
            .collect();
        superlatives.push(SuperlativeAward {
            title: "Crown Collector".to_string(),
            icon: "crown".to_string(),
            winner_names: winners.join(" & "),
            metric_value: format!("{max_wins} win{}", if max_wins == 1 { "" } else { "s" }),
            subtitle: "Most official 21:30 daily victories".to_string(),
        });
    }

    // 3. Streak Legend
    if let Some(max_streak) = payloads
        .iter()
        .map(|p| p.best_streak)
        .filter(|&s| s > 0)
        .max()
    {
        let winners: Vec<&str> = payloads
            .iter()
            .filter(|p| p.best_streak == max_streak)
            .map(|p| p.display_name.as_str())
            .collect();
        superlatives.push(SuperlativeAward {
            title: "Streak Legend".to_string(),
            icon: "flame".to_string(),
            winner_names: winners.join(" & "),
            metric_value: format!("{max_streak} days"),
            subtitle: "Longest consecutive daily-goal streak".to_string(),
        });
    }

    // 4. Biggest Strength Glow-Up
    if let Some(best_gain) = payloads
        .iter()
        .filter_map(|p| p.top_improvement.as_ref().map(|imp| imp.pct_gain))
        .reduce(f64::max)
    {
        let winners: Vec<(&str, &MaxImprovementStat)> = payloads
            .iter()
            .filter_map(|p| {
                p.top_improvement
                    .as_ref()
                    .filter(|imp| (imp.pct_gain - best_gain).abs() < 1e-6)
                    .map(|imp| (p.display_name.as_str(), imp))
            })
            .collect();
        if let Some((_, first_imp)) = winners.first() {
            let names = winners
                .iter()
                .map(|(n, _)| *n)
                .collect::<Vec<_>>()
                .join(" & ");
            superlatives.push(SuperlativeAward {
                title: "Strength Glow-Up".to_string(),
                icon: "spark".to_string(),
                winner_names: names,
                metric_value: format!("+{}%", fmt_rounded(best_gain)),
                subtitle: format!(
                    "{}: {} → {}",
                    first_imp.exercise,
                    fmt_num(first_imp.start_max),
                    fmt_num(first_imp.end_max)
                ),
            });
        }
    }

    // 5. Weighted Warrior
    if let Some(max_w) = payloads
        .iter()
        .map(|p| p.weighted_sets)
        .filter(|&c| c > 0)
        .max()
    {
        let winners: Vec<&str> = payloads
            .iter()
            .filter(|p| p.weighted_sets == max_w)
            .map(|p| p.display_name.as_str())
            .collect();
        superlatives.push(SuperlativeAward {
            title: "Weighted Warrior".to_string(),
            icon: "weight".to_string(),
            winner_names: winners.join(" & "),
            metric_value: format!("{max_w} sets"),
            subtitle: "Most weighted sets logged".to_string(),
        });
    }

    // 6. Quest Master
    if let Some(max_q) = payloads
        .iter()
        .map(|p| p.quests_claimed)
        .filter(|&c| c > 0)
        .max()
    {
        let winners: Vec<&str> = payloads
            .iter()
            .filter(|p| p.quests_claimed == max_q)
            .map(|p| p.display_name.as_str())
            .collect();
        superlatives.push(SuperlativeAward {
            title: "Quest Master".to_string(),
            icon: "check".to_string(),
            winner_names: winners.join(" & "),
            metric_value: format!("{max_q} quests"),
            subtitle: "Most daily quests completed".to_string(),
        });
    }

    // 7. Night Owl
    if let Some(&max_night) = night_owl_counts.values().max() {
        if max_night >= 3 {
            let winners: Vec<&str> = payloads
                .iter()
                .filter(|p| night_owl_counts.get(&p.athlete_id).copied().unwrap_or(0) == max_night)
                .map(|p| p.display_name.as_str())
                .collect();
            superlatives.push(SuperlativeAward {
                title: "Night Owl".to_string(),
                icon: "moon".to_string(),
                winner_names: winners.join(" & "),
                metric_value: format!("{max_night} logs"),
                subtitle: "Most activity logged after 21:00 Berlin".to_string(),
            });
        }
    }

    let group_payload = GroupWrappedPayload {
        period_start: period_start.to_string(),
        period_end: period_end.to_string(),
        period_days,
        daily_goal,
        total_points: group_total_points,
        total_sets: group_total_sets,
        total_reps: group_total_reps,
        total_hang_secs: group_total_hang_secs,
        total_goals_met: group_total_goals_met,
        total_quests_claimed: group_total_quests,
        active_athletes_count,
        podium,
        superlatives,
    };

    (group_payload, payloads)
}

// ── D1 Persistence Helpers ────────────────────────────────────────────────────

async fn compute_from_db(
    db: &D1Database,
    period_start: &str,
    period_end: &str,
) -> Result<(GroupWrappedPayload, Vec<AthleteWrappedPayload>)> {
    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, false).await?;
    let active_ids: HashSet<i64> = athletes
        .iter()
        .filter(|a| a.is_active == 1)
        .map(|a| a.id)
        .collect();
    let all_current_maxes = get_athlete_maxes(db, &athletes, &scoring).await?;
    let active_current_maxes: Vec<AthleteMaxes> = all_current_maxes
        .iter()
        .filter(|m| active_ids.contains(&m.athlete_id))
        .cloned()
        .collect();
    let all_max_logs = load_all_max_logs(db).await?;
    let first_activity_by_aid = load_first_activity_dates(db).await?;

    let logs = db
        .prepare(
            "SELECT id, logged_at, tournament_date, athlete_id, entry_type, item_name, reps, \
             modifiers, added_load_pct, effective_reps, created_by_sub, is_retroactive \
             FROM activity_logs \
             WHERE tournament_date >= ?1 AND tournament_date <= ?2 AND deleted_at IS NULL \
             ORDER BY tournament_date ASC, logged_at ASC, id ASC",
        )
        .bind(&[
            JsValue::from_str(period_start),
            JsValue::from_str(period_end),
        ])?
        .all()
        .await?
        .results::<ActivityLogRow>()?;

    let rollovers = db
        .prepare(
            "SELECT tournament_date, winner_athlete_ids, winner_points, scores_snapshot_json, streak_processed_at \
             FROM daily_rollovers \
             WHERE tournament_date >= ?1 AND tournament_date <= ?2 \
             AND (win_processed_at IS NOT NULL OR streak_processed_at IS NOT NULL)",
        )
        .bind(&[
            JsValue::from_str(period_start),
            JsValue::from_str(period_end),
        ])?
        .all()
        .await?
        .results::<WrappedRolloverRow>()?;

    let hof_entries = db
        .prepare(
            "SELECT athlete_id, category, title, achieved_date, result_text \
             FROM hall_of_fame_entries \
             WHERE achieved_date >= ?1 AND achieved_date <= ?2 \
             ORDER BY achieved_date ASC, id ASC",
        )
        .bind(&[
            JsValue::from_str(period_start),
            JsValue::from_str(period_end),
        ])?
        .all()
        .await?
        .results::<WrappedHallOfFameRow>()?;

    let today_str = today_berlin();
    let today_date = NaiveDate::parse_from_str(&today_str, "%Y-%m-%d")
        .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 12, 17).unwrap());
    let last_settled_date = load_last_settled_date(db, today_date, &today_str).await?;
    let last_settled_str = last_settled_date.format("%Y-%m-%d").to_string();
    let earliest_log_date = load_earliest_log_date(db).await.ok().flatten();
    let is_full_history = period_end >= last_settled_str.as_str()
        && earliest_log_date
            .as_deref()
            .map(|min_d| period_start <= min_d)
            .unwrap_or(true);
    Ok(compute_wrapped_data(
        &athletes,
        &logs,
        &active_current_maxes,
        &all_current_maxes,
        &all_max_logs,
        &first_activity_by_aid,
        &rollovers,
        &hof_entries,
        &scoring,
        period_start,
        period_end,
        &today_str,
        last_settled_date,
        is_full_history,
    ))
}

async fn ensure_unique_slug(db: &D1Database, base_slug: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct SlugRow {
        slug: String,
    }
    let existing: HashSet<String> = db
        .prepare("SELECT slug FROM wrapped_editions")
        .all()
        .await?
        .results::<SlugRow>()?
        .into_iter()
        .map(|r| r.slug)
        .collect();

    if !existing.contains(base_slug) {
        return Ok(base_slug.to_string());
    }
    for n in 2..=999 {
        let candidate = format!("{base_slug}-{n}");
        if !existing.contains(&candidate) {
            return Ok(candidate);
        }
    }
    Ok(format!(
        "{base_slug}-{}",
        now_utc_iso().replace([':', '-'], "")
    ))
}

#[allow(clippy::too_many_arguments)]
pub async fn create_wrapped_edition(
    db: &D1Database,
    title: &str,
    subtitle: &str,
    period_start: &str,
    period_end: &str,
    status: &str,
    created_by_sub: Option<&str>,
) -> Result<(i64, String, usize)> {
    let status = match status {
        "live" => "live",
        "archived" => "archived",
        _ => "test",
    };
    let (group_payload, athlete_payloads) = compute_from_db(db, period_start, period_end).await?;
    let group_json = serde_json::to_string(&group_payload)
        .map_err(|e| worker::Error::RustError(format!("Failed to serialize group wrapped: {e}")))?;

    let base_slug = if status == "test" {
        format!("test-{}", slugify_title(title))
    } else {
        slugify_title(title)
    };
    let slug = ensure_unique_slug(db, &base_slug).await?;
    let now_iso = now_utc_iso();
    let published_at = if status == "live" {
        Some(now_iso.as_str())
    } else {
        None
    };

    // If publishing live, auto-archive any previously live edition so only 1 live banner shows.
    if status == "live" {
        db.prepare("UPDATE wrapped_editions SET status = 'archived' WHERE status = 'live'")
            .run()
            .await?;
    }

    db.prepare(
        "INSERT INTO wrapped_editions \
         (slug, title, subtitle, period_start, period_end, status, group_payload_json, generated_at, published_at, created_by_sub) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )
    .bind(&[
        JsValue::from_str(&slug),
        JsValue::from_str(title),
        JsValue::from_str(subtitle),
        JsValue::from_str(period_start),
        JsValue::from_str(period_end),
        JsValue::from_str(status),
        JsValue::from_str(&group_json),
        JsValue::from_str(&now_iso),
        opt_str_js(published_at),
        opt_str_js(created_by_sub),
    ])?
    .run()
    .await?;

    #[derive(Deserialize)]
    struct IdRow {
        id: i64,
    }
    let edition_id = db
        .prepare("SELECT id FROM wrapped_editions WHERE slug = ?1 LIMIT 1")
        .bind(&[JsValue::from_str(&slug)])?
        .all()
        .await?
        .results::<IdRow>()?
        .into_iter()
        .next()
        .map(|r| r.id)
        .ok_or_else(|| worker::Error::RustError("Inserted wrapped edition not found".into()))?;

    let count = athlete_payloads.len();
    write_athlete_snapshots(db, edition_id, &athlete_payloads).await?;
    Ok((edition_id, slug, count))
}

async fn write_athlete_snapshots(
    db: &D1Database,
    edition_id: i64,
    payloads: &[AthleteWrappedPayload],
) -> Result<()> {
    let mut stmts: Vec<D1PreparedStatement> = Vec::with_capacity(payloads.len() + 1);
    stmts.push(
        db.prepare("DELETE FROM wrapped_snapshots WHERE edition_id = ?1")
            .bind(&[JsValue::from_f64(edition_id as f64)])?,
    );
    for p in payloads {
        let json = serde_json::to_string(p)
            .map_err(|e| worker::Error::RustError(format!("Snapshot serialize error: {e}")))?;
        stmts.push(
            db.prepare(
                "INSERT INTO wrapped_snapshots (edition_id, athlete_id, payload_json) \
                 VALUES (?1, ?2, ?3)",
            )
            .bind(&[
                JsValue::from_f64(edition_id as f64),
                JsValue::from_f64(p.athlete_id as f64),
                JsValue::from_str(&json),
            ])?,
        );
    }
    db.batch(stmts).await?;
    Ok(())
}

pub async fn regenerate_wrapped_edition(db: &D1Database, edition_id: i64) -> Result<Option<usize>> {
    let Some(ed) = load_edition_by_id(db, edition_id).await? else {
        return Ok(None);
    };
    let (group_payload, athlete_payloads) =
        compute_from_db(db, &ed.period_start, &ed.period_end).await?;
    let group_json = serde_json::to_string(&group_payload)
        .map_err(|e| worker::Error::RustError(format!("Failed to serialize group wrapped: {e}")))?;
    let now_iso = now_utc_iso();

    db.prepare(
        "UPDATE wrapped_editions SET group_payload_json = ?1, generated_at = ?2 WHERE id = ?3",
    )
    .bind(&[
        JsValue::from_str(&group_json),
        JsValue::from_str(&now_iso),
        JsValue::from_f64(edition_id as f64),
    ])?
    .run()
    .await?;

    let count = athlete_payloads.len();
    write_athlete_snapshots(db, edition_id, &athlete_payloads).await?;
    Ok(Some(count))
}

pub async fn set_wrapped_edition_status(
    db: &D1Database,
    edition_id: i64,
    new_status: &str,
) -> Result<Option<WrappedEditionRow>> {
    let status = match new_status {
        "live" => "live",
        "archived" => "archived",
        "test" => "test",
        _ => return Ok(None),
    };
    let Some(ed) = load_edition_by_id(db, edition_id).await? else {
        return Ok(None);
    };

    if status == "live" {
        db.prepare(
            "UPDATE wrapped_editions SET status = 'archived' WHERE status = 'live' AND id != ?1",
        )
        .bind(&[JsValue::from_f64(edition_id as f64)])?
        .run()
        .await?;
        let now_iso = now_utc_iso();
        let pub_at = ed.published_at.as_deref().unwrap_or(&now_iso);
        let next_slug = if ed.slug.starts_with("test-") {
            ensure_unique_slug(db, &slugify_title(&ed.title)).await?
        } else {
            ed.slug.clone()
        };
        db.prepare(
            "UPDATE wrapped_editions SET status = 'live', slug = ?1, published_at = ?2 WHERE id = ?3",
        )
        .bind(&[
            JsValue::from_str(&next_slug),
            JsValue::from_str(pub_at),
            JsValue::from_f64(edition_id as f64),
        ])?
        .run()
        .await?;
    } else {
        db.prepare("UPDATE wrapped_editions SET status = ?1 WHERE id = ?2")
            .bind(&[
                JsValue::from_str(status),
                JsValue::from_f64(edition_id as f64),
            ])?
            .run()
            .await?;
    }

    load_edition_by_id(db, edition_id).await
}

pub async fn delete_wrapped_edition(db: &D1Database, edition_id: i64) -> Result<()> {
    db.prepare("DELETE FROM wrapped_editions WHERE id = ?1")
        .bind(&[JsValue::from_f64(edition_id as f64)])?
        .run()
        .await?;
    Ok(())
}

pub async fn load_edition_by_id(
    db: &D1Database,
    edition_id: i64,
) -> Result<Option<WrappedEditionRow>> {
    let rows = db
        .prepare(
            "SELECT id, slug, title, subtitle, period_start, period_end, status, \
             group_payload_json, generated_at, published_at, created_by_sub \
             FROM wrapped_editions WHERE id = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_f64(edition_id as f64)])?
        .all()
        .await?
        .results::<WrappedEditionRow>()?;
    Ok(rows.into_iter().next())
}

pub async fn load_edition_by_slug(
    db: &D1Database,
    slug: &str,
) -> Result<Option<WrappedEditionRow>> {
    let rows = db
        .prepare(
            "SELECT id, slug, title, subtitle, period_start, period_end, status, \
             group_payload_json, generated_at, published_at, created_by_sub \
             FROM wrapped_editions WHERE slug = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_str(slug)])?
        .all()
        .await?
        .results::<WrappedEditionRow>()?;
    Ok(rows.into_iter().next())
}

pub async fn load_athlete_snapshot(
    db: &D1Database,
    edition_id: i64,
    athlete_id: i64,
) -> Result<Option<AthleteWrappedPayload>> {
    #[derive(Deserialize)]
    struct PayloadRow {
        payload_json: String,
    }
    let row = db
        .prepare(
            "SELECT payload_json FROM wrapped_snapshots \
             WHERE edition_id = ?1 AND athlete_id = ?2 LIMIT 1",
        )
        .bind(&[
            JsValue::from_f64(edition_id as f64),
            JsValue::from_f64(athlete_id as f64),
        ])?
        .all()
        .await?
        .results::<PayloadRow>()?
        .into_iter()
        .next();

    Ok(row.and_then(|r| serde_json::from_str::<AthleteWrappedPayload>(&r.payload_json).ok()))
}

pub async fn list_wrapped_editions(db: &D1Database) -> Result<Vec<WrappedEditionSummary>> {
    let res = db
        .prepare(
            "SELECT e.id, e.slug, e.title, e.subtitle, e.period_start, e.period_end, e.status, \
             e.generated_at, e.published_at, COUNT(s.athlete_id) AS athlete_count \
             FROM wrapped_editions e \
             LEFT JOIN wrapped_snapshots s ON s.edition_id = e.id \
             GROUP BY e.id \
             ORDER BY CASE e.status WHEN 'live' THEN 0 WHEN 'test' THEN 1 ELSE 2 END, e.id DESC",
        )
        .all()
        .await;
    match res {
        Ok(r) => r.results::<WrappedEditionSummary>(),
        Err(_) => Ok(vec![]),
    }
}

pub async fn load_homepage_banners(
    db: &D1Database,
    is_organizer: bool,
) -> Result<Vec<WrappedBannerView>> {
    #[derive(Deserialize)]
    struct BannerRow {
        id: i64,
        slug: String,
        title: String,
        subtitle: String,
        period_start: String,
        period_end: String,
        status: String,
    }
    let sql = if is_organizer {
        "SELECT id, slug, title, subtitle, period_start, period_end, status \
         FROM wrapped_editions WHERE status IN ('test', 'live') \
         ORDER BY CASE status WHEN 'test' THEN 0 ELSE 1 END, id DESC LIMIT 2"
    } else {
        "SELECT id, slug, title, subtitle, period_start, period_end, status \
         FROM wrapped_editions WHERE status = 'live' ORDER BY id DESC LIMIT 1"
    };
    let rows = match db.prepare(sql).all().await {
        Ok(r) => r.results::<BannerRow>().unwrap_or_default(),
        Err(_) => return Ok(vec![]),
    };

    // At most one 'test' banner (newest) and one 'live' banner (newest)
    let mut seen_test = false;
    let mut seen_live = false;
    let mut out = Vec::new();
    for r in rows {
        let is_test = r.status == "test";
        if is_test {
            if seen_test {
                continue;
            }
            seen_test = true;
        } else {
            if seen_live {
                continue;
            }
            seen_live = true;
        }
        out.push(WrappedBannerView {
            edition_id: r.id,
            slug: r.slug,
            title: r.title,
            subtitle: r.subtitle,
            period_label: format_period_label(&r.period_start, &r.period_end),
            is_test,
        });
    }
    Ok(out)
}

pub async fn load_nav_wrapped_link(
    db: &D1Database,
    is_organizer: bool,
) -> Result<Option<(String, String)>> {
    #[derive(Deserialize)]
    struct LinkRow {
        slug: String,
        title: String,
        status: String,
    }
    let sql = if is_organizer {
        "SELECT slug, title, status FROM wrapped_editions \
         ORDER BY CASE status WHEN 'live' THEN 0 WHEN 'test' THEN 1 ELSE 2 END, id DESC LIMIT 1"
    } else {
        "SELECT slug, title, status FROM wrapped_editions \
         WHERE status IN ('live', 'archived') \
         ORDER BY CASE status WHEN 'live' THEN 0 ELSE 1 END, id DESC LIMIT 1"
    };
    let row = match db.prepare(sql).all().await {
        Ok(r) => r
            .results::<LinkRow>()
            .ok()
            .and_then(|v| v.into_iter().next()),
        Err(_) => None,
    };
    Ok(row.map(|r| {
        let url = format!("/wrapped/{}", r.slug);
        let label = if r.status == "test" {
            format!("{} (Test)", r.title)
        } else {
            r.title
        };
        (url, label)
    }))
}

pub async fn load_earliest_log_date(db: &D1Database) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct MinDateRow {
        d: Option<String>,
    }
    let row = db
        .prepare("SELECT MIN(tournament_date) AS d FROM activity_logs WHERE deleted_at IS NULL")
        .all()
        .await?
        .results::<MinDateRow>()?
        .into_iter()
        .next();
    Ok(row.and_then(|r| r.d))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_athlete(id: i64, name: &str) -> AthleteRow {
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
            repairable_streak: 0,
            repair_expires_date: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mk_log(
        id: i64,
        date: &str,
        logged_at: &str,
        athlete_id: i64,
        entry_type: &str,
        item_name: &str,
        reps: f64,
        modifiers: &str,
        added_load_pct: f64,
        effective_reps: f64,
        is_retroactive: i64,
    ) -> ActivityLogRow {
        ActivityLogRow {
            id,
            logged_at: logged_at.to_string(),
            tournament_date: date.to_string(),
            athlete_id,
            entry_type: entry_type.to_string(),
            item_name: item_name.to_string(),
            reps,
            modifiers: modifiers.to_string(),
            added_load_pct,
            effective_reps,
            created_by_sub: None,
            is_retroactive,
        }
    }

    #[test]
    fn test_slugify_and_format_helpers() {
        assert_eq!(slugify_title("2026 Wrapped!"), "2026-wrapped");
        assert_eq!(slugify_title("  Q4 / Winter Recap  "), "q4-winter-recap");
        assert_eq!(slugify_title("!!!"), "wrapped");
        assert_eq!(
            format_period_label("2026-01-01", "2026-12-17"),
            "Jan 1 – Dec 17, 2026"
        );
        assert_eq!(
            format_period_label("2025-11-01", "2026-01-15"),
            "Nov 1, 2025 – Jan 15, 2026"
        );
        assert_eq!(format_duration_secs(45.0), "45s");
        assert_eq!(format_duration_secs(125.0), "2m 5s");
        assert_eq!(format_duration_secs(3660.0), "1h 1m");
    }

    #[test]
    fn test_compute_wrapped_data_full_pipeline_and_edge_cases() {
        let scoring = ScoringConfig::default();
        let athletes = vec![
            mk_athlete(1, "Seb"),
            mk_athlete(2, "Felix"),
            mk_athlete(3, "Newbie"),
        ];
        let current_maxes = vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([
                    ("Push-ups".to_string(), Some(60.0)),
                    ("Pull-ups".to_string(), Some(20.0)),
                    ("Dips".to_string(), Some(30.0)),
                ]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Felix".to_string(),
                maxes: HashMap::from([
                    ("Push-ups".to_string(), Some(60.0)),
                    ("Pull-ups".to_string(), Some(18.0)),
                    ("Dips".to_string(), Some(30.0)),
                ]),
            },
            AthleteMaxes {
                athlete_id: 3,
                display_name: "Newbie".to_string(),
                maxes: HashMap::new(),
            },
        ];

        // Felix improves Pull-ups from 12 -> 18 (+50% PR!) during the period
        let max_logs = vec![
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Pull-ups".to_string(),
                max_reps: 12.0,
                logged_at: "2026-01-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Pull-ups".to_string(),
                max_reps: 18.0,
                logged_at: "2026-06-05T10:00:00Z".to_string(),
            },
        ];

        let logs = vec![
            // Day 1: Felix does Dips (weighted +20% BW, high-rep bonus eff_reps > no_bonus)
            mk_log(
                1,
                "2026-06-01",
                "2026-06-01T18:30:00Z", // 20:30 Berlin (CEST)
                2,
                "exercise",
                "Dips",
                20.0,
                "Rings",
                0.20,
                70.0, // > 20 * 2 * (1 + 0.4) = 56 => fatigue bonus detected
                0,
            ),
            // Day 1: Seb adds a retroactive 2000-pt quest — counts for points, NOT wins!
            mk_log(
                2,
                "2026-06-01",
                "2026-06-01T21:55:00Z",
                1,
                "quest",
                "Backfilled Quest",
                2000.0,
                "Standard",
                0.0,
                2000.0,
                1,
            ),
            // Day 2: Felix logs Hang (sec) + a Quest + Burpees
            mk_log(
                3,
                "2026-06-02",
                "2026-06-02T19:15:00Z", // 21:15 Berlin
                2,
                "exercise",
                "Hang (sec)",
                65.0,
                "Standard",
                0.0,
                65.0,
                0,
            ),
            mk_log(
                4,
                "2026-06-02",
                "2026-06-02T19:20:00Z",
                2,
                "quest",
                "Full Body Athlete",
                500.0,
                "Standard",
                0.0,
                500.0,
                0,
            ),
            mk_log(
                5,
                "2026-06-02",
                "2026-06-02T19:25:00Z",
                2,
                "challenge",
                "100 Days of Burpees",
                150.0,
                "Standard",
                0.0,
                150.0,
                0,
            ),
        ];

        let hof = vec![WrappedHallOfFameRow {
            athlete_id: 2,
            category: "skill".to_string(),
            title: "First Muscle-Up".to_string(),
            achieved_date: "2026-06-02".to_string(),
            result_text: "Strict bar muscle-up".to_string(),
        }];

        let first_activity =
            HashMap::from([(1, "2026-06-01".to_string()), (2, "2026-06-01".to_string())]);
        let (group, per_athlete) = compute_wrapped_data(
            &athletes,
            &logs,
            &current_maxes,
            &current_maxes,
            &max_logs,
            &first_activity,
            &[],
            &hof,
            &scoring,
            "2026-06-01",
            "2026-06-10",
            "2026-06-20",
            NaiveDate::from_ymd_opt(2026, 6, 19).unwrap(),
            false,
        );

        assert_eq!(group.period_days, 10);
        assert_eq!(group.active_athletes_count, 2);
        assert_eq!(group.total_sets, 2);
        assert_eq!(group.total_hang_secs, 65.0);
        assert_eq!(group.total_reps, 20.0); // Hang excluded from reps

        let felix = per_athlete.iter().find(|p| p.athlete_id == 2).unwrap();
        assert_eq!(felix.wins, 2); // Won both Jun 1 (Seb was retroactive) and Jun 2!
        assert_eq!(felix.best_streak, 2);
        assert_eq!(felix.goals_met, 2);
        assert_eq!(felix.weighted_sets, 1);
        assert!((felix.max_load_pct_bw - 20.0).abs() < 1e-6);
        assert_eq!(felix.high_rep_bonuses, 1);
        assert_eq!(felix.favorite_modifier.as_deref(), Some("Rings"));
        assert_eq!(felix.quests_claimed, 1);
        assert_eq!(felix.favorite_quest.as_deref(), Some("Full Body Athlete"));
        assert_eq!(felix.favorite_quest_count, 1);
        assert_eq!(felix.burpee_days, 1);
        assert_eq!(felix.hof_highlights.len(), 1);
        assert_eq!(felix.pr_count, 1);
        let imp = felix.top_improvement.as_ref().unwrap();
        assert_eq!(imp.exercise, "Pull-ups");
        assert!((imp.pct_gain - 50.0).abs() < 1e-6);
        assert_eq!(felix.hourly_counts[21], 3); // 3 logs at 21:xx Berlin on Jun 2
        assert_eq!(felix.hourly_counts[20], 1); // 1 log at 20:30 Berlin on Jun 1

        let seb = per_athlete.iter().find(|p| p.athlete_id == 1).unwrap();
        assert_eq!(seb.wins, 0); // Retroactive quest cannot grant a win!
        assert!((seb.total_points - 2000.0).abs() < 1e-6);
        // Retroactive log excluded from hourly clock
        assert_eq!(seb.hourly_counts.iter().sum::<usize>(), 0);

        // Zero-log athlete renders cleanly without panics or NaNs
        let newbie = per_athlete.iter().find(|p| p.athlete_id == 3).unwrap();
        assert_eq!(newbie.active_days, 0);
        assert_eq!(newbie.total_points, 0.0);
        assert_eq!(newbie.archetype.title, "The Fresh Challenger");
        assert!(newbie.top_exercises.is_empty());

        // Superlatives populated
        assert!(group
            .superlatives
            .iter()
            .any(|s| s.title == "Strength Glow-Up" && s.winner_names == "Felix"));
        assert!(group
            .superlatives
            .iter()
            .any(|s| s.title == "Crown Collector" && s.winner_names == "Felix"));
    }

    #[test]
    fn test_wrapped_streak_bridges_adjusted_gaps_clamps_to_period_and_reads_rollover_streaks() {
        let scoring = ScoringConfig::default();
        let mut seb = mk_athlete(1, "Seb");
        seb.current_streak = 10; // Settled 10-day active streak ending 2026-12-16 (Dec 7..Dec 16)
        let mut oliver = mk_athlete(2, "Oliver");
        oliver.current_streak = 0; // Later broke his streak, but had streak_after=6 on Dec 10!
        let athletes = vec![seb, oliver];

        // Seb only has raw logs on Dec 7, 8, 10, 16 (Dec 9, 11..15 were forgiven/adjusted gaps)
        let logs = vec![
            mk_log(
                1,
                "2026-12-07",
                "2026-12-07T18:00:00Z",
                1,
                "quest",
                "Q",
                500.0,
                "Standard",
                0.0,
                500.0,
                0,
            ),
            mk_log(
                2,
                "2026-12-08",
                "2026-12-08T18:00:00Z",
                1,
                "quest",
                "Q",
                500.0,
                "Standard",
                0.0,
                500.0,
                0,
            ),
            mk_log(
                3,
                "2026-12-10",
                "2026-12-10T18:00:00Z",
                1,
                "quest",
                "Q",
                500.0,
                "Standard",
                0.0,
                500.0,
                0,
            ),
            mk_log(
                4,
                "2026-12-16",
                "2026-12-16T18:00:00Z",
                1,
                "quest",
                "Q",
                500.0,
                "Standard",
                0.0,
                500.0,
                0,
            ),
            // Today (Dec 17): Seb hits 500+ pts -> live_streak = 11!
            mk_log(
                5,
                "2026-12-17",
                "2026-12-17T18:00:00Z",
                1,
                "quest",
                "Q",
                600.0,
                "Standard",
                0.0,
                600.0,
                0,
            ),
            // Oliver only logged Dec 5 and Dec 10, with a rollover on Dec 10 recording streak_after=6
            mk_log(
                6,
                "2026-12-05",
                "2026-12-05T18:00:00Z",
                2,
                "quest",
                "Q",
                500.0,
                "Standard",
                0.0,
                500.0,
                0,
            ),
        ];

        let rollovers = vec![WrappedRolloverRow {
            tournament_date: "2026-12-10".to_string(),
            winner_athlete_ids: "[2]".to_string(),
            winner_points: 550.0,
            scores_snapshot_json: r#"[{"athlete_id":2,"display_name":"Oliver","points":550.0,"goal_met":true,"winner":true,"streak_before":5,"streak_after":6}]"#.to_string(),
            streak_processed_at: Some("2026-12-11T00:05:00Z".to_string()),
        }];

        let last_settled = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();

        // 1. Full period (Dec 1 .. Dec 17): Seb gets 11d (10 settled + today), Oliver gets 6d via rollover streak_after
        let (_, full) = compute_wrapped_data(
            &athletes,
            &logs,
            &[],
            &[],
            &[],
            &HashMap::new(),
            &rollovers,
            &[],
            &scoring,
            "2026-12-01",
            "2026-12-17",
            "2026-12-17",
            last_settled,
            false,
        );
        let seb_full = full.iter().find(|p| p.athlete_id == 1).unwrap();
        assert_eq!(seb_full.best_streak, 11);
        assert_eq!(seb_full.goals_met, 11);

        let oliver_full = full.iter().find(|p| p.athlete_id == 2).unwrap();
        assert_eq!(oliver_full.best_streak, 6);
        assert_eq!(oliver_full.goals_met, 6);

        // 2. Short 5-day period (Dec 13 .. Dec 17): Seb's 11-day streak clamps strictly to 5 days!
        let (_, short) = compute_wrapped_data(
            &athletes,
            &logs,
            &[],
            &[],
            &[],
            &HashMap::new(),
            &rollovers,
            &[],
            &scoring,
            "2026-12-13",
            "2026-12-17",
            "2026-12-17",
            last_settled,
            false,
        );
        let seb_short = short.iter().find(|p| p.athlete_id == 1).unwrap();
        assert_eq!(seb_short.best_streak, 5);
        assert_eq!(seb_short.goals_met, 5);

        // 3. Full-history Wrapped: uses authoritative Admin board values and NEVER glues a
        // pre-streak day (Dec 6) onto the front of an admin-set 10-day streak (Dec 7..Dec 16).
        let mut oliver_admin = mk_athlete(3, "OliverAdmin");
        oliver_admin.current_streak = 10;
        oliver_admin.daily_goals_met = 10;
        oliver_admin.wins = 36;
        let pre_streak_logs = vec![
            // Day immediately before active_start (Dec 6) has 500+ raw pts
            mk_log(
                10,
                "2026-12-06",
                "2026-12-06T18:00:00Z",
                3,
                "quest",
                "Q",
                600.0,
                "Standard",
                0.0,
                600.0,
                0,
            ),
            mk_log(
                11,
                "2026-12-07",
                "2026-12-07T18:00:00Z",
                3,
                "quest",
                "Q",
                600.0,
                "Standard",
                0.0,
                600.0,
                0,
            ),
            mk_log(
                12,
                "2026-12-16",
                "2026-12-16T18:00:00Z",
                3,
                "quest",
                "Q",
                600.0,
                "Standard",
                0.0,
                600.0,
                0,
            ),
        ];
        let (_, full_hist) = compute_wrapped_data(
            &[oliver_admin],
            &pre_streak_logs,
            &[],
            &[],
            &[],
            &HashMap::new(),
            &[],
            &[],
            &scoring,
            "2026-01-01",
            "2026-12-17",
            "2026-12-17",
            last_settled,
            true,
        );
        let oa = &full_hist[0];
        assert_eq!(oa.best_streak, 10); // Exact admin value (NOT 11!)
        assert_eq!(oa.goals_met, 10); // Exact admin value
        assert_eq!(oa.wins, 36); // Exact admin value
    }

    #[test]
    fn test_unique_two_element_archetypes_and_iron_metronome_gate() {
        let mk_payload = |id: i64,
                          name: &str,
                          pts: f64,
                          goals: usize,
                          streak: i64,
                          hit_pct: f64,
                          wins: usize| {
            AthleteWrappedPayload {
                athlete_id: id,
                display_name: name.to_string(),
                total_points: pts,
                group_points_share_pct: 20.0,
                rank_by_points: id as usize,
                total_sets: 300,
                total_reps: 5000.0,
                total_hang_secs: 0.0,
                active_days: goals.max(1),
                goals_met: goals,
                goal_hit_rate_pct: hit_pct,
                wins,
                best_streak: streak,
                period_buckets: vec![],
                top_exercises: vec![],
                categories: vec![
                    CategoryStat {
                        name: "Push".into(),
                        key: "push".into(),
                        points: 300.0,
                        pct: 30.0,
                    },
                    CategoryStat {
                        name: "Pull".into(),
                        key: "pull".into(),
                        points: 300.0,
                        pct: 30.0,
                    },
                    CategoryStat {
                        name: "Legs".into(),
                        key: "legs".into(),
                        points: 200.0,
                        pct: 20.0,
                    },
                    CategoryStat {
                        name: "Core".into(),
                        key: "core".into(),
                        points: 200.0,
                        pct: 20.0,
                    },
                ],
                weighted_sets: if id == 2 { 40 } else { 0 },
                max_load_pct_bw: if id == 2 { 25.0 } else { 0.0 },
                favorite_modifier: None,
                favorite_modifier_sets: 0,
                high_rep_bonuses: if id == 3 { 90 } else { 10 },
                pr_count: if id == 4 { 12 } else { 1 },
                top_improvement: if id == 4 {
                    Some(MaxImprovementStat {
                        exercise: "Pull-ups".into(),
                        start_max: 10.0,
                        end_max: 18.0,
                        delta: 8.0,
                        pct_gain: 80.0,
                        spark_points: vec![],
                    })
                } else {
                    None
                },
                peak_day: Some(PeakDayStat {
                    date: "2026-08-03".into(),
                    points: if id == 5 { 21000.0 } else { 1500.0 },
                    multiple_of_goal: if id == 5 { 42.0 } else { 3.0 },
                    top_items: vec![],
                }),
                hourly_counts: vec![0usize; 24],
                peak_hour: None,
                peak_hour_label: "—".into(),
                favorite_weekday: None,
                quests_claimed: 5,
                quest_points: 2000.0,
                favorite_quest: None,
                favorite_quest_count: 0,
                burpee_days: 0,
                burpee_points: 0.0,
                hof_highlights: vec![],
                archetype: fresh_challenger_archetype(),
            }
        };

        let mut squad = vec![
            mk_payload(1, "Seb", 200000.0, 145, 145, 96.0, 47),
            mk_payload(2, "Oliver", 195000.0, 145, 145, 96.0, 36),
            mk_payload(3, "Felix", 160000.0, 144, 142, 95.0, 34),
            mk_payload(4, "Fabian P", 140000.0, 141, 140, 93.0, 17),
            // Sporadic streaker (like Leon: 19d streak early, 50/150 days = 33% hit rate)
            mk_payload(5, "Leon", 80000.0, 50, 19, 33.3, 3),
        ];

        assign_unique_archetypes(&mut squad, 150);

        // Every active athlete MUST have a unique two-element title ("The <Mod> <Role>")
        let titles: HashSet<&str> = squad.iter().map(|p| p.archetype.title.as_str()).collect();
        assert_eq!(
            titles.len(),
            squad.len(),
            "Expected all unique titles: {titles:?}"
        );
        for p in &squad {
            assert!(p.archetype.title.starts_with("The "));
            assert!(p.archetype.title.split_whitespace().count() >= 3);
        }

        // Sporadic streaker (Leon) must NEVER receive "Iron" or "Metronome"
        let leon = squad.iter().find(|p| p.athlete_id == 5).unwrap();
        assert!(!leon.archetype.title.contains("Iron"));
        assert!(!leon.archetype.title.contains("Metronome"));
    }

    #[test]
    fn test_wrapped_uses_persisted_best_streak_on_full_history_only() {
        let scoring = ScoringConfig::default();
        let last_settled = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();

        let mut leon = mk_athlete(6, "Leon");
        leon.current_streak = 0;
        leon.best_streak = 40;
        leon.daily_goals_met = 50;
        leon.wins = 3;

        // Only 2 consecutive goal days in recent logs; persisted best_streak = 40 reflects
        // his earlier broken pre-cutover streak.
        let logs = vec![
            mk_log(
                1,
                "2026-12-10",
                "2026-12-10T18:00:00Z",
                6,
                "quest",
                "Q",
                600.0,
                "Standard",
                0.0,
                600.0,
                0,
            ),
            mk_log(
                2,
                "2026-12-11",
                "2026-12-11T18:00:00Z",
                6,
                "quest",
                "Q",
                600.0,
                "Standard",
                0.0,
                600.0,
                0,
            ),
        ];

        // Full-history edition honors persisted `athlete.best_streak = 40`
        let (_, full) = compute_wrapped_data(
            &[leon.clone()],
            &logs,
            &[],
            &[],
            &[],
            &HashMap::new(),
            &[],
            &[],
            &scoring,
            "2026-01-01",
            "2026-12-17",
            "2026-12-17",
            last_settled,
            true,
        );
        assert_eq!(full[0].best_streak, 40);
        assert_eq!(full[0].goals_met, 50);

        // Short 30-day window does NOT bleed the all-time 40-day streak into December
        let (_, window_30d) = compute_wrapped_data(
            &[leon],
            &logs,
            &[],
            &[],
            &[],
            &HashMap::new(),
            &[],
            &[],
            &scoring,
            "2026-11-18",
            "2026-12-17",
            "2026-12-17",
            last_settled,
            false,
        );
        assert_eq!(window_30d[0].best_streak, 2);
        assert_eq!(window_30d[0].goals_met, 2);
    }

    #[test]
    fn test_wrapped_ignores_unsettled_2130_snapshot_for_today_points() {
        let scoring = ScoringConfig::default();
        let athletes = vec![mk_athlete(1, "Seb")];
        let logs = vec![mk_log(
            1,
            "2026-12-18",
            "2026-12-18T21:00:00Z",
            1,
            "quest",
            "Q",
            600.0,
            "Standard",
            0.0,
            600.0,
            0,
        )];
        let rollovers = vec![WrappedRolloverRow {
            tournament_date: "2026-12-18".to_string(),
            winner_athlete_ids: "[1]".to_string(),
            winner_points: 300.0,
            scores_snapshot_json:
                r#"[{"athlete_id":1,"display_name":"Seb","points":300.0,"goal_met":false,"winner":true}]"#
                    .to_string(),
            streak_processed_at: None,
        }];
        let last_settled = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();

        let (_, per_athlete) = compute_wrapped_data(
            &athletes,
            &logs,
            &[],
            &[],
            &[],
            &HashMap::new(),
            &rollovers,
            &[],
            &scoring,
            "2026-12-18",
            "2026-12-18",
            "2026-12-18",
            last_settled,
            false,
        );

        let seb = per_athlete.iter().find(|p| p.athlete_id == 1).unwrap();
        assert!(
            (seb.total_points - 600.0).abs() < 1e-6,
            "expected live 600.0 pts, got {}",
            seb.total_points
        );
        assert_eq!(seb.goals_met, 1);
        assert_eq!(seb.wins, 1);
    }

    #[test]
    fn test_is_timed_exercise_recognizes_isometrics_and_sec_suffix() {
        let scoring = ScoringConfig::default();
        assert!(is_timed_exercise(&scoring, "Hang (sec)"));
        assert!(is_timed_exercise(&scoring, "Horse Stance (sec)"));
        assert!(is_timed_exercise(&scoring, "Front Lever - Full (sec)"));
        assert!(is_timed_exercise(&scoring, "Custom Hold (SEC)"));
        assert!(!is_timed_exercise(&scoring, "Push-ups"));
        assert!(!is_timed_exercise(&scoring, "Pistol Squat"));
    }

    #[test]
    fn test_wrapped_live_streak_repair_day_parity() {
        let scoring = ScoringConfig::default();
        let mut oliver = mk_athlete(2, "Oliver");
        oliver.current_streak = 0;
        oliver.best_streak = 15;
        oliver.daily_goals_met = 15;
        oliver.repairable_streak = 15;
        oliver.repair_expires_date = Some("2026-12-20".to_string());

        let logs = vec![mk_log(
            1,
            "2026-12-20",
            "2026-12-20T18:00:00Z",
            2,
            "quest",
            "Q",
            5000.0,
            "Standard",
            0.0,
            5000.0,
            0,
        )];
        let last_settled = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();

        let (_, bounded) = compute_wrapped_data(
            &[oliver.clone()],
            &logs,
            &[],
            &[],
            &[],
            &HashMap::new(),
            &[],
            &[],
            &scoring,
            "2026-12-01",
            "2026-12-20",
            "2026-12-20",
            last_settled,
            false,
        );
        assert_eq!(bounded[0].best_streak, 17);

        let (_, full) = compute_wrapped_data(
            &[oliver],
            &logs,
            &[],
            &[],
            &[],
            &HashMap::new(),
            &[],
            &[],
            &scoring,
            "2026-12-01",
            "2026-12-20",
            "2026-12-20",
            last_settled,
            true,
        );
        assert_eq!(full[0].best_streak, 17);
    }
}

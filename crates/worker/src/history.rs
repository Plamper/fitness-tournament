use crate::cron::{is_imported_watermark_json, SnapshotEntry};
use crate::db::{format_berlin_date, get_athlete_maxes, list_athletes};
use chrono::{Duration, NaiveDate};
use fitness_scoring::{compute_base_points, compute_personal_scalers, AthleteMaxes, ScoringConfig};
use serde::Deserialize;
use std::collections::{btree_map, BTreeMap, HashMap, HashSet};
use std::iter::Peekable;
use wasm_bindgen::JsValue;
use worker::{D1Database, Result};

#[derive(Debug, Clone, Deserialize)]
pub struct CompactHistLog {
    pub tournament_date: String,
    pub athlete_id: i64,
    pub entry_type: String,
    pub item_name: String,
    pub reps: f64,
    pub effective_reps: f64,
    #[serde(default)]
    pub is_retroactive: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MaxLogEvent {
    pub athlete_id: i64,
    pub exercise: String,
    pub max_reps: f64,
    pub logged_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HistoricalDaySummary {
    pub points: f64,
    pub goal_met: bool,
}

pub struct HistoricalScoreBundle {
    /// Total points per `(athlete_id, tournament_date)` scored using date-accurate maxes.
    pub points_by_athlete_date: HashMap<(i64, String), f64>,
    /// Win-eligible points (`is_retroactive == 0`) per `tournament_date -> athlete_id`
    /// for inferring pre-import daily winners without ever rewarding retroactive edits.
    pub win_eligible_by_date: HashMap<String, HashMap<i64, f64>>,
    /// Date-accurate points for each input log, indexed identically to the input `logs` slice.
    pub points_per_log: Vec<f64>,
}

fn score_single_log(
    log: &CompactHistLog,
    base_points: &HashMap<String, f64>,
    scalers: &HashMap<(i64, String), Option<f64>>,
) -> f64 {
    match log.entry_type.as_str() {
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
    }
}

fn apply_max_event(
    rolling_maxes: &mut [AthleteMaxes],
    idx_by_aid: &HashMap<i64, usize>,
    aid: i64,
    exercise: &str,
    val: Option<f64>,
) -> bool {
    let Some(&idx) = idx_by_aid.get(&aid) else {
        return false;
    };
    let prev = rolling_maxes[idx].maxes.get(exercise).copied().flatten();
    let changed = match (prev, val) {
        (None, None) => false,
        (Some(a), Some(b)) => (a - b).abs() > 1e-6,
        _ => true,
    };
    if changed {
        rolling_maxes[idx].maxes.insert(exercise.to_string(), val);
    }
    changed
}

type MaxChangeEntry = (i64, String, Option<f64>);
type MaxChangeIter = Peekable<btree_map::IntoIter<String, Vec<MaxChangeEntry>>>;

struct ReplayTimeline {
    baseline_iter: MaxChangeIter,
    event_iter: MaxChangeIter,
    rolling_maxes: Vec<AthleteMaxes>,
    idx_by_aid: HashMap<i64, usize>,
}

impl ReplayTimeline {
    fn advance_through(&mut self, date: &str) -> bool {
        let mut changed = false;
        while let Some((ev_date, _)) = self.baseline_iter.peek() {
            if ev_date.as_str() <= date {
                let (_, evs) = self.baseline_iter.next().unwrap();
                for (aid, ex, val) in evs {
                    changed |=
                        apply_max_event(&mut self.rolling_maxes, &self.idx_by_aid, aid, &ex, val);
                }
            } else {
                break;
            }
        }
        while let Some((ev_date, _)) = self.event_iter.peek() {
            if ev_date.as_str() <= date {
                let (_, evs) = self.event_iter.next().unwrap();
                for (aid, ex, val) in evs {
                    changed |=
                        apply_max_event(&mut self.rolling_maxes, &self.idx_by_aid, aid, &ex, val);
                }
            } else {
                break;
            }
        }
        changed
    }
}

fn prepare_replay_timeline(
    active_current_maxes: &[AthleteMaxes],
    all_current_maxes: &[AthleteMaxes],
    max_logs: &[MaxLogEvent],
    first_activity_by_aid: &HashMap<i64, String>,
) -> ReplayTimeline {
    // 1. Build chronological max_logs events by Berlin date, tracking first positive max and any log
    let mut first_positive: HashMap<(i64, &str), (String, f64)> = HashMap::new();
    let mut had_any_max_log: HashSet<(i64, &str)> = HashSet::new();
    let mut events_by_date: BTreeMap<String, Vec<(i64, String, Option<f64>)>> = BTreeMap::new();
    for ev in max_logs {
        let d = format_berlin_date(&ev.logged_at);
        had_any_max_log.insert((ev.athlete_id, ev.exercise.as_str()));
        if ev.max_reps > 0.0 && ev.max_reps.is_finite() {
            first_positive
                .entry((ev.athlete_id, ev.exercise.as_str()))
                .or_insert_with(|| (d.clone(), ev.max_reps));
            events_by_date.entry(d).or_default().push((
                ev.athlete_id,
                ev.exercise.clone(),
                Some(ev.max_reps),
            ));
        } else {
            events_by_date
                .entry(d)
                .or_default()
                .push((ev.athlete_id, ev.exercise.clone(), None));
        }
    }

    // 2. Inject Strategy C pre-first-max_logs baselines gated on first_activity_by_aid
    let mut baseline_events_by_date: BTreeMap<String, Vec<(i64, String, Option<f64>)>> =
        BTreeMap::new();
    for ((aid, ex), (d0, v0)) in &first_positive {
        if let Some(fa) = first_activity_by_aid.get(aid) {
            if fa.as_str() < d0.as_str() {
                baseline_events_by_date
                    .entry(fa.clone())
                    .or_default()
                    .push((*aid, (*ex).to_string(), Some(*v0)));
            }
        }
    }
    for am in all_current_maxes {
        let Some(fa) = first_activity_by_aid.get(&am.athlete_id) else {
            continue;
        };
        for (ex, val_opt) in &am.maxes {
            let Some(val) = val_opt else {
                continue;
            };
            if *val > 0.0
                && val.is_finite()
                && !had_any_max_log.contains(&(am.athlete_id, ex.as_str()))
            {
                baseline_events_by_date
                    .entry(fa.clone())
                    .or_default()
                    .push((am.athlete_id, ex.clone(), Some(*val)));
            }
        }
    }

    // 3. Initialize rolling maxes over the union of athlete IDs with empty maxes
    let mut rolling_maxes: Vec<AthleteMaxes> = Vec::new();
    let mut idx_by_aid: HashMap<i64, usize> = HashMap::new();
    for (aid, name) in all_current_maxes
        .iter()
        .chain(active_current_maxes.iter())
        .map(|am| (am.athlete_id, am.display_name.as_str()))
        .chain(max_logs.iter().map(|ev| (ev.athlete_id, "")))
    {
        if let std::collections::hash_map::Entry::Vacant(e) = idx_by_aid.entry(aid) {
            e.insert(rolling_maxes.len());
            rolling_maxes.push(AthleteMaxes {
                athlete_id: aid,
                display_name: name.to_string(),
                maxes: HashMap::new(),
            });
        }
    }

    ReplayTimeline {
        baseline_iter: baseline_events_by_date.into_iter().peekable(),
        event_iter: events_by_date.into_iter().peekable(),
        rolling_maxes,
        idx_by_aid,
    }
}

/// Return the date-accurate `AthleteMaxes` slice for `date`.
/// On `today_ymd` (or future dates), returns `active_current_maxes` unchanged.
pub fn maxes_for_date(
    date: &str,
    today_ymd: &str,
    active_current_maxes: &[AthleteMaxes],
    all_current_maxes: &[AthleteMaxes],
    max_logs: &[MaxLogEvent],
    first_activity_by_aid: &HashMap<i64, String>,
) -> Vec<AthleteMaxes> {
    if date >= today_ymd {
        return active_current_maxes.to_vec();
    }
    let mut timeline = prepare_replay_timeline(
        active_current_maxes,
        all_current_maxes,
        max_logs,
        first_activity_by_aid,
    );
    timeline.advance_through(date);
    timeline.rolling_maxes
}

/// Load date-accurate `AthleteMaxes` from D1, fast-pathing to active current maxes on `today_ymd`.
pub async fn load_maxes_for_date(
    db: &D1Database,
    date: &str,
    today_ymd: &str,
    scoring: &ScoringConfig,
) -> Result<Vec<AthleteMaxes>> {
    if date >= today_ymd {
        let active_athletes = list_athletes(db, true).await?;
        return get_athlete_maxes(db, &active_athletes, scoring).await;
    }
    let all_athletes = list_athletes(db, false).await?;
    let active_ids: HashSet<i64> = all_athletes
        .iter()
        .filter(|a| a.is_active == 1)
        .map(|a| a.id)
        .collect();
    let all_maxes = get_athlete_maxes(db, &all_athletes, scoring).await?;
    let active_maxes: Vec<AthleteMaxes> = all_maxes
        .iter()
        .filter(|m| active_ids.contains(&m.athlete_id))
        .cloned()
        .collect();
    let max_logs = load_all_max_logs(db).await?;
    let first_activity_by_aid = load_first_activity_dates(db).await?;
    Ok(maxes_for_date(
        date,
        today_ymd,
        &active_maxes,
        &all_maxes,
        &max_logs,
        &first_activity_by_aid,
    ))
}

/// Parse a `daily_rollovers.scores_snapshot_json` payload only when midnight streak rollover
/// has completed (`streak_processed_at.is_some()`) and it is not a pre-import watermark.
pub fn parse_settled_snapshot_scores(
    streak_processed_at: Option<&str>,
    snapshot_json: &str,
) -> Option<Vec<SnapshotEntry>> {
    streak_processed_at?;
    if is_imported_watermark_json(snapshot_json) {
        return None;
    }
    serde_json::from_str::<Vec<SnapshotEntry>>(snapshot_json).ok()
}

pub async fn load_settled_day_snapshot(
    db: &D1Database,
    date: &str,
) -> Result<Option<Vec<SnapshotEntry>>> {
    #[derive(Deserialize)]
    struct Row {
        scores_snapshot_json: String,
        streak_processed_at: Option<String>,
    }
    let row = db
        .prepare(
            "SELECT scores_snapshot_json, streak_processed_at \
             FROM daily_rollovers WHERE tournament_date = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_str(date)])?
        .all()
        .await?
        .results::<Row>()?
        .into_iter()
        .next();
    Ok(row.and_then(|r| {
        parse_settled_snapshot_scores(r.streak_processed_at.as_deref(), &r.scores_snapshot_json)
    }))
}

/// Score historical logs chronologically by replaying `max_logs` day by day so pre-import
/// workouts are evaluated against the maxes active on the date they were performed.
/// Logs on `today_ymd` are always scored with `active_current_maxes`.
pub fn score_logs_with_historical_maxes(
    logs: &[CompactHistLog],
    active_current_maxes: &[AthleteMaxes],
    all_current_maxes: &[AthleteMaxes],
    max_logs: &[MaxLogEvent],
    first_activity_by_aid: &HashMap<i64, String>,
    scoring: &ScoringConfig,
    today_ymd: &str,
) -> HistoricalScoreBundle {
    // Group logs by tournament_date in ascending order, keeping original index
    let mut logs_by_date: BTreeMap<&str, Vec<(usize, &CompactHistLog)>> = BTreeMap::new();
    for (idx, log) in logs.iter().enumerate() {
        logs_by_date
            .entry(log.tournament_date.as_str())
            .or_default()
            .push((idx, log));
    }

    let mut timeline = prepare_replay_timeline(
        active_current_maxes,
        all_current_maxes,
        max_logs,
        first_activity_by_aid,
    );

    let current_bp = compute_base_points(scoring, active_current_maxes);
    let current_sc = compute_personal_scalers(scoring, active_current_maxes);

    let mut hist_bp = compute_base_points(scoring, &timeline.rolling_maxes);
    let mut hist_sc = compute_personal_scalers(scoring, &timeline.rolling_maxes);

    let mut points_by_athlete_date: HashMap<(i64, String), f64> = HashMap::new();
    let mut win_eligible_by_date: HashMap<String, HashMap<i64, f64>> = HashMap::new();
    let mut points_per_log: Vec<f64> = vec![0.0; logs.len()];

    for (date, day_logs) in logs_by_date {
        let (bp_ref, sc_ref) = if date >= today_ymd {
            (&current_bp, &current_sc)
        } else {
            if timeline.advance_through(date) {
                hist_bp = compute_base_points(scoring, &timeline.rolling_maxes);
                hist_sc = compute_personal_scalers(scoring, &timeline.rolling_maxes);
            }
            (&hist_bp, &hist_sc)
        };

        for (idx, log) in day_logs {
            let pts = score_single_log(log, bp_ref, sc_ref);
            if pts > 0.0 {
                points_per_log[idx] = pts;
                *points_by_athlete_date
                    .entry((log.athlete_id, log.tournament_date.clone()))
                    .or_insert(0.0) += pts;
                if log.is_retroactive == 0 {
                    *win_eligible_by_date
                        .entry(log.tournament_date.clone())
                        .or_default()
                        .entry(log.athlete_id)
                        .or_insert(0.0) += pts;
                }
            }
        }
    }

    HistoricalScoreBundle {
        points_by_athlete_date,
        win_eligible_by_date,
        points_per_log,
    }
}

/// Build authoritative per-athlete per-day summaries by combining historical-max-scored logs
/// with frozen `daily_rollovers.scores_snapshot_json` entries for post-cutover settled dates.
pub fn merge_rollover_snapshots(
    points_by_athlete_date: &HashMap<(i64, String), f64>,
    settled_snapshots: &[(String, String)], // (tournament_date, scores_snapshot_json)
    daily_goal: f64,
) -> HashMap<i64, HashMap<String, HistoricalDaySummary>> {
    let mut by_aid: HashMap<i64, HashMap<String, HistoricalDaySummary>> = HashMap::new();
    for ((aid, date), &pts) in points_by_athlete_date {
        by_aid.entry(*aid).or_default().insert(
            date.clone(),
            HistoricalDaySummary {
                points: pts,
                goal_met: pts >= daily_goal,
            },
        );
    }

    for (date, snapshot_json) in settled_snapshots {
        let Some(entries) = parse_settled_snapshot_scores(Some("settled"), snapshot_json) else {
            continue;
        };
        for e in entries {
            by_aid.entry(e.athlete_id).or_default().insert(
                date.clone(),
                HistoricalDaySummary {
                    points: e.points,
                    goal_met: e.goal_met,
                },
            );
        }
    }

    by_aid
}

/// For an athlete with settled `current_streak > 0` ending on `last_settled_date`, return every
/// calendar date inside `[last_settled_date - (current_streak - 1) .. last_settled_date]` whose
/// logged/snapshot status is NOT already `goal_met`. These are rendered as "Streak adjusted" on
/// the heatmap and 14-day ribbon (bridging pre-import Sheets edits and direct admin streak edits).
pub fn compute_active_streak_adjusted_dates(
    current_streak: i64,
    last_settled_date: NaiveDate,
    day_summaries: Option<&HashMap<String, HistoricalDaySummary>>,
) -> HashSet<String> {
    let mut adjusted = HashSet::new();
    if current_streak <= 0 {
        return adjusted;
    }
    for offset in 0..current_streak {
        let d = (last_settled_date - Duration::days(offset))
            .format("%Y-%m-%d")
            .to_string();
        let met = day_summaries
            .and_then(|m| m.get(&d))
            .map(|s| s.goal_met)
            .unwrap_or(false);
        if !met {
            adjusted.insert(d);
        }
    }
    adjusted
}

/// Compute longest consecutive goal-met run across `day_summaries` + `adjusted_dates`,
/// floored by `floor_streak` (e.g. `live_streak`).
pub fn compute_best_streak(
    day_summaries: Option<&HashMap<String, HistoricalDaySummary>>,
    adjusted_dates: &HashSet<String>,
    floor_streak: i64,
) -> i64 {
    let mut met_dates: HashSet<NaiveDate> = HashSet::new();
    if let Some(map) = day_summaries {
        for (d, s) in map {
            if s.goal_met {
                if let Ok(nd) = NaiveDate::parse_from_str(d, "%Y-%m-%d") {
                    met_dates.insert(nd);
                }
            }
        }
    }
    for d in adjusted_dates {
        if let Ok(nd) = NaiveDate::parse_from_str(d, "%Y-%m-%d") {
            met_dates.insert(nd);
        }
    }

    let mut sorted: Vec<NaiveDate> = met_dates.into_iter().collect();
    sorted.sort_unstable();

    let mut best = 0i64;
    let mut run = 0i64;
    let mut prev: Option<NaiveDate> = None;
    for d in sorted {
        if prev.map(|p| (d - p).num_days() == 1).unwrap_or(false) {
            run += 1;
        } else {
            run = 1;
        }
        if run > best {
            best = run;
        }
        prev = Some(d);
    }
    best.max(floor_streak)
}

pub async fn load_all_max_logs(db: &D1Database) -> Result<Vec<MaxLogEvent>> {
    db.prepare(
        "SELECT athlete_id, exercise, max_reps, logged_at \
         FROM max_logs ORDER BY logged_at ASC, id ASC",
    )
    .all()
    .await?
    .results::<MaxLogEvent>()
}

pub async fn load_first_activity_dates(db: &D1Database) -> Result<HashMap<i64, String>> {
    #[derive(Deserialize)]
    struct FirstActivityRow {
        athlete_id: i64,
        d: Option<String>,
    }
    let rows = db
        .prepare(
            "SELECT a.id AS athlete_id, \
         (SELECT MIN(l.tournament_date) FROM activity_logs l \
          WHERE l.athlete_id = a.id AND l.deleted_at IS NULL) AS d \
         FROM athletes a",
        )
        .all()
        .await?
        .results::<FirstActivityRow>()?;

    Ok(rows
        .into_iter()
        .filter_map(|r| r.d.map(|d| (r.athlete_id, d)))
        .collect())
}

pub async fn load_last_settled_date(
    db: &D1Database,
    today_date: NaiveDate,
    today_str: &str,
) -> Result<NaiveDate> {
    #[derive(Deserialize)]
    struct MaxDateRow {
        d: Option<String>,
    }
    let row = db
        .prepare(
            "SELECT MAX(tournament_date) AS d FROM daily_rollovers \
             WHERE streak_processed_at IS NOT NULL AND tournament_date < ?1",
        )
        .bind(&[JsValue::from_str(today_str)])?
        .all()
        .await?
        .results::<MaxDateRow>()?
        .into_iter()
        .next();

    let parsed = row
        .and_then(|r| r.d)
        .and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok());
    Ok(parsed.unwrap_or_else(|| today_date - Duration::days(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_current_maxes() -> Vec<AthleteMaxes> {
        vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([
                    ("Push-ups".to_string(), Some(60.0)),
                    ("Dips".to_string(), Some(30.0)),
                ]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Felix".to_string(),
                maxes: HashMap::from([
                    ("Push-ups".to_string(), Some(60.0)),
                    ("Dips".to_string(), Some(30.0)),
                ]),
            },
        ]
    }

    #[test]
    fn test_historical_max_replay_restores_past_goal_and_excludes_retro_wins() {
        let scoring = ScoringConfig::default();
        let current_maxes = sample_current_maxes();
        // Felix's Dips max was 15 in Aug (scaler = 30/15 = 2.0 -> 30 eff reps * 9.5 * 2 = 570 pts),
        // then increased to 30 in Nov (scaler = 1.0 -> 30 eff reps * 9.5 * 1 = 285 pts).
        let max_logs = vec![
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 15.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-11-01T10:00:00Z".to_string(),
            },
        ];
        let logs = vec![
            CompactHistLog {
                tournament_date: "2026-08-15".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 30.0,
                effective_reps: 30.0,
                is_retroactive: 0,
            },
            // Retroactive quest on 2026-08-15 adds to total points but NOT win-eligible points
            CompactHistLog {
                tournament_date: "2026-08-15".to_string(),
                athlete_id: 1,
                entry_type: "quest".to_string(),
                item_name: "Backfilled".to_string(),
                reps: 1000.0,
                effective_reps: 1000.0,
                is_retroactive: 1,
            },
        ];

        let first_activity =
            HashMap::from([(1, "2026-08-01".to_string()), (2, "2026-08-01".to_string())]);
        let bundle = score_logs_with_historical_maxes(
            &logs,
            &current_maxes,
            &current_maxes,
            &max_logs,
            &first_activity,
            &scoring,
            "2026-12-17",
        );

        let felix_aug = bundle
            .points_by_athlete_date
            .get(&(2, "2026-08-15".to_string()))
            .copied()
            .unwrap_or(0.0);
        // 30 * 9.5 * (30/15) = 570.0 >= 500!
        assert!((felix_aug - 570.0).abs() < 1e-6);

        let seb_aug_total = bundle
            .points_by_athlete_date
            .get(&(1, "2026-08-15".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!((seb_aug_total - 1000.0).abs() < 1e-6);

        // Seb's retroactive 1000 pts must NOT appear in win_eligible_by_date!
        let aug_win_map = bundle.win_eligible_by_date.get("2026-08-15").unwrap();
        assert!(!aug_win_map.contains_key(&1));
        assert!((aug_win_map[&2] - 570.0).abs() < 1e-6);
    }

    #[test]
    fn test_streak_adjusted_dates_and_best_streak_bridge_gaps() {
        let last_settled = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let day_summaries = HashMap::from([
            (
                "2026-12-13".to_string(),
                HistoricalDaySummary {
                    points: 520.0,
                    goal_met: true,
                },
            ),
            (
                "2026-12-14".to_string(),
                HistoricalDaySummary {
                    points: 510.0,
                    goal_met: true,
                },
            ),
            // 2026-12-15 had only 350 pts (unlogged/forgiven gap inside 4-day streak!)
            (
                "2026-12-15".to_string(),
                HistoricalDaySummary {
                    points: 350.0,
                    goal_met: false,
                },
            ),
            (
                "2026-12-16".to_string(),
                HistoricalDaySummary {
                    points: 600.0,
                    goal_met: true,
                },
            ),
        ]);

        let adjusted = compute_active_streak_adjusted_dates(4, last_settled, Some(&day_summaries));
        assert_eq!(adjusted, HashSet::from(["2026-12-15".to_string()]));

        let best = compute_best_streak(Some(&day_summaries), &adjusted, 4);
        assert_eq!(best, 4);
    }

    #[test]
    fn test_merge_rollover_snapshots_overrides_rescored_and_ignores_watermark() {
        let base_pts = HashMap::from([
            ((1, "2026-12-15".to_string()), 400.0),
            ((1, "2026-12-16".to_string()), 480.0),
        ]);
        let snapshots = vec![
            ("2026-12-15".to_string(), r#"{"imported": true}"#.to_string()),
            (
                "2026-12-16".to_string(),
                r#"[{"athlete_id":1,"display_name":"Seb","points":540.0,"goal_met":true,"winner":false}]"#
                    .to_string(),
            ),
        ];

        let merged = merge_rollover_snapshots(&base_pts, &snapshots, 500.0);
        let seb = &merged[&1];
        // Imported watermark did not overwrite Dec 15
        assert!(!seb["2026-12-15"].goal_met);
        assert!((seb["2026-12-15"].points - 400.0).abs() < 1e-6);
        // Real rollover snapshot overrode Dec 16 (540 pts, goal_met = true)
        assert!(seb["2026-12-16"].goal_met);
        assert!((seb["2026-12-16"].points - 540.0).abs() < 1e-6);
    }

    #[test]
    fn test_inactive_athlete_max_logs_preserved_in_history_not_today() {
        let scoring = ScoringConfig::default();
        let active_current_maxes = vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Felix".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
        ];
        let mut all_current_maxes = active_current_maxes.clone();
        all_current_maxes.push(AthleteMaxes {
            athlete_id: 4,
            display_name: "Inactive".to_string(),
            maxes: HashMap::from([("Dips".to_string(), Some(40.0))]),
        });
        let max_logs = vec![
            MaxLogEvent {
                athlete_id: 1,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 15.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 4,
                exercise: "Dips".to_string(),
                max_reps: 40.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-11-01T10:00:00Z".to_string(),
            },
        ];
        let first_activity = HashMap::from([
            (1, "2026-08-01".to_string()),
            (2, "2026-08-01".to_string()),
            (4, "2026-08-01".to_string()),
        ]);
        let logs = vec![
            CompactHistLog {
                tournament_date: "2026-08-15".to_string(),
                athlete_id: 4,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
            CompactHistLog {
                tournament_date: "2026-08-15".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 20.0,
                effective_reps: 20.0,
                is_retroactive: 0,
            },
            CompactHistLog {
                tournament_date: "2026-12-18".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 20.0,
                effective_reps: 20.0,
                is_retroactive: 0,
            },
        ];

        let bundle = score_logs_with_historical_maxes(
            &logs,
            &active_current_maxes,
            &all_current_maxes,
            &max_logs,
            &first_activity,
            &scoring,
            "2026-12-18",
        );

        let inactive_aug = bundle
            .points_by_athlete_date
            .get(&(4, "2026-08-15".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            (inactive_aug - 95.0).abs() < 1e-6,
            "inactive athlete should score 95.0 on 2026-08-15, got {inactive_aug}"
        );

        let felix_aug = bundle
            .points_by_athlete_date
            .get(&(2, "2026-08-15".to_string()))
            .copied()
            .unwrap_or(0.0);
        let expected_felix_aug = 20.0 * 9.5 * (40.0 / 15.0);
        assert!(
            (felix_aug - expected_felix_aug).abs() < 1e-6,
            "expected historical group_max=40.0 ({expected_felix_aug}), got {felix_aug}"
        );

        let felix_today = bundle
            .points_by_athlete_date
            .get(&(2, "2026-12-18".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            (felix_today - 190.0).abs() < 1e-6,
            "today should use active_current_maxes group_max=30.0 (190.0), got {felix_today}"
        );
    }

    #[test]
    fn test_cleared_max_sentinel_zero_clears_historical_scaler() {
        let scoring = ScoringConfig::default();
        let current_maxes = vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(10.0))]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Felix".to_string(),
                maxes: HashMap::from([("Dips".to_string(), None)]),
            },
        ];
        let max_logs = vec![
            MaxLogEvent {
                athlete_id: 1,
                exercise: "Dips".to_string(),
                max_reps: 10.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 20.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 0.0,
                logged_at: "2026-11-15T10:00:00Z".to_string(),
            },
        ];
        let first_activity =
            HashMap::from([(1, "2026-08-01".to_string()), (2, "2026-08-01".to_string())]);
        let logs = vec![
            CompactHistLog {
                tournament_date: "2026-08-15".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
            CompactHistLog {
                tournament_date: "2026-11-20".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
            CompactHistLog {
                tournament_date: "2026-11-20".to_string(),
                athlete_id: 1,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
        ];

        let bundle = score_logs_with_historical_maxes(
            &logs,
            &current_maxes,
            &current_maxes,
            &max_logs,
            &first_activity,
            &scoring,
            "2026-12-18",
        );

        let felix_aug = bundle
            .points_by_athlete_date
            .get(&(2, "2026-08-15".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!((felix_aug - 95.0).abs() < 1e-6);

        let felix_nov = bundle
            .points_by_athlete_date
            .get(&(2, "2026-11-20".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            felix_nov.abs() < 1e-6,
            "cleared max must score 0.0 on 2026-11-20, got {felix_nov}"
        );

        let seb_nov = bundle
            .points_by_athlete_date
            .get(&(1, "2026-11-20".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            (seb_nov - 95.0).abs() < 1e-6,
            "cleared max must not raise group_max on 2026-11-20 (expected 95.0, got {seb_nov})"
        );
    }

    #[test]
    fn test_late_joiner_does_not_contaminate_earlier_group_max() {
        let scoring = ScoringConfig::default();
        let current_maxes = vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Felix".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
            AthleteMaxes {
                athlete_id: 3,
                display_name: "LateJoiner".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(50.0))]),
            },
            AthleteMaxes {
                athlete_id: 5,
                display_name: "ZeroLog".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(45.0))]),
            },
        ];
        let max_logs = vec![
            MaxLogEvent {
                athlete_id: 1,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 3,
                exercise: "Dips".to_string(),
                max_reps: 50.0,
                logged_at: "2026-12-12T10:00:00Z".to_string(),
            },
        ];
        let first_activity = HashMap::from([
            (1, "2026-08-01".to_string()),
            (2, "2026-08-01".to_string()),
            (3, "2026-12-12".to_string()),
        ]);
        let logs = vec![
            CompactHistLog {
                tournament_date: "2026-08-15".to_string(),
                athlete_id: 1,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
            CompactHistLog {
                tournament_date: "2026-12-13".to_string(),
                athlete_id: 1,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
        ];

        let bundle = score_logs_with_historical_maxes(
            &logs,
            &current_maxes,
            &current_maxes,
            &max_logs,
            &first_activity,
            &scoring,
            "2026-12-18",
        );

        let seb_aug = bundle
            .points_by_athlete_date
            .get(&(1, "2026-08-15".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            (seb_aug - 95.0).abs() < 1e-6,
            "late joiner / zero-log athlete must not raise group_max above 30.0 on 2026-08-15 (got {seb_aug})"
        );

        let seb_dec = bundle
            .points_by_athlete_date
            .get(&(1, "2026-12-13".to_string()))
            .copied()
            .unwrap_or(0.0);
        let expected_dec = 10.0 * 9.5 * (50.0 / 30.0);
        assert!(
            (seb_dec - expected_dec).abs() < 1e-6,
            "late joiner 50.0 should apply on 2026-12-13 ({expected_dec}), got {seb_dec}"
        );
    }

    #[test]
    fn test_day1_athlete_before_first_max_log_keeps_earliest_baseline() {
        let scoring = ScoringConfig::default();
        let current_maxes = vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Felix".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
        ];
        let max_logs = vec![
            MaxLogEvent {
                athlete_id: 1,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 15.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-11-01T10:00:00Z".to_string(),
            },
        ];
        let first_activity =
            HashMap::from([(1, "2026-08-01".to_string()), (2, "2026-07-20".to_string())]);
        let logs = vec![
            CompactHistLog {
                tournament_date: "2026-07-25".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
            CompactHistLog {
                tournament_date: "2026-08-15".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
            CompactHistLog {
                tournament_date: "2026-11-10".to_string(),
                athlete_id: 2,
                entry_type: "exercise".to_string(),
                item_name: "Dips".to_string(),
                reps: 10.0,
                effective_reps: 10.0,
                is_retroactive: 0,
            },
        ];

        let bundle = score_logs_with_historical_maxes(
            &logs,
            &current_maxes,
            &current_maxes,
            &max_logs,
            &first_activity,
            &scoring,
            "2026-12-18",
        );

        let jul = bundle
            .points_by_athlete_date
            .get(&(2, "2026-07-25".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            (jul - 95.0).abs() < 1e-6,
            "2026-07-25 should use Felix's baseline 15.0 without Seb's later 30.0 (95.0), got {jul}"
        );

        let aug = bundle
            .points_by_athlete_date
            .get(&(2, "2026-08-15".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            (aug - 190.0).abs() < 1e-6,
            "2026-08-15 should use Felix's 15.0 vs Seb's 30.0 (190.0), got {aug}"
        );

        let nov = bundle
            .points_by_athlete_date
            .get(&(2, "2026-11-10".to_string()))
            .copied()
            .unwrap_or(0.0);
        assert!(
            (nov - 95.0).abs() < 1e-6,
            "2026-11-10 should use Felix's PR 30.0 (95.0), got {nov}"
        );
    }

    #[test]
    fn test_maxes_for_date_returns_historical_snapshot_and_today_active_only() {
        let active_current_maxes = vec![
            AthleteMaxes {
                athlete_id: 1,
                display_name: "Seb".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
            AthleteMaxes {
                athlete_id: 2,
                display_name: "Felix".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(30.0))]),
            },
            AthleteMaxes {
                athlete_id: 3,
                display_name: "NewJoiner".to_string(),
                maxes: HashMap::from([("Dips".to_string(), Some(50.0))]),
            },
        ];
        let mut all_current_maxes = active_current_maxes.clone();
        all_current_maxes.push(AthleteMaxes {
            athlete_id: 4,
            display_name: "Retired".to_string(),
            maxes: HashMap::from([("Dips".to_string(), Some(40.0))]),
        });
        let max_logs = vec![
            MaxLogEvent {
                athlete_id: 1,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 15.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 4,
                exercise: "Dips".to_string(),
                max_reps: 40.0,
                logged_at: "2026-08-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 2,
                exercise: "Dips".to_string(),
                max_reps: 30.0,
                logged_at: "2026-11-01T10:00:00Z".to_string(),
            },
            MaxLogEvent {
                athlete_id: 3,
                exercise: "Dips".to_string(),
                max_reps: 50.0,
                logged_at: "2026-12-12T10:00:00Z".to_string(),
            },
        ];
        let first_activity = HashMap::from([
            (1, "2026-08-01".to_string()),
            (2, "2026-08-01".to_string()),
            (4, "2026-08-01".to_string()),
            (3, "2026-12-12".to_string()),
        ]);
        let dips_of = |maxes: &[AthleteMaxes], aid: i64| -> Option<f64> {
            maxes
                .iter()
                .find(|m| m.athlete_id == aid)
                .and_then(|m| m.maxes.get("Dips").copied().flatten())
        };

        let aug = maxes_for_date(
            "2026-08-15",
            "2026-12-18",
            &active_current_maxes,
            &all_current_maxes,
            &max_logs,
            &first_activity,
        );
        assert_eq!(dips_of(&aug, 2), Some(15.0));
        assert_eq!(dips_of(&aug, 4), Some(40.0));
        assert_eq!(dips_of(&aug, 3), None);

        let dec14 = maxes_for_date(
            "2026-12-14",
            "2026-12-18",
            &active_current_maxes,
            &all_current_maxes,
            &max_logs,
            &first_activity,
        );
        assert_eq!(dips_of(&dec14, 2), Some(30.0));
        assert_eq!(dips_of(&dec14, 3), Some(50.0));

        let today = maxes_for_date(
            "2026-12-18",
            "2026-12-18",
            &active_current_maxes,
            &all_current_maxes,
            &max_logs,
            &first_activity,
        );
        assert_eq!(today.len(), active_current_maxes.len());
        assert!(today.iter().all(|m| m.athlete_id != 4));
        assert_eq!(dips_of(&today, 2), Some(30.0));
        assert_eq!(dips_of(&today, 3), Some(50.0));
    }
}

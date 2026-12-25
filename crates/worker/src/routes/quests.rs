use crate::auth::AuthUser;
use crate::cron::reconcile_settled_day_streaks;
use crate::db::{
    berlin_date_to_retroactive_utc_iso, compute_day_points_by_athlete, date_to_excel_serial,
    fmt_num, fmt_rounded, get_athlete_maxes, get_logs_for_date, list_athletes,
    load_nav_daily_status, load_scoring_config, now_utc_iso, today_berlin, AthleteRow, QuestRow,
};
use crate::history::load_maxes_for_date;
use crate::push::{load_vapid_config, maybe_enqueue_overtake_pushes};
use crate::routes::dashboard::{resolve_target_athlete, resolve_target_date};
use crate::routes::{
    render_daily_status_oob, render_error, render_html, render_html_with_oob, NavContext,
};
use askama::Template;
use fitness_scoring::{
    compute_challenge_day_points, compute_emom_preview, exercise_categories,
    is_valid_emom_percentage, select_daily_variable_quests, AthleteMaxes, MovementCategory,
    ScoringConfig, VariableQuestRef, EMOM_MAX_ROUNDS, EMOM_PERCENTAGES,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use wasm_bindgen::JsValue;
use worker::{D1Database, Env, Request, Response, Result};

#[derive(Debug, Clone)]
pub struct PplProgress {
    pub push: usize,
    pub pull: usize,
    pub legs: usize,
}

#[derive(Debug, Clone)]
pub struct QuestCardView {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub points: i64,
    pub guide_url: Option<String>,
    pub repeatable: bool,
    pub completed_today_badges: Vec<String>,
    pub can_claim: bool,
    pub already_claimed_by_me: bool,
    pub ppl_progress: Option<PplProgress>,
    pub undo_log_id: Option<i64>,
    pub flash_msg: Option<String>,
    pub flash_kind: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ChallengeRow {
    id: i64,
    slug: String,
    name: String,
    description: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ChallengeProgressRow {
    athlete_id: i64,
    current_day: i64,
    last_logged_date: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChallengeParticipantView {
    pub athlete_id: i64,
    pub display_name: String,
    pub current_day: i64,
    pub next_day: i64,
    pub next_points_fmt: String,
    pub logged_today: bool,
}

#[derive(Debug, Clone)]
pub struct ChallengeView {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub participants: Vec<ChallengeParticipantView>,
    pub can_log_today: bool,
    pub undo_athlete_id: Option<i64>,
    pub my_next_day: i64,
    pub my_next_points_fmt: String,
    pub flash_msg: Option<String>,
    pub flash_kind: String,
}

#[derive(Debug, Clone, Deserialize)]
struct EmomLogDbRow {
    id: i64,
    athlete_id: i64,
    tournament_date: String,
    logged_at: String,
    exercise: String,
    pct: u32,
    target_reps: u32,
    rounds: u32,
    total_points: f64,
}

#[derive(Debug, Clone)]
pub struct EmomRecordAthleteOption {
    pub id: i64,
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub struct EmomRecordView {
    pub rank: usize,
    pub athlete_id: i64,
    pub athlete_name: String,
    pub is_me: bool,
    pub exercise: String,
    pub pct: u32,
    pub target_reps: u32,
    pub rounds: u32,
    pub is_hang: bool,
    pub total_points_fmt: String,
    pub effort_bar_pct: f64,
    pub date_short: String,
}

#[derive(Debug, Clone)]
pub struct EmomPreviewView {
    pub has_preview: bool,
    pub target_reps: u32,
    pub unit_label: &'static str,
    pub is_hang: bool,
    pub pct: u32,
    pub scaled_max_fmt: String,
    pub rounds: u32,
    pub total_reps: u32,
    pub total_points_fmt: String,
    pub pts_per_round_fmt: String,
    pub high_rep_bonus: bool,
    pub is_new_pr: bool,
    pub current_best_fmt: Option<String>,
    pub missing_msg: String,
}

#[derive(Debug, Clone)]
pub struct EmomBoxView {
    pub default_athlete_id: i64,
    pub my_athlete_id: Option<i64>,
    pub target_date: String,
    pub core_exercises: Vec<String>,
    pub variation_exercises: Vec<String>,
    pub percentages: &'static [u32],
    pub selected_exercise: String,
    pub selected_pct: u32,
    pub selected_rounds: u32,
    pub preview: EmomPreviewView,
    pub can_undo: bool,
    pub records: Vec<EmomRecordView>,
    pub record_athletes: Vec<EmomRecordAthleteOption>,
    pub record_exercises: Vec<String>,
    pub flash_msg: Option<String>,
    pub flash_kind: String,
}

#[derive(Template)]
#[template(path = "quests.html")]
struct QuestsTemplate {
    nav: NavContext,
    today: String,
    target_date: String,
    is_retroactive_date: bool,
    fixed_quests: Vec<QuestCardView>,
    variable_quests: Vec<QuestCardView>,
    random_done: usize,
    random_total: usize,
    fixed_done: usize,
    fixed_total: usize,
    challenge: Option<ChallengeView>,
    emom: EmomBoxView,
    athletes: Vec<AthleteRow>,
    default_athlete_id: i64,
    can_select_any_athlete: bool,
}

#[derive(Template)]
#[template(path = "partials/quest_card.html")]
struct QuestCardPartial {
    q: QuestCardView,
    default_athlete_id: i64,
    target_date: String,
}

#[derive(Template)]
#[template(path = "partials/challenge_box.html")]
struct ChallengeBoxPartial {
    c: ChallengeView,
    default_athlete_id: i64,
}

#[derive(Template)]
#[template(path = "partials/emom_preview.html")]
struct EmomPreviewPartial {
    preview: EmomPreviewView,
}

#[derive(Template)]
#[template(path = "partials/emom_box.html")]
struct EmomBoxPartial {
    emom: EmomBoxView,
}

fn build_quest_card(
    q: &QuestRow,
    completions_by_quest: &HashMap<String, Vec<String>>,
    my_name: Option<&str>,
    my_ppl: Option<&PplProgress>,
    undo_log_id: Option<i64>,
    flash_msg: Option<String>,
    flash_kind: &str,
) -> QuestCardView {
    let entries = completions_by_quest.get(&q.name);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut already_claimed_by_me = false;
    if let Some(names) = entries {
        for n in names {
            *counts.entry(n.clone()).or_insert(0) += 1;
            if Some(n.as_str()) == my_name {
                already_claimed_by_me = true;
            }
        }
    }

    let completed_today_badges: Vec<String> = counts
        .into_iter()
        .map(|(n, c)| if c > 1 { format!("{n} {c}×") } else { n })
        .collect();

    let repeatable = q.repeatable == 1;
    let can_claim = repeatable || !already_claimed_by_me;
    let ppl_progress = if q.name == "Full Body Athlete" {
        my_ppl.cloned()
    } else {
        None
    };

    QuestCardView {
        id: q.id,
        name: q.name.clone(),
        description: q.description.clone(),
        points: q.points,
        guide_url: q.guide_url.clone().filter(|u| !u.is_empty()),
        repeatable,
        completed_today_badges,
        can_claim,
        already_claimed_by_me,
        ppl_progress,
        undo_log_id,
        flash_msg,
        flash_kind: flash_kind.to_string(),
    }
}

async fn load_completions_and_ppl(
    db: &D1Database,
    today: &str,
    athletes: &[AthleteRow],
    my_athlete_id: Option<i64>,
    scoring: &ScoringConfig,
) -> Result<(
    HashMap<String, Vec<String>>,
    Option<PplProgress>,
    HashMap<String, i64>,
)> {
    let name_by_id: HashMap<i64, &str> = athletes
        .iter()
        .map(|a| (a.id, a.display_name.as_str()))
        .collect();
    let logs = get_logs_for_date(db, today).await?;
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let mut my_latest_log_by_quest: HashMap<String, i64> = HashMap::new();
    let mut push = 0usize;
    let mut pull = 0usize;
    let mut legs = 0usize;

    for log in logs {
        if log.entry_type == "quest" {
            if Some(log.athlete_id) == my_athlete_id {
                let entry = my_latest_log_by_quest
                    .entry(log.item_name.clone())
                    .or_insert(log.id);
                if log.id > *entry {
                    *entry = log.id;
                }
            }
            if let Some(aname) = name_by_id.get(&log.athlete_id) {
                map.entry(log.item_name)
                    .or_default()
                    .push((*aname).to_string());
            }
        } else if log.entry_type == "exercise" && Some(log.athlete_id) == my_athlete_id {
            for cat in exercise_categories(scoring, &log.item_name) {
                match cat {
                    MovementCategory::Push => push += 1,
                    MovementCategory::Pull => pull += 1,
                    MovementCategory::Legs => legs += 1,
                    MovementCategory::Core => {}
                }
            }
        }
    }
    let ppl = my_athlete_id.map(|_| PplProgress { push, pull, legs });
    Ok((map, ppl, my_latest_log_by_quest))
}

struct ChallengeViewFeedback<'a> {
    undo_athlete_override: Option<i64>,
    flash_msg: Option<String>,
    flash_kind: &'a str,
}

fn build_challenge_view(
    challenge: ChallengeRow,
    today: &str,
    athletes: &[AthleteRow],
    prog_map: &HashMap<i64, ChallengeProgressRow>,
    my_athlete_id: Option<i64>,
    feedback: ChallengeViewFeedback<'_>,
    scoring: &ScoringConfig,
) -> ChallengeView {
    let mut participants: Vec<ChallengeParticipantView> = athletes
        .iter()
        .map(|a| {
            let (cur, last) = prog_map
                .get(&a.id)
                .map(|p| (p.current_day, p.last_logged_date.clone()))
                .unwrap_or((0, None));
            let next_day = (cur + 1).min(100);
            let next_pts = compute_challenge_day_points(&scoring.settings, next_day);
            let logged_today = last.as_deref() == Some(today);
            ChallengeParticipantView {
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                current_day: cur,
                next_day,
                next_points_fmt: fmt_rounded(next_pts),
                logged_today,
            }
        })
        .collect();

    let my_prog = my_athlete_id.and_then(|id| participants.iter().find(|p| p.athlete_id == id));
    let (my_next_day, my_next_points_fmt, can_log_today, my_logged_today) = match my_prog {
        Some(p) => (
            p.next_day,
            p.next_points_fmt.clone(),
            p.current_day < 100 && !p.logged_today,
            p.logged_today,
        ),
        None => (
            1,
            fmt_rounded(compute_challenge_day_points(&scoring.settings, 1)),
            true,
            false,
        ),
    };

    let undo_athlete_id = feedback
        .undo_athlete_override
        .filter(|aid| {
            participants
                .iter()
                .any(|p| p.athlete_id == *aid && p.logged_today)
        })
        .or(if my_logged_today { my_athlete_id } else { None });

    participants.retain(|p| p.current_day > 0);
    participants.sort_by(|a, b| {
        b.current_day
            .cmp(&a.current_day)
            .then_with(|| a.athlete_id.cmp(&b.athlete_id))
    });

    ChallengeView {
        slug: challenge.slug,
        name: challenge.name,
        description: challenge.description,
        participants,
        can_log_today,
        undo_athlete_id,
        my_next_day,
        my_next_points_fmt,
        flash_msg: feedback.flash_msg,
        flash_kind: feedback.flash_kind.to_string(),
    }
}

async fn load_challenge_view(
    db: &D1Database,
    slug: &str,
    today: &str,
    athletes: &[AthleteRow],
    my_athlete_id: Option<i64>,
    feedback: ChallengeViewFeedback<'_>,
    scoring: &ScoringConfig,
) -> Result<Option<ChallengeView>> {
    let crows = db
        .prepare("SELECT id, slug, name, description FROM challenges WHERE slug = ?1 AND is_active = 1 LIMIT 1")
        .bind(&[JsValue::from_str(slug)])?
        .all()
        .await?
        .results::<ChallengeRow>()?;
    let Some(c) = crows.into_iter().next() else {
        return Ok(None);
    };

    let prows = db
        .prepare("SELECT athlete_id, current_day, last_logged_date FROM challenge_progress WHERE challenge_id = ?1")
        .bind(&[JsValue::from_f64(c.id as f64)])?
        .all()
        .await?
        .results::<ChallengeProgressRow>()?;
    let prog_map: HashMap<i64, ChallengeProgressRow> =
        prows.into_iter().map(|p| (p.athlete_id, p)).collect();

    Ok(Some(build_challenge_view(
        c,
        today,
        athletes,
        &prog_map,
        my_athlete_id,
        feedback,
        scoring,
    )))
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod challenge_tests {
    use super::*;

    fn sample_athlete(id: i64, name: &str) -> AthleteRow {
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

    fn sample_challenge() -> ChallengeRow {
        ChallengeRow {
            id: 1,
            slug: "100-days-of-burpees".to_string(),
            name: "100 Days of Burpees".to_string(),
            description: "Do burpees daily.".to_string(),
        }
    }

    #[test]
    fn filters_zero_day_and_missing_rows_while_preserving_order_and_actions() {
        let scoring = ScoringConfig::default();
        let athletes = vec![
            sample_athlete(1, "Alice"),
            sample_athlete(2, "Bob"),
            sample_athlete(3, "Cara"),
            sample_athlete(4, "Dan"),
            sample_athlete(5, "Eve"),
        ];
        let mut prog_map = HashMap::new();
        // Alice: no row (0 days)
        // Bob: explicit 0-day row (e.g. after undoing Day 1)
        prog_map.insert(
            2,
            ChallengeProgressRow {
                athlete_id: 2,
                current_day: 0,
                last_logged_date: None,
            },
        );
        // Cara: Day 5, logged today
        prog_map.insert(
            3,
            ChallengeProgressRow {
                athlete_id: 3,
                current_day: 5,
                last_logged_date: Some("2026-12-23".to_string()),
            },
        );
        // Dan: Day 10, not today
        prog_map.insert(
            4,
            ChallengeProgressRow {
                athlete_id: 4,
                current_day: 10,
                last_logged_date: Some("2026-12-22".to_string()),
            },
        );
        // Eve: Day 5, tied with Cara (higher athlete_id sorts after Cara)
        prog_map.insert(
            5,
            ChallengeProgressRow {
                athlete_id: 5,
                current_day: 5,
                last_logged_date: Some("2026-12-22".to_string()),
            },
        );

        let view_as_zero = build_challenge_view(
            sample_challenge(),
            "2026-12-23",
            &athletes,
            &prog_map,
            Some(1),
            ChallengeViewFeedback {
                undo_athlete_override: None,
                flash_msg: None,
                flash_kind: "ok",
            },
            &scoring,
        );
        let ids: Vec<i64> = view_as_zero
            .participants
            .iter()
            .map(|p| p.athlete_id)
            .collect();
        assert_eq!(ids, vec![4, 3, 5]);
        assert_eq!(view_as_zero.my_next_day, 1);
        assert_eq!(view_as_zero.my_next_points_fmt, "100");
        assert!(view_as_zero.can_log_today);
        assert_eq!(view_as_zero.undo_athlete_id, None);

        let view_as_explicit_zero = build_challenge_view(
            sample_challenge(),
            "2026-12-23",
            &athletes,
            &prog_map,
            Some(2),
            ChallengeViewFeedback {
                undo_athlete_override: None,
                flash_msg: None,
                flash_kind: "ok",
            },
            &scoring,
        );
        assert_eq!(view_as_explicit_zero.my_next_day, 1);
        assert_eq!(view_as_explicit_zero.my_next_points_fmt, "100");
        assert!(view_as_explicit_zero.can_log_today);
        assert_eq!(view_as_explicit_zero.undo_athlete_id, None);

        let view_as_logged_today = build_challenge_view(
            sample_challenge(),
            "2026-12-23",
            &athletes,
            &prog_map,
            Some(3),
            ChallengeViewFeedback {
                undo_athlete_override: None,
                flash_msg: None,
                flash_kind: "ok",
            },
            &scoring,
        );
        assert!(!view_as_logged_today.can_log_today);
        assert_eq!(view_as_logged_today.undo_athlete_id, Some(3));
    }

    #[test]
    fn empty_participants_when_nobody_started() {
        let scoring = ScoringConfig::default();
        let athletes = vec![sample_athlete(1, "Alice"), sample_athlete(2, "Bob")];
        let prog_map = HashMap::new();

        let view = build_challenge_view(
            sample_challenge(),
            "2026-12-23",
            &athletes,
            &prog_map,
            Some(1),
            ChallengeViewFeedback {
                undo_athlete_override: None,
                flash_msg: None,
                flash_kind: "ok",
            },
            &scoring,
        );
        assert!(view.participants.is_empty());
        assert_eq!(view.my_next_day, 1);
        assert_eq!(view.my_next_points_fmt, "100");
        assert!(view.can_log_today);
        assert_eq!(view.undo_athlete_id, None);
    }
}

async fn render_quests_counter_oob(
    db: &D1Database,
    today: &str,
    completions: &HashMap<String, Vec<String>>,
    target_name: Option<&str>,
    scoring: &ScoringConfig,
) -> Result<String> {
    let all_quests = db
        .prepare(
            "SELECT id, name, description, points, guide_url, quest_type, repeatable, sort_order, is_active \
             FROM quests WHERE is_active = 1 ORDER BY sort_order ASC, id ASC",
        )
        .all()
        .await?
        .results::<QuestRow>()?;

    let is_claimed = |name: &str| -> bool {
        completions
            .get(name)
            .map(|list| target_name.is_some_and(|tn| list.iter().any(|n| n == tn)))
            .unwrap_or(false)
    };

    let fixed_list: Vec<&QuestRow> = all_quests
        .iter()
        .filter(|q| q.quest_type == "fixed")
        .collect();
    let fixed_total = fixed_list.len();
    let fixed_done = fixed_list.iter().filter(|q| is_claimed(&q.name)).count();

    let variable_pool: Vec<&QuestRow> = all_quests
        .iter()
        .filter(|q| q.quest_type == "variable")
        .collect();
    let refs: Vec<VariableQuestRef> = variable_pool
        .iter()
        .map(|q| VariableQuestRef {
            id: q.id,
            name: q.name.clone(),
            sort_order: q.sort_order,
        })
        .collect();
    let serial = date_to_excel_serial(today).unwrap_or(46372);
    let chosen_ids =
        select_daily_variable_quests(&refs, serial, scoring.settings.daily_variable_quests_count);
    let random_total = chosen_ids.len();
    let random_done = chosen_ids
        .iter()
        .filter_map(|id| variable_pool.iter().find(|q| q.id == *id))
        .filter(|q| is_claimed(&q.name))
        .count();

    let r_cls = if random_done == random_total && random_total > 0 {
        "badge-ok"
    } else {
        "badge-accent"
    };
    let f_cls = if fixed_done == fixed_total && fixed_total > 0 {
        "badge-ok"
    } else {
        ""
    };
    Ok(format!(
        "<div id=\"quests-counter\" class=\"quests-counter\" hx-swap-oob=\"outerHTML\">\
         <span class=\"badge {r_cls}\">Random {random_done}/{random_total}</span>\
         <span class=\"badge {f_cls}\">Fixed {fixed_done}/{fixed_total}</span>\
         </div>"
    ))
}

pub async fn get_quests(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let scoring = load_scoring_config(db).await?;
    let today = today_berlin();
    let athletes = list_athletes(db, true).await?;
    let all_quests = db
        .prepare(
            "SELECT id, name, description, points, guide_url, quest_type, repeatable, sort_order, is_active \
             FROM quests WHERE is_active = 1 ORDER BY sort_order ASC, id ASC",
        )
        .all()
        .await?
        .results::<QuestRow>()?;

    let requested_id = req.url().ok().and_then(|u| {
        u.query_pairs()
            .find(|(k, _)| k == "athlete_id")
            .and_then(|(_, v)| v.parse::<i64>().ok())
    });
    let requested_date = req.url().ok().and_then(|u| {
        u.query_pairs()
            .find(|(k, _)| k == "date")
            .map(|(_, v)| v.into_owned())
    });
    let target_date = resolve_target_date(user, requested_date.as_deref(), &today);
    let is_retroactive_date = target_date < today;
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let view_athlete_id = if user.is_organizer {
        requested_id
            .filter(|id| athletes.iter().any(|a| a.id == *id))
            .or(my_athlete_id)
    } else {
        my_athlete_id
    };
    let (completions, my_ppl, my_latest_logs) =
        load_completions_and_ppl(db, &target_date, &athletes, view_athlete_id, &scoring).await?;
    let view_name = view_athlete_id
        .and_then(|id| athletes.iter().find(|a| a.id == id))
        .map(|a| a.display_name.as_str());

    let fixed_quests: Vec<QuestCardView> = all_quests
        .iter()
        .filter(|q| q.quest_type == "fixed")
        .map(|q| {
            build_quest_card(
                q,
                &completions,
                view_name,
                my_ppl.as_ref(),
                my_latest_logs.get(&q.name).copied(),
                None,
                "ok",
            )
        })
        .collect();

    let variable_pool: Vec<&QuestRow> = all_quests
        .iter()
        .filter(|q| q.quest_type == "variable")
        .collect();
    let refs: Vec<VariableQuestRef> = variable_pool
        .iter()
        .map(|q| VariableQuestRef {
            id: q.id,
            name: q.name.clone(),
            sort_order: q.sort_order,
        })
        .collect();
    let serial = date_to_excel_serial(&target_date).unwrap_or(46372);
    let chosen_ids =
        select_daily_variable_quests(&refs, serial, scoring.settings.daily_variable_quests_count);
    let variable_quests: Vec<QuestCardView> = chosen_ids
        .iter()
        .filter_map(|id| variable_pool.iter().find(|q| q.id == *id))
        .map(|q| {
            build_quest_card(
                q,
                &completions,
                view_name,
                my_ppl.as_ref(),
                my_latest_logs.get(&q.name).copied(),
                None,
                "ok",
            )
        })
        .collect();

    let random_total = variable_quests.len();
    let random_done = variable_quests
        .iter()
        .filter(|q| q.already_claimed_by_me)
        .count();
    let fixed_total = fixed_quests.len();
    let fixed_done = fixed_quests
        .iter()
        .filter(|q| q.already_claimed_by_me)
        .count();

    let challenge = load_challenge_view(
        db,
        "100-days-of-burpees",
        &today,
        &athletes,
        view_athlete_id,
        ChallengeViewFeedback {
            undo_athlete_override: None,
            flash_msg: None,
            flash_kind: "ok",
        },
        &scoring,
    )
    .await?;

    let default_athlete_id = view_athlete_id
        .or_else(|| athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let emom = load_emom_box_view(
        db,
        &scoring,
        &athletes,
        default_athlete_id,
        my_athlete_id,
        &target_date,
        &today,
        None,
        50,
        10,
        None,
        "ok",
    )
    .await?;

    let nav = NavContext::load_for_user(db, user, "quests", Some(&scoring)).await?;
    let tpl = QuestsTemplate {
        nav,
        today,
        target_date,
        is_retroactive_date,
        fixed_quests,
        variable_quests,
        random_done,
        random_total,
        fixed_done,
        fixed_total,
        challenge,
        emom,
        athletes,
        default_athlete_id,
        can_select_any_athlete: user.is_organizer,
    };
    render_html(&tpl, 200)
}

pub async fn post_claim_quest(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
    quest_id_str: &str,
) -> Result<Response> {
    let quest_id: i64 = quest_id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid quest id".into()))?;
    let body = req.text().await.unwrap_or_default();
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let is_compact = form.get("compact").map(String::as_str) == Some("1");

    let athletes = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let target_id = if user.is_organizer {
        requested_id
            .filter(|id| athletes.iter().any(|a| a.id == *id))
            .or_else(|| user.athlete.as_ref().map(|a| a.id))
    } else {
        user.athlete.as_ref().map(|a| a.id)
    };
    let Some(athlete_id) = target_id else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Ask an organizer to link your Kanidm account to an athlete profile.",
        );
    };

    let qrows = db
        .prepare(
            "SELECT id, name, description, points, guide_url, quest_type, repeatable, sort_order, is_active \
             FROM quests WHERE id = ?1 AND is_active = 1 LIMIT 1",
        )
        .bind(&[JsValue::from_f64(quest_id as f64)])?
        .all()
        .await?
        .results::<QuestRow>()?;
    let Some(quest) = qrows.into_iter().next() else {
        return render_error(Some(user), 404, "Quest Not Found", "Quest not found.");
    };

    let today = today_berlin();
    let target_date = resolve_target_date(
        user,
        form.get("tournament_date").map(String::as_str),
        &today,
    );
    let is_past_date = target_date < today;
    let mut flash_msg: Option<String> = None;
    let mut already_claimed = false;

    if quest.repeatable == 0 {
        #[derive(Deserialize)]
        struct CountRow {
            cnt: i64,
        }
        let existing = db
            .prepare(
                "SELECT COUNT(*) AS cnt FROM activity_logs \
                 WHERE tournament_date = ?1 AND athlete_id = ?2 AND entry_type = 'quest' AND item_name = ?3 AND deleted_at IS NULL",
            )
            .bind(&[
                JsValue::from_str(&target_date),
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(&quest.name),
            ])?
            .all()
            .await?
            .results::<CountRow>()?;
        if existing.first().map(|r| r.cnt).unwrap_or(0) > 0 {
            flash_msg = Some(if is_past_date {
                format!("Already claimed on {target_date}.")
            } else {
                "Already claimed today.".to_string()
            });
            already_claimed = true;
        }
    }

    let scoring = load_scoring_config(db).await?;
    let mut inserted_id: Option<i64> = None;
    if flash_msg.is_none() {
        let athlete_name = athletes
            .iter()
            .find(|a| a.id == athlete_id)
            .map(|a| a.display_name.as_str())
            .unwrap_or("Athlete");
        let pre_day_pts = if !is_past_date && load_vapid_config(env).is_some() {
            let maxes = get_athlete_maxes(db, &athletes, &scoring).await?;
            let logs = get_logs_for_date(db, &target_date).await?;
            Some(compute_day_points_by_athlete(&logs, &maxes, &scoring))
        } else {
            None
        };

        #[derive(Deserialize)]
        struct IdRow {
            id: i64,
        }
        let logged_at_iso = if is_past_date {
            berlin_date_to_retroactive_utc_iso(&target_date)
        } else {
            now_utc_iso()
        };
        let is_retroactive: i64 = if is_past_date { 1 } else { 0 };
        let inserted = db
            .prepare(
                "INSERT INTO activity_logs (logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub, is_retroactive) \
                 VALUES (?1, ?2, ?3, 'quest', ?4, ?5, 'Standard', 0, ?5, ?6, ?7) RETURNING id",
            )
            .bind(&[
                JsValue::from_str(&logged_at_iso),
                JsValue::from_str(&target_date),
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(&quest.name),
                JsValue::from_f64(quest.points as f64),
                JsValue::from_str(&user.sub),
                JsValue::from_f64(is_retroactive as f64),
            ])?
            .all()
            .await?
            .results::<IdRow>()?;
        inserted_id = inserted.first().map(|r| r.id);

        if let Some(pre_pts) = pre_day_pts {
            let mut post_pts = pre_pts.clone();
            *post_pts.entry(athlete_id).or_insert(0.0) += quest.points as f64;
            if let Err(err) = maybe_enqueue_overtake_pushes(
                env,
                db,
                &target_date,
                athlete_id,
                athlete_name,
                &pre_pts,
                &post_pts,
            )
            .await
            {
                worker::console_error!(
                    "Failed to enqueue overtake push after quest claim: {:?}",
                    err
                );
            }
        }

        let reconcile_note = if is_past_date {
            reconcile_settled_day_streaks(db, &[(athlete_id, target_date.clone())])
                .await?
                .format_note()
        } else {
            None
        };

        let date_suffix = if is_past_date {
            format!(" on {target_date} (retroactive · no day win)")
        } else {
            String::new()
        };
        let rec_suffix = reconcile_note
            .map(|n| format!(" — {n}"))
            .unwrap_or_default();
        flash_msg = Some(format!(
            "Claimed +{} pts for {}{}{}",
            quest.points, athlete_name, date_suffix, rec_suffix
        ));
    }

    let nav_status = load_nav_daily_status(db, user.athlete.as_ref(), Some(&scoring)).await?;
    let status_oob = render_daily_status_oob(nav_status)?;

    if is_compact {
        let mut html = if already_claimed {
            "<span class=\"badge\">Already claimed today</span>".to_string()
        } else {
            format!(
                "<span class=\"badge badge-ok\">Claimed +{} pts!</span>",
                quest.points
            )
        };
        html.push('\n');
        html.push_str(&status_oob);
        return Response::from_html(html);
    }

    let (completions, my_ppl, my_latest_logs) =
        load_completions_and_ppl(db, &target_date, &athletes, Some(athlete_id), &scoring).await?;
    let target_name = athletes
        .iter()
        .find(|a| a.id == athlete_id)
        .map(|a| a.display_name.as_str());
    let undo_log_id = inserted_id.or_else(|| my_latest_logs.get(&quest.name).copied());
    let flash_kind = if already_claimed { "accent" } else { "ok" };
    let card = build_quest_card(
        &quest,
        &completions,
        target_name,
        my_ppl.as_ref(),
        undo_log_id,
        flash_msg,
        flash_kind,
    );

    let mut oob = status_oob;
    oob.push('\n');
    oob.push_str(
        &render_quests_counter_oob(db, &target_date, &completions, target_name, &scoring).await?,
    );

    let tpl = QuestCardPartial {
        q: card,
        default_athlete_id: athlete_id,
        target_date,
    };
    render_html_with_oob(&tpl, &oob, 200)
}

pub async fn post_undo_quest(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
    quest_id_str: &str,
) -> Result<Response> {
    let quest_id: i64 = quest_id_str
        .parse()
        .map_err(|_| worker::Error::RustError("Invalid quest id".into()))?;
    let body = req.text().await.unwrap_or_default();
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let log_id: Option<i64> = form.get("log_id").and_then(|s| s.parse().ok());

    let qrows = db
        .prepare(
            "SELECT id, name, description, points, guide_url, quest_type, repeatable, sort_order, is_active \
             FROM quests WHERE id = ?1 LIMIT 1",
        )
        .bind(&[JsValue::from_f64(quest_id as f64)])?
        .all()
        .await?
        .results::<QuestRow>()?;
    let Some(quest) = qrows.into_iter().next() else {
        return render_error(Some(user), 404, "Quest Not Found", "Quest not found.");
    };

    let athletes = list_athletes(db, true).await?;
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    if !user.is_organizer && my_athlete_id.is_none() {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Ask an organizer to link your Kanidm account to an athlete profile.",
        );
    }

    let today = today_berlin();
    let target_date = resolve_target_date(
        user,
        form.get("tournament_date").map(String::as_str),
        &today,
    );
    let now_iso = now_utc_iso();
    let mut flash_msg = Some("Nothing to undo.".to_string());

    if let Some(lid) = log_id {
        #[derive(Deserialize)]
        struct UndoneQuestRow {
            athlete_id: i64,
            tournament_date: String,
        }
        let updated = if user.is_organizer {
            db.prepare(
                "UPDATE activity_logs SET deleted_at = ?1 \
                 WHERE id = ?2 AND entry_type = 'quest' AND item_name = ?3 AND deleted_at IS NULL \
                 RETURNING athlete_id, tournament_date",
            )
            .bind(&[
                JsValue::from_str(&now_iso),
                JsValue::from_f64(lid as f64),
                JsValue::from_str(&quest.name),
            ])?
            .all()
            .await?
            .results::<UndoneQuestRow>()?
        } else {
            let aid = my_athlete_id.unwrap();
            db.prepare(
                "UPDATE activity_logs SET deleted_at = ?1 \
                 WHERE id = ?2 AND athlete_id = ?3 AND tournament_date = ?4 AND entry_type = 'quest' AND item_name = ?5 AND deleted_at IS NULL \
                 RETURNING athlete_id, tournament_date",
            )
            .bind(&[
                JsValue::from_str(&now_iso),
                JsValue::from_f64(lid as f64),
                JsValue::from_f64(aid as f64),
                JsValue::from_str(&today),
                JsValue::from_str(&quest.name),
            ])?
            .all()
            .await?
            .results::<UndoneQuestRow>()?
        };
        if let Some(row) = updated.into_iter().next() {
            let rec_suffix = if row.tournament_date < today {
                reconcile_settled_day_streaks(db, &[(row.athlete_id, row.tournament_date)])
                    .await?
                    .format_note()
                    .map(|n| format!(" — {n}"))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            flash_msg = Some(format!("Undid quest claim.{rec_suffix}"));
        }
    }

    let scoring = load_scoring_config(db).await?;
    let requested_view_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let view_athlete_id = if user.is_organizer {
        requested_view_id
            .filter(|id| athletes.iter().any(|a| a.id == *id))
            .or(my_athlete_id)
    } else {
        my_athlete_id
    };
    let (completions, my_ppl, my_latest_logs) =
        load_completions_and_ppl(db, &target_date, &athletes, view_athlete_id, &scoring).await?;
    let view_name = view_athlete_id
        .and_then(|id| athletes.iter().find(|a| a.id == id))
        .map(|a| a.display_name.as_str());
    let card = build_quest_card(
        &quest,
        &completions,
        view_name,
        my_ppl.as_ref(),
        my_latest_logs.get(&quest.name).copied(),
        flash_msg,
        "accent",
    );
    let default_athlete_id = view_athlete_id
        .or_else(|| athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let nav_status = load_nav_daily_status(db, user.athlete.as_ref(), Some(&scoring)).await?;
    let mut oob = render_daily_status_oob(nav_status)?;
    oob.push('\n');
    oob.push_str(
        &render_quests_counter_oob(db, &target_date, &completions, view_name, &scoring).await?,
    );

    let tpl = QuestCardPartial {
        q: card,
        default_athlete_id,
        target_date,
    };
    render_html_with_oob(&tpl, &oob, 200)
}

pub async fn post_log_challenge_day(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
    slug: &str,
) -> Result<Response> {
    let body = req.text().await.unwrap_or_default();
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let athletes = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let target_id = if user.is_organizer {
        requested_id
            .filter(|id| athletes.iter().any(|a| a.id == *id))
            .or_else(|| user.athlete.as_ref().map(|a| a.id))
    } else {
        user.athlete.as_ref().map(|a| a.id)
    };
    let Some(athlete_id) = target_id else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Ask an organizer to link your Kanidm account to an athlete profile.",
        );
    };

    let crows = db
        .prepare("SELECT id, slug, name, description FROM challenges WHERE slug = ?1 AND is_active = 1 LIMIT 1")
        .bind(&[JsValue::from_str(slug)])?
        .all()
        .await?
        .results::<ChallengeRow>()?;
    let Some(challenge) = crows.into_iter().next() else {
        return render_error(
            Some(user),
            404,
            "Challenge Not Found",
            "Challenge not found.",
        );
    };

    let prows = db
        .prepare("SELECT athlete_id, current_day, last_logged_date FROM challenge_progress WHERE challenge_id = ?1 AND athlete_id = ?2 LIMIT 1")
        .bind(&[JsValue::from_f64(challenge.id as f64), JsValue::from_f64(athlete_id as f64)])?
        .all()
        .await?
        .results::<ChallengeProgressRow>()?;
    let (cur_day, last_date) = prows
        .into_iter()
        .next()
        .map(|p| (p.current_day, p.last_logged_date))
        .unwrap_or((0, None));

    let scoring = load_scoring_config(db).await?;
    let today = today_berlin();
    let flash_msg = if cur_day >= 100 {
        Some("Challenge already completed (Day 100)!".to_string())
    } else if last_date.as_deref() == Some(&today) {
        Some("Already logged challenge day today.".to_string())
    } else {
        let new_day = cur_day + 1;
        let pts = compute_challenge_day_points(&scoring.settings, new_day);
        let athlete_name = athletes
            .iter()
            .find(|a| a.id == athlete_id)
            .map(|a| a.display_name.as_str())
            .unwrap_or("Athlete");
        let pre_day_pts = if load_vapid_config(env).is_some() {
            let maxes = get_athlete_maxes(db, &athletes, &scoring).await?;
            let logs = get_logs_for_date(db, &today).await?;
            Some(compute_day_points_by_athlete(&logs, &maxes, &scoring))
        } else {
            None
        };
        let now_iso = now_utc_iso();
        db.batch(vec![
            db.prepare(
                "INSERT INTO challenge_progress (challenge_id, athlete_id, current_day, last_logged_date) \
                 VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(challenge_id, athlete_id) DO UPDATE SET current_day = ?3, last_logged_date = ?4",
            )
            .bind(&[
                JsValue::from_f64(challenge.id as f64),
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_f64(new_day as f64),
                JsValue::from_str(&today),
            ])?,
            db.prepare(
                "INSERT INTO activity_logs (logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub) \
                 VALUES (?1, ?2, ?3, 'challenge', ?4, ?5, 'Standard', 0, ?5, ?6)",
            )
            .bind(&[
                JsValue::from_str(&now_iso),
                JsValue::from_str(&today),
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(&challenge.name),
                JsValue::from_f64(pts),
                JsValue::from_str(&user.sub),
            ])?,
        ])
        .await?;
        if let Some(pre_pts) = pre_day_pts {
            let mut post_pts = pre_pts.clone();
            *post_pts.entry(athlete_id).or_insert(0.0) += pts;
            if let Err(err) = maybe_enqueue_overtake_pushes(
                env,
                db,
                &today,
                athlete_id,
                athlete_name,
                &pre_pts,
                &post_pts,
            )
            .await
            {
                worker::console_error!(
                    "Failed to enqueue overtake push after challenge day: {:?}",
                    err
                );
            }
        }
        Some(format!(
            "Logged Day {} ({} burpees, +{} pts) for {}",
            new_day,
            new_day,
            fmt_rounded(pts),
            athlete_name
        ))
    };

    let view = load_challenge_view(
        db,
        slug,
        &today,
        &athletes,
        Some(athlete_id),
        ChallengeViewFeedback {
            undo_athlete_override: Some(athlete_id),
            flash_msg,
            flash_kind: "ok",
        },
        &scoring,
    )
    .await?
    .ok_or_else(|| worker::Error::RustError("Challenge missing".into()))?;

    let nav_status = load_nav_daily_status(db, user.athlete.as_ref(), Some(&scoring)).await?;
    let status_oob = render_daily_status_oob(nav_status)?;

    let tpl = ChallengeBoxPartial {
        c: view,
        default_athlete_id: athlete_id,
    };
    render_html_with_oob(&tpl, &status_oob, 200)
}

pub async fn post_undo_challenge_day(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
    slug: &str,
) -> Result<Response> {
    let body = req.text().await.unwrap_or_default();
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let athletes = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let target_id = if user.is_organizer {
        requested_id
            .filter(|id| athletes.iter().any(|a| a.id == *id))
            .or_else(|| user.athlete.as_ref().map(|a| a.id))
    } else {
        user.athlete.as_ref().map(|a| a.id)
    };
    let Some(athlete_id) = target_id else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Ask an organizer to link your Kanidm account to an athlete profile.",
        );
    };

    let crows = db
        .prepare("SELECT id, slug, name, description FROM challenges WHERE slug = ?1 AND is_active = 1 LIMIT 1")
        .bind(&[JsValue::from_str(slug)])?
        .all()
        .await?
        .results::<ChallengeRow>()?;
    let Some(challenge) = crows.into_iter().next() else {
        return render_error(
            Some(user),
            404,
            "Challenge Not Found",
            "Challenge not found.",
        );
    };

    let today = today_berlin();
    let now_iso = now_utc_iso();

    #[derive(Deserialize)]
    struct LogIdRow {
        id: i64,
    }
    let latest_rows = db
        .prepare(
            "SELECT id FROM activity_logs \
             WHERE tournament_date = ?1 AND athlete_id = ?2 AND entry_type = 'challenge' AND item_name = ?3 AND deleted_at IS NULL \
             ORDER BY id DESC LIMIT 1",
        )
        .bind(&[
            JsValue::from_str(&today),
            JsValue::from_f64(athlete_id as f64),
            JsValue::from_str(&challenge.name),
        ])?
        .all()
        .await?
        .results::<LogIdRow>()?;

    let flash_msg = if let Some(row) = latest_rows.first() {
        db.prepare("UPDATE activity_logs SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL")
            .bind(&[
                JsValue::from_str(&now_iso),
                JsValue::from_f64(row.id as f64),
            ])?
            .run()
            .await?;

        #[derive(Deserialize)]
        struct PrevDateRow {
            prev_date: Option<String>,
        }
        let prev_rows = db
            .prepare(
                "SELECT MAX(tournament_date) AS prev_date FROM activity_logs \
                 WHERE athlete_id = ?1 AND entry_type = 'challenge' AND item_name = ?2 AND deleted_at IS NULL",
            )
            .bind(&[
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(&challenge.name),
            ])?
            .all()
            .await?
            .results::<PrevDateRow>()?;
        let prev_date = prev_rows.into_iter().next().and_then(|r| r.prev_date);
        let prev_date_js = match prev_date.as_deref() {
            Some(d) => JsValue::from_str(d),
            None => JsValue::NULL,
        };
        db.prepare(
            "UPDATE challenge_progress SET current_day = MAX(0, current_day - 1), last_logged_date = ?1 \
             WHERE challenge_id = ?2 AND athlete_id = ?3",
        )
        .bind(&[
            prev_date_js,
            JsValue::from_f64(challenge.id as f64),
            JsValue::from_f64(athlete_id as f64),
        ])?
        .run()
        .await?;

        let athlete_name = athletes
            .iter()
            .find(|a| a.id == athlete_id)
            .map(|a| a.display_name.as_str())
            .unwrap_or("Athlete");
        Some(format!("Undid today's challenge day for {athlete_name}."))
    } else {
        Some("No challenge day logged today to undo.".to_string())
    };

    let scoring = load_scoring_config(db).await?;
    let view = load_challenge_view(
        db,
        slug,
        &today,
        &athletes,
        Some(athlete_id),
        ChallengeViewFeedback {
            undo_athlete_override: None,
            flash_msg,
            flash_kind: "accent",
        },
        &scoring,
    )
    .await?
    .ok_or_else(|| worker::Error::RustError("Challenge missing".into()))?;

    let nav_status = load_nav_daily_status(db, user.athlete.as_ref(), Some(&scoring)).await?;
    let status_oob = render_daily_status_oob(nav_status)?;

    let tpl = ChallengeBoxPartial {
        c: view,
        default_athlete_id: athlete_id,
    };
    render_html_with_oob(&tpl, &status_oob, 200)
}

fn is_hang_exercise(name: &str) -> bool {
    name == "Hang (sec)" || name.to_ascii_lowercase().ends_with("(sec)")
}

fn format_emom_item_name(
    exercise: &str,
    pct: u32,
    rounds: u32,
    target_reps: u32,
    is_hang: bool,
) -> String {
    let unit = if is_hang { "s" } else { "" };
    format!("EMOM: {exercise} {pct}% ({rounds}×{target_reps}{unit})")
}

fn short_ymd(ymd: &str) -> String {
    if ymd.len() >= 10 {
        ymd[5..10].to_string()
    } else {
        ymd.to_string()
    }
}

/// Pure leaderboard builder: keeps only the highest-effort session per `(athlete_id, exercise, pct)`
/// and sorts all top performances globally by `total_points` DESC.
fn select_top_emom_records(
    rows: Vec<EmomLogDbRow>,
    name_by_id: &HashMap<i64, String>,
    my_athlete_id: Option<i64>,
) -> Vec<EmomRecordView> {
    let mut best_by_key: HashMap<(i64, String, u32), EmomLogDbRow> = HashMap::new();
    for row in rows {
        let key = (row.athlete_id, row.exercise.clone(), row.pct);
        let replace = match best_by_key.get(&key) {
            None => true,
            Some(cur) => {
                (row.total_points - cur.total_points) > 1e-6
                    || ((row.total_points - cur.total_points).abs() <= 1e-6
                        && (row.rounds > cur.rounds
                            || (row.rounds == cur.rounds && row.id > cur.id)))
            }
        };
        if replace {
            best_by_key.insert(key, row);
        }
    }

    let mut top_rows: Vec<EmomLogDbRow> = best_by_key.into_values().collect();
    top_rows.sort_by(|a, b| {
        b.total_points
            .total_cmp(&a.total_points)
            .then_with(|| b.rounds.cmp(&a.rounds))
            .then_with(|| b.logged_at.cmp(&a.logged_at))
            .then_with(|| b.id.cmp(&a.id))
    });

    let max_pts = top_rows
        .first()
        .map(|r| r.total_points.max(1.0))
        .unwrap_or(1.0);

    top_rows
        .into_iter()
        .enumerate()
        .map(|(idx, r)| {
            let athlete_name = name_by_id
                .get(&r.athlete_id)
                .cloned()
                .unwrap_or_else(|| format!("Athlete #{}", r.athlete_id));
            let is_hang = is_hang_exercise(&r.exercise);
            let effort_bar_pct = ((r.total_points / max_pts) * 100.0).clamp(0.0, 100.0);
            EmomRecordView {
                rank: idx + 1,
                athlete_id: r.athlete_id,
                athlete_name,
                is_me: my_athlete_id == Some(r.athlete_id),
                exercise: r.exercise,
                pct: r.pct,
                target_reps: r.target_reps,
                rounds: r.rounds,
                is_hang,
                total_points_fmt: fmt_rounded(r.total_points),
                effort_bar_pct,
                date_short: short_ymd(&r.tournament_date),
            }
        })
        .collect()
}

fn build_emom_preview_view(
    scoring: &ScoringConfig,
    athlete_id: i64,
    exercise: &str,
    pct: u32,
    rounds: u32,
    athlete_maxes: &[AthleteMaxes],
    current_best: Option<(u32, f64)>,
) -> EmomPreviewView {
    let is_hang = is_hang_exercise(exercise);
    let unit_label = if is_hang { "sec" } else { "reps" };
    match compute_emom_preview(scoring, athlete_id, exercise, pct, rounds, athlete_maxes) {
        Some(p) => {
            let current_best_fmt =
                current_best.map(|(rds, pts)| format!("{rds} rds ({} pts)", fmt_rounded(pts)));
            let is_new_pr = match current_best {
                Some((_, best_pts)) => p.total_points > best_pts + 1e-6,
                None => true,
            };
            EmomPreviewView {
                has_preview: true,
                target_reps: p.target_reps,
                unit_label,
                is_hang,
                pct: p.pct,
                scaled_max_fmt: fmt_num(p.scaled_max),
                rounds: p.rounds,
                total_reps: p.total_reps,
                total_points_fmt: fmt_rounded(p.total_points),
                pts_per_round_fmt: fmt_num(p.points_per_round),
                high_rep_bonus: p.high_rep_bonus_applied,
                is_new_pr,
                current_best_fmt,
                missing_msg: String::new(),
            }
        }
        None => {
            let missing_msg = if rounds == 0 || rounds > EMOM_MAX_ROUNDS {
                format!("Enter between 1 and {EMOM_MAX_ROUNDS} rounds.")
            } else if !is_valid_emom_percentage(pct) {
                "Pick a percentage between 20% and 100% in 5% steps.".to_string()
            } else {
                format!(
                    "Set your {} max on your Profile to calculate {exercise} EMOM targets.",
                    fitness_scoring::resolve_exercise_spec(scoring, exercise).0
                )
            };
            EmomPreviewView {
                has_preview: false,
                target_reps: 0,
                unit_label,
                is_hang,
                pct,
                scaled_max_fmt: String::new(),
                rounds,
                total_reps: 0,
                total_points_fmt: "0".to_string(),
                pts_per_round_fmt: "0".to_string(),
                high_rep_bonus: false,
                is_new_pr: false,
                current_best_fmt: None,
                missing_msg,
            }
        }
    }
}

async fn load_emom_logs_active(db: &D1Database) -> Result<Vec<EmomLogDbRow>> {
    db.prepare(
        "SELECT id, athlete_id, tournament_date, logged_at, exercise, pct, target_reps, rounds, total_points \
         FROM emom_logs WHERE deleted_at IS NULL ORDER BY total_points DESC, id DESC",
    )
    .all()
    .await?
    .results::<EmomLogDbRow>()
}

#[allow(clippy::too_many_arguments)]
async fn load_emom_box_view(
    db: &D1Database,
    scoring: &ScoringConfig,
    athletes: &[AthleteRow],
    default_athlete_id: i64,
    my_athlete_id: Option<i64>,
    target_date: &str,
    today: &str,
    requested_exercise: Option<&str>,
    requested_pct: u32,
    requested_rounds: u32,
    flash_msg: Option<String>,
    flash_kind: &str,
) -> Result<EmomBoxView> {
    let core_exercises: Vec<String> = scoring
        .active_core_exercises()
        .into_iter()
        .map(|e| e.name.clone())
        .collect();
    let variation_exercises: Vec<String> = scoring
        .active_variation_exercises()
        .into_iter()
        .map(|e| e.name.clone())
        .collect();

    let selected_exercise = requested_exercise
        .filter(|ex| {
            core_exercises.iter().any(|c| c == ex) || variation_exercises.iter().any(|v| v == ex)
        })
        .map(ToOwned::to_owned)
        .or_else(|| core_exercises.first().cloned())
        .or_else(|| variation_exercises.first().cloned())
        .unwrap_or_else(|| "Push-ups".to_string());
    let selected_pct = if is_valid_emom_percentage(requested_pct) {
        requested_pct
    } else {
        50
    };
    let selected_rounds = requested_rounds.clamp(1, EMOM_MAX_ROUNDS);

    let maxes = if target_date < today {
        load_maxes_for_date(db, target_date, today, scoring).await?
    } else {
        get_athlete_maxes(db, athletes, scoring).await?
    };

    let all_rows = load_emom_logs_active(db).await?;
    let can_undo = all_rows
        .iter()
        .any(|r| r.athlete_id == default_athlete_id && r.tournament_date == target_date);
    let current_best = all_rows
        .iter()
        .find(|r| {
            r.athlete_id == default_athlete_id
                && r.exercise == selected_exercise
                && r.pct == selected_pct
        })
        .map(|r| (r.rounds, r.total_points));

    let preview = build_emom_preview_view(
        scoring,
        default_athlete_id,
        &selected_exercise,
        selected_pct,
        selected_rounds,
        &maxes,
        current_best,
    );

    let name_by_id: HashMap<i64, String> = athletes
        .iter()
        .map(|a| (a.id, a.display_name.clone()))
        .collect();
    let records = select_top_emom_records(all_rows, &name_by_id, my_athlete_id);

    let mut seen_athletes: BTreeMap<String, i64> = BTreeMap::new();
    let mut seen_exercises: BTreeSet<String> = BTreeSet::new();
    for r in &records {
        if my_athlete_id != Some(r.athlete_id) {
            seen_athletes.insert(r.athlete_name.clone(), r.athlete_id);
        }
        seen_exercises.insert(r.exercise.clone());
    }
    let record_athletes = seen_athletes
        .into_iter()
        .map(|(display_name, id)| EmomRecordAthleteOption { id, display_name })
        .collect();
    let record_exercises = seen_exercises.into_iter().collect();

    Ok(EmomBoxView {
        default_athlete_id,
        my_athlete_id,
        target_date: target_date.to_string(),
        core_exercises,
        variation_exercises,
        percentages: EMOM_PERCENTAGES,
        selected_exercise,
        selected_pct,
        selected_rounds,
        preview,
        can_undo,
        records,
        record_athletes,
        record_exercises,
        flash_msg,
        flash_kind: flash_kind.to_string(),
    })
}

pub async fn post_emom_preview(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let Some(athlete_id) = resolve_target_athlete(user, requested_id, &athletes) else {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "You can only preview EMOM targets for yourself.",
        );
    };

    let today = today_berlin();
    let target_date = resolve_target_date(
        user,
        form.get("tournament_date").map(String::as_str),
        &today,
    );
    let exercise = form
        .get("exercise")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Push-ups");
    let pct: u32 = form.get("pct").and_then(|s| s.parse().ok()).unwrap_or(50);
    let rounds: u32 = form.get("rounds").and_then(|s| s.parse().ok()).unwrap_or(0);

    let maxes = if target_date < today {
        load_maxes_for_date(db, &target_date, &today, &scoring).await?
    } else {
        get_athlete_maxes(db, &athletes, &scoring).await?
    };

    #[derive(Deserialize)]
    struct BestRow {
        rounds: u32,
        total_points: f64,
    }
    let current_best = db
        .prepare(
            "SELECT rounds, total_points FROM emom_logs \
             WHERE deleted_at IS NULL AND athlete_id = ?1 AND exercise = ?2 AND pct = ?3 \
             ORDER BY total_points DESC, rounds DESC, id DESC LIMIT 1",
        )
        .bind(&[
            JsValue::from_f64(athlete_id as f64),
            JsValue::from_str(exercise),
            JsValue::from_f64(pct as f64),
        ])?
        .all()
        .await?
        .results::<BestRow>()?
        .into_iter()
        .next()
        .map(|r| (r.rounds, r.total_points));

    let preview = build_emom_preview_view(
        &scoring,
        athlete_id,
        exercise,
        pct,
        rounds,
        &maxes,
        current_best,
    );
    let tpl = EmomPreviewPartial { preview };
    render_html(&tpl, 200)
}

pub async fn post_log_emom(
    mut req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let Some(athlete_id) = resolve_target_athlete(user, requested_id, &athletes) else {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "You can only log EMOM challenges for yourself.",
        );
    };

    let today = today_berlin();
    let target_date = resolve_target_date(
        user,
        form.get("tournament_date").map(String::as_str),
        &today,
    );
    let is_past_date = target_date < today;
    let exercise = form
        .get("exercise")
        .map(|s| s.trim())
        .unwrap_or("")
        .to_string();
    let pct: u32 = form.get("pct").and_then(|s| s.parse().ok()).unwrap_or(50);
    let rounds: u32 = form.get("rounds").and_then(|s| s.parse().ok()).unwrap_or(0);
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);

    let is_active_cali = scoring
        .active_calisthenics_exercises()
        .iter()
        .any(|e| e.name == exercise);
    let maxes = if is_past_date {
        load_maxes_for_date(db, &target_date, &today, &scoring).await?
    } else {
        get_athlete_maxes(db, &athletes, &scoring).await?
    };

    let preview = if is_active_cali {
        compute_emom_preview(&scoring, athlete_id, &exercise, pct, rounds, &maxes)
    } else {
        None
    };

    let Some(p) = preview else {
        let msg = if !is_active_cali {
            "Select an active calisthenics exercise for EMOM.".to_string()
        } else if !is_valid_emom_percentage(pct) {
            "Select a percentage between 20% and 100% in 5% steps.".to_string()
        } else if rounds == 0 || rounds > EMOM_MAX_ROUNDS {
            format!("Rounds must be between 1 and {EMOM_MAX_ROUNDS}.")
        } else {
            format!(
                "Set your {} max on your Profile before logging this EMOM.",
                fitness_scoring::resolve_exercise_spec(&scoring, &exercise).0
            )
        };
        let emom = load_emom_box_view(
            db,
            &scoring,
            &athletes,
            athlete_id,
            my_athlete_id,
            &target_date,
            &today,
            Some(&exercise),
            pct,
            rounds,
            Some(msg),
            "error",
        )
        .await?;
        let tpl = EmomBoxPartial { emom };
        return render_html(&tpl, 200);
    };

    let athlete_name = athletes
        .iter()
        .find(|a| a.id == athlete_id)
        .map(|a| a.display_name.as_str())
        .unwrap_or("Athlete");
    let pre_points = if !is_past_date && load_vapid_config(env).is_some() {
        let logs = get_logs_for_date(db, &target_date).await?;
        Some(compute_day_points_by_athlete(&logs, &maxes, &scoring))
    } else {
        None
    };

    let logged_at_iso = if is_past_date {
        berlin_date_to_retroactive_utc_iso(&target_date)
    } else {
        now_utc_iso()
    };
    let is_retroactive: i64 = if is_past_date { 1 } else { 0 };
    let is_hang = is_hang_exercise(&p.exercise);
    let item_name = format_emom_item_name(&p.exercise, p.pct, p.rounds, p.target_reps, is_hang);

    #[derive(Deserialize)]
    struct InsertedId {
        id: i64,
    }
    let inserted = db
        .prepare(
            "INSERT INTO activity_logs (logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub, is_retroactive) \
             VALUES (?1, ?2, ?3, 'challenge', ?4, ?5, 'Standard', 0, ?5, ?6, ?7) RETURNING id",
        )
        .bind(&[
            JsValue::from_str(&logged_at_iso),
            JsValue::from_str(&target_date),
            JsValue::from_f64(athlete_id as f64),
            JsValue::from_str(&item_name),
            JsValue::from_f64(p.total_points),
            JsValue::from_str(&user.sub),
            JsValue::from_f64(is_retroactive as f64),
        ])?
        .all()
        .await?
        .results::<InsertedId>()?;
    let activity_log_id = inserted.into_iter().next().map(|r| r.id);

    let act_id_js = match activity_log_id {
        Some(id) => JsValue::from_f64(id as f64),
        None => JsValue::NULL,
    };
    db.prepare(
        "INSERT INTO emom_logs (athlete_id, tournament_date, logged_at, exercise, pct, target_reps, rounds, scaled_max, points_per_round, total_points, activity_log_id, created_by_sub) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )
    .bind(&[
        JsValue::from_f64(athlete_id as f64),
        JsValue::from_str(&target_date),
        JsValue::from_str(&logged_at_iso),
        JsValue::from_str(&p.exercise),
        JsValue::from_f64(p.pct as f64),
        JsValue::from_f64(p.target_reps as f64),
        JsValue::from_f64(p.rounds as f64),
        JsValue::from_f64(p.scaled_max),
        JsValue::from_f64(p.points_per_round),
        JsValue::from_f64(p.total_points),
        act_id_js,
        JsValue::from_str(&user.sub),
    ])?
    .run()
    .await?;

    let mut note = String::new();
    if is_past_date {
        if let Some(reconcile_note) =
            reconcile_settled_day_streaks(db, &[(athlete_id, target_date.clone())])
                .await?
                .format_note()
        {
            note = format!(" — {reconcile_note}");
        }
    } else if let Some(pre) = pre_points {
        let post_logs = get_logs_for_date(db, &target_date).await?;
        let post = compute_day_points_by_athlete(&post_logs, &maxes, &scoring);
        if let Err(err) = maybe_enqueue_overtake_pushes(
            env,
            db,
            &target_date,
            athlete_id,
            athlete_name,
            &pre,
            &post,
        )
        .await
        {
            worker::console_error!("Failed to enqueue overtake push after EMOM log: {:?}", err);
        }
    }

    let unit = if is_hang { "s" } else { "" };
    let flash = format!(
        "Logged {} EMOM ({}% · {}×{}{}) for +{} pts!{note}",
        p.exercise,
        p.pct,
        p.rounds,
        p.target_reps,
        unit,
        fmt_rounded(p.total_points)
    );
    let emom = load_emom_box_view(
        db,
        &scoring,
        &athletes,
        athlete_id,
        my_athlete_id,
        &target_date,
        &today,
        Some(&p.exercise),
        p.pct,
        p.rounds,
        Some(flash),
        "ok",
    )
    .await?;
    let nav_status = load_nav_daily_status(db, user.athlete.as_ref(), Some(&scoring)).await?;
    let status_oob = render_daily_status_oob(nav_status)?;
    let tpl = EmomBoxPartial { emom };
    render_html_with_oob(&tpl, &status_oob, 200)
}

pub async fn post_undo_emom(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let body = req.text().await?;
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let scoring = load_scoring_config(db).await?;
    let athletes = list_athletes(db, true).await?;
    let requested_id = form.get("athlete_id").and_then(|s| s.parse::<i64>().ok());
    let Some(athlete_id) = resolve_target_athlete(user, requested_id, &athletes) else {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "You can only undo your own EMOM logs.",
        );
    };
    let today = today_berlin();
    let target_date = resolve_target_date(
        user,
        form.get("tournament_date").map(String::as_str),
        &today,
    );
    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);

    #[derive(Deserialize)]
    struct LatestEmom {
        id: i64,
        exercise: String,
        pct: u32,
        rounds: u32,
        activity_log_id: Option<i64>,
    }
    let found = db
        .prepare(
            "SELECT id, exercise, pct, rounds, activity_log_id FROM emom_logs \
             WHERE deleted_at IS NULL AND athlete_id = ?1 AND tournament_date = ?2 \
             ORDER BY logged_at DESC, id DESC LIMIT 1",
        )
        .bind(&[
            JsValue::from_f64(athlete_id as f64),
            JsValue::from_str(&target_date),
        ])?
        .all()
        .await?
        .results::<LatestEmom>()?;

    let (flash_msg, sel_ex, sel_pct, sel_rds) = if let Some(row) = found.into_iter().next() {
        let now_iso = now_utc_iso();
        let mut stmts = vec![db
            .prepare("UPDATE emom_logs SET deleted_at = ?1 WHERE id = ?2")
            .bind(&[
                JsValue::from_str(&now_iso),
                JsValue::from_f64(row.id as f64),
            ])?];
        if let Some(act_id) = row.activity_log_id {
            stmts.push(
                db.prepare("UPDATE activity_logs SET deleted_at = ?1 WHERE id = ?2")
                    .bind(&[
                        JsValue::from_str(&now_iso),
                        JsValue::from_f64(act_id as f64),
                    ])?,
            );
        }
        db.batch(stmts).await?;
        let note = if target_date < today {
            reconcile_settled_day_streaks(db, &[(athlete_id, target_date.clone())])
                .await?
                .format_note()
                .map(|n| format!(" — {n}"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        (
            Some(format!(
                "Undid {} {}% EMOM ({} rounds).{note}",
                row.exercise, row.pct, row.rounds
            )),
            Some(row.exercise),
            row.pct,
            row.rounds,
        )
    } else {
        (
            Some("No EMOM session logged on this date to undo.".to_string()),
            None,
            50,
            10,
        )
    };

    let emom = load_emom_box_view(
        db,
        &scoring,
        &athletes,
        athlete_id,
        my_athlete_id,
        &target_date,
        &today,
        sel_ex.as_deref(),
        sel_pct,
        sel_rds,
        flash_msg,
        "accent",
    )
    .await?;
    let nav_status = load_nav_daily_status(db, user.athlete.as_ref(), Some(&scoring)).await?;
    let status_oob = render_daily_status_oob(nav_status)?;
    let tpl = EmomBoxPartial { emom };
    render_html_with_oob(&tpl, &status_oob, 200)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_emom(
        id: i64,
        athlete_id: i64,
        exercise: &str,
        pct: u32,
        target_reps: u32,
        rounds: u32,
        total_points: f64,
        date: &str,
    ) -> EmomLogDbRow {
        EmomLogDbRow {
            id,
            athlete_id,
            tournament_date: date.to_string(),
            logged_at: format!("{date}T18:00:00Z"),
            exercise: exercise.to_string(),
            pct,
            target_reps,
            rounds,
            total_points,
        }
    }

    #[test]
    fn test_select_top_emom_records_dedups_and_sorts_by_effort() {
        let names = HashMap::from([(1, "Seb".to_string()), (2, "Felix".to_string())]);
        let rows = vec![
            // Same athlete + exercise + pct: keep 220 pts, drop 180 pts.
            mk_emom(1, 1, "Pull-ups", 50, 10, 10, 180.0, "2026-12-20"),
            mk_emom(2, 1, "Pull-ups", 50, 10, 12, 220.0, "2026-12-21"),
            // Different pct for same athlete is its own EMOM type.
            mk_emom(3, 1, "Pull-ups", 40, 8, 15, 200.0, "2026-12-22"),
            // Another athlete with highest total effort across all exercises.
            mk_emom(4, 2, "Squats", 60, 30, 8, 360.0, "2026-12-22"),
        ];

        let records = select_top_emom_records(rows, &names, Some(1));
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].rank, 1);
        assert_eq!(records[0].athlete_name, "Felix");
        assert!(!records[0].is_me);
        assert!((records[0].effort_bar_pct - 100.0).abs() < 1e-6);

        assert_eq!(records[1].rank, 2);
        assert_eq!(records[1].athlete_name, "Seb");
        assert!(records[1].is_me);
        assert_eq!(records[1].pct, 50);
        assert_eq!(records[1].rounds, 12);

        assert_eq!(records[2].rank, 3);
        assert_eq!(records[2].pct, 40);
        assert_eq!(records[2].date_short, "12-22");
    }

    #[test]
    fn test_format_emom_item_name() {
        assert_eq!(
            format_emom_item_name("Pull-ups", 50, 12, 10, false),
            "EMOM: Pull-ups 50% (12×10)"
        );
        assert_eq!(
            format_emom_item_name("Hang (sec)", 50, 8, 30, true),
            "EMOM: Hang (sec) 50% (8×30s)"
        );
    }
}

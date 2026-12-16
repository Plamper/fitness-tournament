use crate::auth::AuthUser;
use crate::db::{
    date_to_excel_serial, fmt_num, get_logs_for_date, list_athletes, now_utc_iso, today_berlin,
    AthleteRow, QuestRow,
};
use crate::routes::{render_error, render_html, NavContext};
use askama::Template;
use fitness_scoring::{
    compute_challenge_day_points, exercise_categories, select_daily_variable_quests,
    MovementCategory, VariableQuestRef,
};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use wasm_bindgen::JsValue;
use worker::{D1Database, Request, Response, Result};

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
    pub flash_msg: Option<String>,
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
    pub my_next_day: i64,
    pub my_next_points_fmt: String,
    pub flash_msg: Option<String>,
}

#[derive(Template)]
#[template(path = "quests.html")]
struct QuestsTemplate {
    nav: NavContext,
    today: String,
    fixed_quests: Vec<QuestCardView>,
    variable_quests: Vec<QuestCardView>,
    challenge: Option<ChallengeView>,
    athletes: Vec<AthleteRow>,
    default_athlete_id: i64,
    can_select_any_athlete: bool,
}

#[derive(Template)]
#[template(path = "partials/quest_card.html")]
struct QuestCardPartial {
    q: QuestCardView,
    can_select_any_athlete: bool,
    athletes: Vec<AthleteRow>,
    default_athlete_id: i64,
}

#[derive(Template)]
#[template(path = "partials/challenge_box.html")]
struct ChallengeBoxPartial {
    c: ChallengeView,
    can_select_any_athlete: bool,
    athletes: Vec<AthleteRow>,
    default_athlete_id: i64,
}

fn build_quest_card(
    q: &QuestRow,
    completions_by_quest: &HashMap<String, Vec<String>>,
    my_name: Option<&str>,
    my_ppl: Option<&PplProgress>,
    flash_msg: Option<String>,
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
        flash_msg,
    }
}

async fn load_completions_and_ppl(
    db: &D1Database,
    today: &str,
    athletes: &[AthleteRow],
    my_athlete_id: Option<i64>,
) -> Result<(HashMap<String, Vec<String>>, Option<PplProgress>)> {
    let name_by_id: HashMap<i64, &str> = athletes
        .iter()
        .map(|a| (a.id, a.display_name.as_str()))
        .collect();
    let logs = get_logs_for_date(db, today).await?;
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let mut push = 0usize;
    let mut pull = 0usize;
    let mut legs = 0usize;

    for log in logs {
        if log.entry_type == "quest" {
            if let Some(aname) = name_by_id.get(&log.athlete_id) {
                map.entry(log.item_name).or_default().push((*aname).to_string());
            }
        } else if log.entry_type == "exercise" && Some(log.athlete_id) == my_athlete_id {
            for cat in exercise_categories(&log.item_name) {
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
    Ok((map, ppl))
}

async fn load_challenge_view(
    db: &D1Database,
    slug: &str,
    today: &str,
    athletes: &[AthleteRow],
    my_athlete_id: Option<i64>,
    flash_msg: Option<String>,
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

    let mut participants: Vec<ChallengeParticipantView> = athletes
        .iter()
        .map(|a| {
            let (cur, last) = prog_map
                .get(&a.id)
                .map(|p| (p.current_day, p.last_logged_date.clone()))
                .unwrap_or((0, None));
            let next_day = (cur + 1).min(100);
            let next_pts = compute_challenge_day_points(next_day);
            let logged_today = last.as_deref() == Some(today);
            ChallengeParticipantView {
                athlete_id: a.id,
                display_name: a.display_name.clone(),
                current_day: cur,
                next_day,
                next_points_fmt: fmt_num(next_pts),
                logged_today,
            }
        })
        .collect();
    participants.sort_by(|a, b| {
        b.current_day
            .cmp(&a.current_day)
            .then_with(|| a.athlete_id.cmp(&b.athlete_id))
    });

    let my_prog = my_athlete_id.and_then(|id| participants.iter().find(|p| p.athlete_id == id));
    let (my_next_day, my_next_points_fmt, can_log_today) = match my_prog {
        Some(p) => (
            p.next_day,
            p.next_points_fmt.clone(),
            p.current_day < 100 && !p.logged_today,
        ),
        None => (1, fmt_num(compute_challenge_day_points(1)), true),
    };

    Ok(Some(ChallengeView {
        slug: c.slug,
        name: c.name,
        description: c.description,
        participants,
        can_log_today,
        my_next_day,
        my_next_points_fmt,
        flash_msg,
    }))
}

pub async fn get_quests(db: &D1Database, user: &AuthUser) -> Result<Response> {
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

    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let (completions, my_ppl) =
        load_completions_and_ppl(db, &today, &athletes, my_athlete_id).await?;
    let my_name = user.athlete.as_ref().map(|a| a.display_name.as_str());

    let fixed_quests: Vec<QuestCardView> = all_quests
        .iter()
        .filter(|q| q.quest_type == "fixed")
        .map(|q| build_quest_card(q, &completions, my_name, my_ppl.as_ref(), None))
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
    let serial = date_to_excel_serial(&today).unwrap_or(46372);
    let chosen_ids = select_daily_variable_quests(&refs, serial, 4);
    let variable_quests: Vec<QuestCardView> = chosen_ids
        .iter()
        .filter_map(|id| variable_pool.iter().find(|q| q.id == *id))
        .map(|q| build_quest_card(q, &completions, my_name, my_ppl.as_ref(), None))
        .collect();

    let challenge = load_challenge_view(
        db,
        "100-days-of-burpees",
        &today,
        &athletes,
        my_athlete_id,
        None,
    )
    .await?;

    let default_athlete_id = my_athlete_id
        .or_else(|| athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let tpl = QuestsTemplate {
        nav: NavContext::from_user(user, "quests"),
        today,
        fixed_quests,
        variable_quests,
        challenge,
        athletes,
        default_athlete_id,
        can_select_any_athlete: user.is_organizer,
    };
    render_html(&tpl, 200)
}

pub async fn post_claim_quest(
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
    let mut flash_msg: Option<String> = None;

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
                JsValue::from_str(&today),
                JsValue::from_f64(athlete_id as f64),
                JsValue::from_str(&quest.name),
            ])?
            .all()
            .await?
            .results::<CountRow>()?;
        if existing.first().map(|r| r.cnt).unwrap_or(0) > 0 {
            flash_msg = Some("Already claimed today.".to_string());
        }
    }

    if flash_msg.is_none() {
        let now_iso = now_utc_iso();
        db.prepare(
            "INSERT INTO activity_logs (logged_at, tournament_date, athlete_id, entry_type, item_name, reps, modifiers, added_load_pct, effective_reps, created_by_sub) \
             VALUES (?1, ?2, ?3, 'quest', ?4, ?5, 'Standard', 0, ?5, ?6)",
        )
        .bind(&[
            JsValue::from_str(&now_iso),
            JsValue::from_str(&today),
            JsValue::from_f64(athlete_id as f64),
            JsValue::from_str(&quest.name),
            JsValue::from_f64(quest.points as f64),
            JsValue::from_str(&user.sub),
        ])?
        .run()
        .await?;
        let athlete_name = athletes
            .iter()
            .find(|a| a.id == athlete_id)
            .map(|a| a.display_name.as_str())
            .unwrap_or("Athlete");
        flash_msg = Some(format!("Claimed +{} pts for {}", quest.points, athlete_name));
    }

    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let (completions, my_ppl) =
        load_completions_and_ppl(db, &today, &athletes, my_athlete_id).await?;
    let my_name = user.athlete.as_ref().map(|a| a.display_name.as_str());
    let card = build_quest_card(&quest, &completions, my_name, my_ppl.as_ref(), flash_msg);
    let default_athlete_id = user
        .athlete
        .as_ref()
        .map(|a| a.id)
        .or_else(|| athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let tpl = QuestCardPartial {
        q: card,
        can_select_any_athlete: user.is_organizer,
        athletes,
        default_athlete_id,
    };
    render_html(&tpl, 200)
}

pub async fn post_log_challenge_day(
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
        return render_error(Some(user), 404, "Challenge Not Found", "Challenge not found.");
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

    let today = today_berlin();
    let flash_msg = if cur_day >= 100 {
        Some("Challenge already completed (Day 100)!".to_string())
    } else if last_date.as_deref() == Some(&today) {
        Some("Already logged challenge day today.".to_string())
    } else {
        let new_day = cur_day + 1;
        let pts = compute_challenge_day_points(new_day);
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
        let athlete_name = athletes
            .iter()
            .find(|a| a.id == athlete_id)
            .map(|a| a.display_name.as_str())
            .unwrap_or("Athlete");
        Some(format!(
            "Logged Day {} ({} burpees, +{} pts) for {}",
            new_day,
            new_day,
            fmt_num(pts),
            athlete_name
        ))
    };

    let my_athlete_id = user.athlete.as_ref().map(|a| a.id);
    let view = load_challenge_view(db, slug, &today, &athletes, my_athlete_id, flash_msg)
        .await?
        .ok_or_else(|| worker::Error::RustError("Challenge missing".into()))?;
    let default_athlete_id = my_athlete_id
        .or_else(|| athletes.first().map(|a| a.id))
        .unwrap_or(1);

    let tpl = ChallengeBoxPartial {
        c: view,
        can_select_any_athlete: user.is_organizer,
        athletes,
        default_athlete_id,
    };
    render_html(&tpl, 200)
}

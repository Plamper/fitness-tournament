use crate::auth::{
    sign_wrapped_share_token, verify_wrapped_share_token, wrapped_share_secret, AuthUser,
};
use crate::charts::{
    render_sparkline_svg, render_wrapped_category_bars_svg, render_wrapped_hourly_histogram_svg,
    render_wrapped_period_bars_svg,
};
use crate::db::{fmt_num, fmt_rounded, list_athletes, AthleteRow};
use crate::routes::{render_error, render_html, NavContext};
use crate::wrapped::{
    format_duration_secs, format_period_label, list_wrapped_editions, load_athlete_snapshot,
    load_edition_by_slug, ArchetypeInfo, AthleteWrappedPayload, GroupWrappedPayload,
    HallOfFameHighlight, SuperlativeAward,
};
use askama::Template;
use serde::Serialize;
use url::Url;
use worker::{D1Database, Env, Request, Response, Result};

#[derive(Debug, Clone)]
pub struct ArchiveEditionView {
    pub slug: String,
    pub title: String,
    pub subtitle: String,
    pub period_label: String,
    pub status: String,
    pub athlete_count: i64,
}

#[derive(Template)]
#[template(path = "wrapped_archive.html")]
struct WrappedArchiveTemplate {
    nav: NavContext,
    editions: Vec<ArchiveEditionView>,
}

#[derive(Debug, Clone)]
pub struct TopExerciseView {
    pub rank: usize,
    pub name: String,
    pub reps_label: String,
    pub volume_label: String,
    pub points_fmt: String,
    pub pct_of_top: f64,
}

#[derive(Debug, Clone)]
pub struct PeakItemView {
    pub label: String,
    pub summary: String,
    pub points_fmt: String,
}

#[derive(Debug, Clone)]
pub struct PodiumView {
    pub rank: usize,
    pub display_name: String,
    pub points_fmt: String,
    pub wins: usize,
    pub best_streak: i64,
    pub is_me: bool,
}

#[derive(Debug, Clone, Serialize)]
struct ShareCardExercise {
    name: String,
    reps: String,
    volume: String,
    points: String,
}

#[derive(Debug, Clone, Serialize)]
struct ShareCardData {
    title: String,
    period: String,
    athlete: String,
    total_points: String,
    total_sets: usize,
    total_reps: String,
    goals_met: usize,
    wins: usize,
    best_streak: i64,
    rank: usize,
    archetype_title: String,
    archetype_badge: String,
    archetype_tagline: String,
    top_exercises: Vec<ShareCardExercise>,
    favorite_quest: Option<String>,
    favorite_quest_count: usize,
    quests_claimed: usize,
    site_label: String,
}

#[derive(Template)]
#[template(path = "wrapped.html")]
struct WrappedStoryTemplate {
    slug: String,
    title: String,
    subtitle: String,
    period_label: String,
    is_test: bool,
    is_organizer: bool,
    is_shared_view: bool,
    share_url: Option<String>,
    preview_athletes: Vec<AthleteRow>,
    viewed_athlete_id: i64,
    athlete_name: String,
    has_activity: bool,
    has_exercises: bool,
    has_improvement: bool,
    has_peak_day: bool,
    has_clock: bool,
    has_quests_or_hof: bool,

    // Slide 1 & 2: Big numbers
    active_days: usize,
    period_days: usize,
    total_points_raw: i64,
    total_points_fmt: String,
    total_sets: usize,
    total_reps_raw: i64,
    total_reps_fmt: String,
    has_hang: bool,
    total_hang_fmt: String,
    group_share_pct_fmt: String,
    rank_by_points: usize,

    // Slide 3: Consistency & rhythm
    goals_met: usize,
    goal_hit_rate_fmt: String,
    best_streak: i64,
    wins: usize,
    daily_goal_fmt: String,
    period_bars_svg: String,

    // Slide 4: Top exercises
    top_exercises: Vec<TopExerciseView>,

    // Slide 5: Muscle split & style
    category_bars_svg: String,
    weighted_sets: usize,
    max_load_pct_fmt: String,
    favorite_modifier: Option<String>,
    favorite_modifier_sets: usize,
    high_rep_bonuses: usize,

    // Slide 6: Strength glow-up
    pr_count: usize,
    imp_exercise: String,
    imp_is_timed: bool,
    imp_start_fmt: String,
    imp_end_fmt: String,
    imp_delta_fmt: String,
    imp_pct_fmt: String,
    imp_sparkline_svg: String,

    // Slide 7: Peak day
    peak_date: String,
    peak_points_fmt: String,
    peak_multiple_fmt: String,
    peak_items: Vec<PeakItemView>,

    // Slide 8: Workout clock
    peak_hour_label: String,
    favorite_weekday: String,
    hourly_histogram_svg: String,

    // Slide 9: Quests, challenges & HoF
    quests_claimed: usize,
    quest_points_fmt: String,
    favorite_quest: Option<String>,
    favorite_quest_count: usize,
    burpee_days: usize,
    burpee_points_fmt: String,
    hof_highlights: Vec<HallOfFameHighlight>,

    // Slide 10: Archetype
    archetype: ArchetypeInfo,

    // Slide 11: Squad finale
    group_total_points_fmt: String,
    group_total_reps_fmt: String,
    group_total_sets: usize,
    group_total_goals: usize,
    group_active_athletes: usize,
    podium: Vec<PodiumView>,
    superlatives: Vec<SuperlativeAward>,

    // Slide 12: Share card
    share_json: String,
}

fn empty_fallback_athlete(athlete_id: i64, display_name: String) -> AthleteWrappedPayload {
    AthleteWrappedPayload {
        athlete_id,
        display_name,
        total_points: 0.0,
        group_points_share_pct: 0.0,
        rank_by_points: 0,
        total_sets: 0,
        total_reps: 0.0,
        total_hang_secs: 0.0,
        active_days: 0,
        goals_met: 0,
        goal_hit_rate_pct: 0.0,
        wins: 0,
        best_streak: 0,
        period_buckets: vec![],
        top_exercises: vec![],
        categories: vec![],
        weighted_sets: 0,
        max_load_pct_bw: 0.0,
        favorite_modifier: None,
        favorite_modifier_sets: 0,
        high_rep_bonuses: 0,
        pr_count: 0,
        top_improvement: None,
        peak_day: None,
        hourly_counts: vec![0; 24],
        peak_hour: None,
        peak_hour_label: "—".to_string(),
        favorite_weekday: None,
        quests_claimed: 0,
        quest_points: 0.0,
        favorite_quest: None,
        favorite_quest_count: 0,
        burpee_days: 0,
        burpee_points: 0.0,
        hof_highlights: vec![],
        archetype: ArchetypeInfo {
            title: "The Fresh Challenger".to_string(),
            badge: "READY TO LAUNCH".to_string(),
            tagline: "Every legendary streak starts with set number one. Your chapter is up next."
                .to_string(),
            accent: "violet".to_string(),
        },
    }
}

pub async fn get_wrapped_index(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let url: Url = req.url()?;
    let force_archive = url
        .query_pairs()
        .any(|(k, v)| k == "archive" && (v == "1" || v == "true"));

    let all = list_wrapped_editions(db).await?;
    let visible: Vec<_> = all
        .into_iter()
        .filter(|e| user.is_organizer || e.status != "test")
        .collect();

    if !force_archive {
        // Redirect directly to active live edition (or test edition for organizer if none live)
        let target = visible.iter().find(|e| e.status == "live").or_else(|| {
            if user.is_organizer {
                visible.iter().find(|e| e.status == "test")
            } else {
                None
            }
        });
        if let Some(ed) = target {
            let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
            let dest = Url::parse(&format!(
                "{}://{}{}/wrapped/{}",
                url.scheme(),
                url.host_str().unwrap_or("fitness.plamper.org"),
                port,
                ed.slug
            ))
            .map_err(|e| worker::Error::RustError(e.to_string()))?;
            return Response::redirect(dest);
        }
    }

    let editions: Vec<ArchiveEditionView> = visible
        .into_iter()
        .map(|e| ArchiveEditionView {
            slug: e.slug,
            title: e.title,
            subtitle: e.subtitle,
            period_label: format_period_label(&e.period_start, &e.period_end),
            status: e.status,
            athlete_count: e.athlete_count,
        })
        .collect();

    let nav = NavContext::load_for_user(db, user, "wrapped", None).await?;
    let tpl = WrappedArchiveTemplate { nav, editions };
    render_html(&tpl, 200)
}

pub async fn get_wrapped_edition(
    req: Request,
    env: &Env,
    db: &D1Database,
    user: &AuthUser,
    slug: &str,
) -> Result<Response> {
    let Some(edition) = load_edition_by_slug(db, slug).await? else {
        return render_error(
            Some(user),
            404,
            "Wrapped Not Found",
            "This Wrapped review does not exist.",
        );
    };

    if edition.status == "test" && !user.is_organizer {
        return render_error(
            Some(user),
            404,
            "Wrapped Not Found",
            "This Wrapped review is not published yet.",
        );
    }

    let group: GroupWrappedPayload = serde_json::from_str(&edition.group_payload_json)
        .map_err(|e| worker::Error::RustError(format!("Corrupt group wrapped payload: {e}")))?;

    let all_athletes = list_athletes(db, false).await?;
    let url: Url = req.url()?;
    let share_secret = wrapped_share_secret(env);
    let share_param = url
        .query_pairs()
        .find(|(k, _)| k == "share")
        .map(|(_, v)| v.into_owned());

    let shared_athlete_id: Option<i64> = if let Some(ref token) = share_param {
        let verified = share_secret
            .as_deref()
            .and_then(|sec| verify_wrapped_share_token(sec, edition.id, token));
        let Some(aid) = verified else {
            return render_error(
                Some(user),
                403,
                "Invalid Share Link",
                "This Wrapped share link is invalid or does not match this edition.",
            );
        };
        Some(aid)
    } else {
        None
    };

    let requested_as: Option<i64> = if user.is_organizer && shared_athlete_id.is_none() {
        url.query_pairs()
            .find(|(k, _)| k == "as")
            .and_then(|(_, v)| v.parse::<i64>().ok())
    } else {
        None
    };

    let my_athlete_id = user.athlete.as_ref().map(|me| me.id);
    let target_athlete: Option<&AthleteRow> = shared_athlete_id
        .and_then(|id| all_athletes.iter().find(|a| a.id == id))
        .or_else(|| requested_as.and_then(|id| all_athletes.iter().find(|a| a.id == id)))
        .or_else(|| my_athlete_id.and_then(|me_id| all_athletes.iter().find(|a| a.id == me_id)))
        .or_else(|| {
            if user.is_organizer {
                group
                    .podium
                    .first()
                    .and_then(|p| all_athletes.iter().find(|a| a.id == p.athlete_id))
                    .or_else(|| all_athletes.first())
            } else {
                None
            }
        });

    let Some(target) = target_athlete else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Your account is not linked to an athlete profile yet. Ask an organizer to link your account in Admin Console.",
        );
    };

    let is_shared_view = shared_athlete_id.is_some() && my_athlete_id != Some(target.id);
    let is_own_wrapped = my_athlete_id == Some(target.id);
    let share_url = if edition.status != "test" && is_own_wrapped {
        share_secret.as_deref().and_then(|sec| {
            let token = sign_wrapped_share_token(sec, edition.id, target.id).ok()?;
            let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
            Some(format!(
                "{}://{}{}/wrapped/{}?share={}",
                url.scheme(),
                url.host_str().unwrap_or("fitness.plamper.org"),
                port,
                edition.slug,
                token
            ))
        })
    } else {
        None
    };

    let athlete = load_athlete_snapshot(db, edition.id, target.id)
        .await?
        .unwrap_or_else(|| empty_fallback_athlete(target.id, target.display_name.clone()));

    let period_label = format_period_label(&edition.period_start, &edition.period_end);

    let period_bars_svg = render_wrapped_period_bars_svg(&athlete.period_buckets);
    let category_bars_svg = render_wrapped_category_bars_svg(&athlete.categories);
    let hourly_histogram_svg = render_wrapped_hourly_histogram_svg(&athlete.hourly_counts);

    let top_exercises: Vec<TopExerciseView> = athlete
        .top_exercises
        .iter()
        .enumerate()
        .map(|(i, ex)| {
            let reps_label = if ex.is_hang {
                format_duration_secs(ex.total_reps)
            } else {
                format!("{} reps", fmt_rounded(ex.total_reps))
            };
            let volume_label = format!("{reps_label} · {} sets", ex.sets);
            TopExerciseView {
                rank: i + 1,
                name: ex.name.clone(),
                reps_label,
                volume_label,
                points_fmt: fmt_rounded(ex.points),
                pct_of_top: ex.pct_of_top,
            }
        })
        .collect();

    let (
        has_improvement,
        imp_exercise,
        imp_is_timed,
        imp_start_fmt,
        imp_end_fmt,
        imp_delta_fmt,
        imp_pct_fmt,
        imp_sparkline_svg,
    ) = match &athlete.top_improvement {
        Some(imp) => (
            true,
            imp.exercise.clone(),
            imp.exercise.eq_ignore_ascii_case("Hang (sec)")
                || imp.exercise.to_ascii_lowercase().ends_with("(sec)"),
            fmt_num(imp.start_max),
            fmt_num(imp.end_max),
            fmt_num(imp.delta),
            fmt_rounded(imp.pct_gain),
            render_sparkline_svg(&imp.spark_points),
        ),
        None => (
            false,
            String::new(),
            false,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ),
    };

    let (has_peak_day, peak_date, peak_points_fmt, peak_multiple_fmt, peak_items) =
        match &athlete.peak_day {
            Some(pd) => (
                true,
                pd.date.clone(),
                fmt_rounded(pd.points),
                format!("{:.1}×", pd.multiple_of_goal),
                pd.top_items
                    .iter()
                    .map(|it| PeakItemView {
                        label: it.label.clone(),
                        summary: it.summary.clone(),
                        points_fmt: fmt_rounded(it.points),
                    })
                    .collect(),
            ),
            None => (false, String::new(), String::new(), String::new(), vec![]),
        };

    let has_clock = athlete.hourly_counts.iter().any(|&c| c > 0);
    let has_quests_or_hof =
        athlete.quests_claimed > 0 || athlete.burpee_days > 0 || !athlete.hof_highlights.is_empty();

    let podium: Vec<PodiumView> = group
        .podium
        .iter()
        .take(5)
        .map(|p| PodiumView {
            rank: p.rank,
            display_name: p.display_name.clone(),
            points_fmt: fmt_rounded(p.total_points),
            wins: p.wins,
            best_streak: p.best_streak,
            is_me: p.athlete_id == athlete.athlete_id,
        })
        .collect();

    let share_data = ShareCardData {
        title: edition.title.clone(),
        period: period_label.clone(),
        athlete: athlete.display_name.clone(),
        total_points: fmt_rounded(athlete.total_points),
        total_sets: athlete.total_sets,
        total_reps: fmt_rounded(athlete.total_reps),
        goals_met: athlete.goals_met,
        wins: athlete.wins,
        best_streak: athlete.best_streak,
        rank: athlete.rank_by_points,
        archetype_title: athlete.archetype.title.clone(),
        archetype_badge: athlete.archetype.badge.clone(),
        archetype_tagline: athlete.archetype.tagline.clone(),
        top_exercises: top_exercises
            .iter()
            .map(|e| ShareCardExercise {
                name: e.name.clone(),
                reps: e.reps_label.clone(),
                volume: e.volume_label.clone(),
                points: e.points_fmt.clone(),
            })
            .collect(),
        favorite_quest: athlete.favorite_quest.clone(),
        favorite_quest_count: athlete.favorite_quest_count,
        quests_claimed: athlete.quests_claimed,
        site_label: "fitness.plamper.org".to_string(),
    };
    // Escape `<` so JSON inside `<script type="application/json">` cannot break out of the tag
    let share_json = serde_json::to_string(&share_data)
        .unwrap_or_else(|_| "{}".to_string())
        .replace('<', "\\u003c");

    let preview_athletes = if user.is_organizer {
        all_athletes
    } else {
        vec![]
    };

    let tpl = WrappedStoryTemplate {
        slug: edition.slug,
        title: edition.title,
        subtitle: edition.subtitle,
        period_label,
        is_test: edition.status == "test",
        is_organizer: user.is_organizer,
        is_shared_view,
        share_url,
        preview_athletes,
        viewed_athlete_id: athlete.athlete_id,
        athlete_name: athlete.display_name,
        has_activity: athlete.active_days > 0 || athlete.total_points > 0.0,
        has_exercises: !top_exercises.is_empty(),
        has_improvement,
        has_peak_day,
        has_clock,
        has_quests_or_hof,

        active_days: athlete.active_days,
        period_days: group.period_days,
        total_points_raw: athlete.total_points.round().max(0.0) as i64,
        total_points_fmt: fmt_rounded(athlete.total_points),
        total_sets: athlete.total_sets,
        total_reps_raw: athlete.total_reps.round().max(0.0) as i64,
        total_reps_fmt: fmt_rounded(athlete.total_reps),
        has_hang: athlete.total_hang_secs > 0.0,
        total_hang_fmt: format_duration_secs(athlete.total_hang_secs),
        group_share_pct_fmt: fmt_rounded(athlete.group_points_share_pct),
        rank_by_points: athlete.rank_by_points,

        goals_met: athlete.goals_met,
        goal_hit_rate_fmt: fmt_rounded(athlete.goal_hit_rate_pct),
        best_streak: athlete.best_streak,
        wins: athlete.wins,
        daily_goal_fmt: fmt_rounded(group.daily_goal),
        period_bars_svg,

        top_exercises,

        category_bars_svg,
        weighted_sets: athlete.weighted_sets,
        max_load_pct_fmt: fmt_num(athlete.max_load_pct_bw),
        favorite_modifier: athlete.favorite_modifier,
        favorite_modifier_sets: athlete.favorite_modifier_sets,
        high_rep_bonuses: athlete.high_rep_bonuses,

        pr_count: athlete.pr_count,
        imp_exercise,
        imp_is_timed,
        imp_start_fmt,
        imp_end_fmt,
        imp_delta_fmt,
        imp_pct_fmt,
        imp_sparkline_svg,

        peak_date,
        peak_points_fmt,
        peak_multiple_fmt,
        peak_items,

        peak_hour_label: athlete.peak_hour_label,
        favorite_weekday: athlete.favorite_weekday.unwrap_or_else(|| "—".to_string()),
        hourly_histogram_svg,

        quests_claimed: athlete.quests_claimed,
        quest_points_fmt: fmt_rounded(athlete.quest_points),
        favorite_quest: athlete.favorite_quest,
        favorite_quest_count: athlete.favorite_quest_count,
        burpee_days: athlete.burpee_days,
        burpee_points_fmt: fmt_rounded(athlete.burpee_points),
        hof_highlights: athlete.hof_highlights,

        archetype: athlete.archetype,

        group_total_points_fmt: fmt_rounded(group.total_points),
        group_total_reps_fmt: fmt_rounded(group.total_reps),
        group_total_sets: group.total_sets,
        group_total_goals: group.total_goals_met,
        group_active_athletes: group.active_athletes_count,
        podium,
        superlatives: group.superlatives,

        share_json,
    };

    render_html(&tpl, 200)
}

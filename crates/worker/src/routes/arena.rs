use crate::auth::AuthUser;
use crate::db::{list_athletes, today_berlin};
use crate::routes::{render_error, render_html_with_oob_and_trigger};
use askama::Template;
use fitness_arena::service::{cast_card, get_arena_state_snapshot, pick_loadout, update_cosmetics};
use fitness_arena::{ArenaHofRunView, ArenaStateSnapshot, CosmeticsView};
use std::collections::HashMap;
use worker::{D1Database, Headers, Request, Response, Result};

#[derive(Debug, Clone)]
pub struct ArenaBossView {
    pub name: String,
    pub weakness_label: String,
    pub intent_label: String,
    pub hp: i64,
    pub max_hp: i64,
    pub hp_pct: f64,
    pub hp_fmt: String,
    pub max_hp_fmt: String,
    pub armor_segments: u8,
    pub phase: i64,
    pub phase_shield_active: bool,
    pub vulnerable_active: bool,
    pub status: String,
    pub slayer_name: Option<String>,
    pub mvp_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ArenaTeamView {
    pub hp_fmt: String,
    pub max_hp_fmt: String,
    pub hp_pct: f64,
    pub daily_block_fmt: String,
    pub cursed_active: bool,
}

#[derive(Debug, Clone)]
pub struct ArenaCardSlotView {
    pub card_id: String,
    pub short_name: String,
    pub status: String,
    pub condition_hint: String,
}

#[derive(Debug, Clone)]
pub struct ArenaLoadoutView {
    pub cards: Vec<ArenaCardSlotView>,
}

#[derive(Debug, Clone)]
pub struct ArenaCardPoolView {
    pub card_id: String,
    pub short_name: String,
    pub kind_label: String,
    pub description: String,
    pub condition_hint: String,
}

#[derive(Debug, Clone)]
pub struct ArenaStateView {
    pub boss: ArenaBossView,
    pub team: ArenaTeamView,
    pub my_loadout: Option<ArenaLoadoutView>,
    pub card_pool: Vec<ArenaCardPoolView>,
}

impl ArenaStateView {
    pub fn from_snapshot(s: &ArenaStateSnapshot) -> Self {
        let mvp_name = s.party.iter().find(|p| p.is_mvp).map(|p| p.name.clone());

        let boss = ArenaBossView {
            name: s.boss.name.clone(),
            weakness_label: s.boss.weakness_label.clone(),
            intent_label: s.boss.intent_label.clone(),
            hp: s.boss.hp,
            max_hp: s.boss.max_hp,
            hp_pct: s.boss.hp_pct(),
            hp_fmt: format_commas(s.boss.hp.max(0)),
            max_hp_fmt: format_commas(s.boss.max_hp.max(0)),
            armor_segments: s.boss.armor_segments,
            phase: s.boss.phase,
            phase_shield_active: s.boss.daily_shield_locked,
            vulnerable_active: s.boss.is_vulnerable,
            status: s.boss.status.clone(),
            slayer_name: s.boss.slayer_name.clone(),
            mvp_name,
        };

        let team = ArenaTeamView {
            hp_fmt: format_commas(s.team.hp.max(0)),
            max_hp_fmt: format_commas(s.team.max_hp.max(0)),
            hp_pct: s.team.hp_pct(),
            daily_block_fmt: format_commas(s.team.daily_block.max(0)),
            cursed_active: s.boss.is_cursed,
        };

        let my_loadout = s.my_loadout.as_ref().map(|lo| ArenaLoadoutView {
            cards: lo
                .cards
                .iter()
                .map(|c| ArenaCardSlotView {
                    card_id: c.card_id.clone(),
                    short_name: c.short_name.clone(),
                    status: c.status.clone(),
                    condition_hint: c.condition_hint.clone(),
                })
                .collect(),
        });

        let card_pool = s
            .card_pool
            .iter()
            .map(|c| ArenaCardPoolView {
                card_id: c.id.clone(),
                short_name: c.short_name.clone(),
                kind_label: card_kind_label(&c.id).to_string(),
                description: c.description.clone(),
                condition_hint: c.condition_hint.clone(),
            })
            .collect();

        Self {
            boss,
            team,
            my_loadout,
            card_pool,
        }
    }
}

fn card_kind_label(card_id: &str) -> &'static str {
    match card_id {
        "executioner" => "FINISHER",
        "muscle_failure" => "FATIGUE",
        "allrounder" => "COMBO",
        "gauntlet" => "DUEL",
        "mirror_trap" => "TRAP / BLOCK",
        "ambush" => "COMEBACK",
        _ => "TACTICAL",
    }
}

#[derive(Debug, Clone)]
pub struct ArmoryOptionView {
    pub id: String,
    pub label: String,
    pub icon_path: String,
    pub unlocked: bool,
    pub unlock_hint: String,
}

#[derive(Debug, Clone)]
pub struct TitleOptionView {
    pub id: String,
    pub label: String,
    pub source: String,
    pub unlocked: bool,
    pub unlock_hint: String,
}

#[derive(Debug, Clone)]
pub struct ProfileCosmeticsView {
    pub athlete_id: i64,
    pub can_edit: bool,
    pub equipped_armor_id: String,
    pub equipped_weapon_id: String,
    pub equipped_shield_id: String,
    pub equipped_fx_id: String,
    pub equipped_title_id: String,
    pub equipped_title_label: Option<String>,
    pub armors: Vec<ArmoryOptionView>,
    pub weapons: Vec<ArmoryOptionView>,
    pub shields: Vec<ArmoryOptionView>,
    pub fx_options: Vec<ArmoryOptionView>,
    pub titles: Vec<TitleOptionView>,
}

impl ProfileCosmeticsView {
    pub fn from_dto(c: &CosmeticsView) -> Self {
        let map_item = |it: &fitness_arena::CatalogItemView| ArmoryOptionView {
            id: it.id.clone(),
            label: it.label.clone(),
            icon_path: it.icon.clone(),
            unlocked: it.unlocked,
            unlock_hint: it.unlock_hint.clone().unwrap_or_default(),
        };

        Self {
            athlete_id: c.athlete_id,
            can_edit: c.can_edit,
            equipped_armor_id: c.equipped_armor.clone(),
            equipped_weapon_id: c.equipped_weapon.clone(),
            equipped_shield_id: c.equipped_shield.clone(),
            equipped_fx_id: c.equipped_fx.clone(),
            equipped_title_id: c.equipped_title_id.clone().unwrap_or_default(),
            equipped_title_label: c.equipped_title_label.clone(),
            armors: c.armors.iter().map(map_item).collect(),
            weapons: c.weapons.iter().map(map_item).collect(),
            shields: c.shields.iter().map(map_item).collect(),
            fx_options: c.fx_list.iter().map(map_item).collect(),
            titles: c
                .titles
                .iter()
                .map(|t| TitleOptionView {
                    id: t.id.clone(),
                    label: t.label.clone(),
                    source: t.source.to_ascii_uppercase(),
                    unlocked: true,
                    unlock_hint: t.source_detail.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArenaHofRunDisplayView {
    pub boss_name: String,
    pub week_key: String,
    pub achieved_date: String,
    pub mvp: Option<String>,
    pub slayer: Option<String>,
    pub shieldwall: Option<String>,
}

impl ArenaHofRunDisplayView {
    pub fn from_hof_dto(r: &ArenaHofRunView) -> Self {
        let mut mvp = None;
        let mut slayer = None;
        let mut shieldwall = None;
        for t in &r.trophies {
            match t.title_kind.as_str() {
                "mvp" => mvp = Some(t.athlete_name.clone()),
                "slayer" => slayer = Some(t.athlete_name.clone()),
                "shieldwall" => shieldwall = Some(t.athlete_name.clone()),
                _ => {}
            }
        }
        Self {
            boss_name: r.boss_name.clone(),
            week_key: r.week_key.clone(),
            achieved_date: r.achieved_date.clone(),
            mvp,
            slayer,
            shieldwall,
        }
    }
}

#[derive(Template)]
#[template(path = "partials/arena_cards_bar.html")]
struct ArenaCardsBarPartial {
    arena_state: ArenaStateView,
}

#[derive(Template)]
#[template(path = "partials/profile_armory.html")]
struct ProfileArmoryPartial {
    cosmetics: ProfileCosmeticsView,
}

pub fn format_commas(n: i64) -> String {
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    let len = s.len();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn escape_json_for_script_tag(json: &str) -> String {
    json.replace("</", "<\\/")
}

pub fn escape_json_for_header(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for ch in json.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

pub fn escape_html_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn render_toast_oob(msg: &str, kind: &str) -> String {
    let escaped = escape_html_text(msg);
    format!(
        "<div id=\"global-log-toast\" class=\"global-log-toast is-visible\" aria-live=\"polite\" hx-swap-oob=\"outerHTML\">\
         <div class=\"notice notice-{kind}\">{escaped}</div>\
         </div>"
    )
}

pub fn render_arena_cards_bar_html(state: &ArenaStateSnapshot) -> Result<String> {
    let tpl = ArenaCardsBarPartial {
        arena_state: ArenaStateView::from_snapshot(state),
    };
    tpl.render()
        .map_err(|e| worker::Error::RustError(format!("Template render error: {e}")))
}

pub fn render_arena_cards_bar_oob(state: &ArenaStateSnapshot) -> Result<String> {
    let html = render_arena_cards_bar_html(state)?;
    Ok(html.replacen(
        "id=\"arena-cards-bar\"",
        "id=\"arena-cards-bar\" hx-swap-oob=\"outerHTML\"",
        1,
    ))
}

pub async fn get_arena_state(req: Request, db: &D1Database, user: &AuthUser) -> Result<Response> {
    let url = req.url()?;
    let after_event_id = url
        .query_pairs()
        .find(|(k, _)| k == "after_event_id")
        .and_then(|(_, v)| v.parse::<i64>().ok());
    let today = today_berlin();
    let my_id = user.athlete.as_ref().map(|a| a.id);
    let state = get_arena_state_snapshot(db, my_id, &today, after_event_id).await?;
    let mut resp = Response::from_json(&state)?;
    let headers = Headers::new();
    headers.set("Content-Type", "application/json; charset=utf-8")?;
    headers.set("Cache-Control", "no-store")?;
    resp = resp.with_headers(headers);
    Ok(resp)
}

pub async fn post_arena_loadout(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let Some(me) = user.athlete.as_ref() else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Link your Kanidm account to an athlete profile to pick Arena cards.",
        );
    };

    let body = req.text().await.unwrap_or_default();
    let mut selected: Vec<String> = Vec::new();
    let mut card_1: Option<String> = None;
    let mut card_2: Option<String> = None;
    for (k, v) in url::form_urlencoded::parse(body.as_bytes()).into_owned() {
        let trimmed = v.trim().to_string();
        if trimmed.is_empty() {
            continue;
        }
        match k.as_str() {
            "card_ids" | "cards" => {
                if !selected.contains(&trimmed) {
                    selected.push(trimmed);
                }
            }
            "card_1" => card_1 = Some(trimmed),
            "card_2" => card_2 = Some(trimmed),
            _ => {}
        }
    }

    let (c1, c2) = match (card_1, card_2) {
        (Some(a), Some(b)) => (a, b),
        _ if selected.len() == 2 => (selected[0].clone(), selected[1].clone()),
        _ => {
            let today = today_berlin();
            let snapshot = get_arena_state_snapshot(db, Some(me.id), &today, None).await?;
            let tpl = ArenaCardsBarPartial {
                arena_state: ArenaStateView::from_snapshot(&snapshot),
            };
            let oob = render_toast_oob("Please select exactly 2 tactical cards.", "error");
            return render_html_with_oob_and_trigger(&tpl, &oob, None, 200);
        }
    };

    let today = today_berlin();
    match pick_loadout(db, me.id, &today, &c1, &c2).await? {
        Ok(state) => {
            let trigger = escape_json_for_header(
                &serde_json::json!({
                    "arena:sync": { "state": &state },
                })
                .to_string(),
            );
            let tpl = ArenaCardsBarPartial {
                arena_state: ArenaStateView::from_snapshot(&state),
            };
            let oob = render_toast_oob("Weekly Arena loadout locked in!", "ok");
            render_html_with_oob_and_trigger(&tpl, &oob, Some(&trigger), 200)
        }
        Err(msg) => {
            let snapshot = get_arena_state_snapshot(db, Some(me.id), &today, None).await?;
            let tpl = ArenaCardsBarPartial {
                arena_state: ArenaStateView::from_snapshot(&snapshot),
            };
            let oob = render_toast_oob(&msg, "error");
            render_html_with_oob_and_trigger(&tpl, &oob, None, 200)
        }
    }
}

pub async fn post_arena_cast_card(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let Some(me) = user.athlete.as_ref() else {
        return render_error(
            Some(user),
            403,
            "Profile Not Linked",
            "Link your Kanidm account to an athlete profile to cast Arena cards.",
        );
    };

    let body = req.text().await.unwrap_or_default();
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let card_id = form.get("card_id").map(|s| s.trim()).unwrap_or("");

    let today = today_berlin();
    match cast_card(db, me.id, &today, card_id).await? {
        Ok((state, msg)) => {
            let trigger = escape_json_for_header(
                &serde_json::json!({
                    "arena:sync": { "state": &state },
                })
                .to_string(),
            );
            let tpl = ArenaCardsBarPartial {
                arena_state: ArenaStateView::from_snapshot(&state),
            };
            let oob = render_toast_oob(&msg, "ok");
            render_html_with_oob_and_trigger(&tpl, &oob, Some(&trigger), 200)
        }
        Err(msg) => {
            let snapshot = get_arena_state_snapshot(db, Some(me.id), &today, None).await?;
            let tpl = ArenaCardsBarPartial {
                arena_state: ArenaStateView::from_snapshot(&snapshot),
            };
            let oob = render_toast_oob(&msg, "error");
            render_html_with_oob_and_trigger(&tpl, &oob, None, 200)
        }
    }
}

pub async fn post_arena_cosmetics(
    mut req: Request,
    db: &D1Database,
    user: &AuthUser,
) -> Result<Response> {
    let body = req.text().await.unwrap_or_default();
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();

    let athlete_id = form
        .get("athlete_id")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .or_else(|| user.athlete.as_ref().map(|a| a.id))
        .unwrap_or(0);

    let is_own = user.athlete.as_ref().map(|a| a.id) == Some(athlete_id);
    if !user.is_organizer && !is_own {
        return render_error(
            Some(user),
            403,
            "Forbidden",
            "You can only customize your own Arena gear and title.",
        );
    }

    let display_name = if let Some(me) = user.athlete.as_ref().filter(|a| a.id == athlete_id) {
        me.display_name.clone()
    } else {
        let athletes = list_athletes(db, false).await?;
        let Some(target) = athletes.into_iter().find(|a| a.id == athlete_id) else {
            return render_error(Some(user), 404, "Not Found", "Athlete not found.");
        };
        target.display_name
    };

    let armor = form
        .get("armor_id")
        .or_else(|| form.get("armor"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("squire");
    let weapon = form
        .get("weapon_id")
        .or_else(|| form.get("weapon"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("broadsword");
    let shield = form
        .get("shield_id")
        .or_else(|| form.get("shield"))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("iron");
    let fx_id = form
        .get("fx_id")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("default_strike");
    let title_id = form
        .get("title_id")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    let today = today_berlin();
    match update_cosmetics(
        db,
        athlete_id,
        &display_name,
        &today,
        armor,
        weapon,
        shield,
        fx_id,
        title_id,
    )
    .await?
    {
        Ok(view) => {
            let tpl = ProfileArmoryPartial {
                cosmetics: ProfileCosmeticsView::from_dto(&view),
            };
            let oob = render_toast_oob("Saved Arena gear & title!", "ok");
            render_html_with_oob_and_trigger(&tpl, &oob, None, 200)
        }
        Err(msg) => {
            let view = fitness_arena::service::load_profile_cosmetics(
                db,
                athlete_id,
                &display_name,
                true,
                &today,
            )
            .await?;
            let tpl = ProfileArmoryPartial {
                cosmetics: ProfileCosmeticsView::from_dto(&view),
            };
            let oob = render_toast_oob(&msg, "error");
            render_html_with_oob_and_trigger(&tpl, &oob, None, 200)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_commas() {
        assert_eq!(format_commas(0), "0");
        assert_eq!(format_commas(42), "42");
        assert_eq!(format_commas(999), "999");
        assert_eq!(format_commas(1000), "1,000");
        assert_eq!(format_commas(10000), "10,000");
        assert_eq!(format_commas(1_234_567), "1,234,567");
        assert_eq!(format_commas(-1250), "-1,250");
    }

    #[test]
    fn test_escape_helpers() {
        assert_eq!(
            escape_json_for_script_tag(r#"{"x":"</script>"}"#),
            r#"{"x":"<\/script>"}"#
        );
        assert_eq!(escape_json_for_header("a"), "a");
        assert_eq!(escape_json_for_header("ü"), "\\u00fc");
        assert_eq!(
            escape_html_text("<b>&'\"</b>"),
            "&lt;b&gt;&amp;&#39;&quot;&lt;/b&gt;"
        );
    }
}

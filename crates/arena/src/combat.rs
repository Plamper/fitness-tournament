use crate::bosses::{roll_next_intent, BossConfig, BossIntent};
use crate::cards::NextSetBuff;
use std::collections::HashMap;

pub fn compute_dynamic_boss_hp(weekly_point_totals: &[f64]) -> i64 {
    let positives: Vec<f64> = weekly_point_totals
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v > 0.0)
        .collect();
    if positives.is_empty() {
        return 10_000;
    }
    let avg = positives.iter().sum::<f64>() / (positives.len() as f64);
    let scaled = avg * 1.05;
    let rounded = (scaled / 500.0).round() * 500.0;
    (rounded as i64).clamp(5_000, 150_000)
}

pub fn compute_max_armor(max_hp: i64) -> i64 {
    ((max_hp.max(0) as f64) * 0.20).round() as i64
}

pub fn armor_segments(armor: i64, max_armor: i64) -> u8 {
    if armor <= 0 {
        return 0;
    }
    let denom = max_armor.max(1) as f64;
    ((armor as f64 / denom) * 4.0).ceil().clamp(1.0, 4.0) as u8
}

pub fn daily_damage_cap(max_hp: i64) -> i64 {
    ((max_hp.max(0) as f64) * 0.34).ceil() as i64
}

pub fn phase_floor_hp(max_hp: i64, phase: i64) -> i64 {
    match phase {
        1 => ((max_hp.max(0) as f64) * 0.66).ceil() as i64,
        2 => ((max_hp.max(0) as f64) * 0.33).ceil() as i64,
        _ => 0,
    }
}

pub fn stamina_multiplier(one_indexed_set_today: usize, reset_stamina: bool) -> f64 {
    if reset_stamina {
        return 1.0;
    }
    match one_indexed_set_today {
        0..=3 => 1.0,
        4..=6 => 0.6,
        _ => 0.25,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaActionKind {
    Attack,
    Block,
    ArmorBreak,
}

pub fn classify_action(exercise_tags: &[String], runtime_tags: &[String]) -> ArenaActionKind {
    let has_any = |needles: &[&str]| {
        exercise_tags
            .iter()
            .chain(runtime_tags.iter())
            .any(|t| needles.iter().any(|n| t.eq_ignore_ascii_case(n)))
    };

    if has_any(&["core", "isometric", "cardio"]) {
        ArenaActionKind::Block
    } else if has_any(&["legs", "heavy"]) {
        ArenaActionKind::ArmorBreak
    } else {
        ArenaActionKind::Attack
    }
}

fn matches_weakness(
    exercise_tags: &[String],
    runtime_tags: &[String],
    weakness_tags: &[&str],
) -> bool {
    exercise_tags
        .iter()
        .chain(runtime_tags.iter())
        .any(|t| weakness_tags.iter().any(|w| t.eq_ignore_ascii_case(w)))
}

fn has_tag(exercise_tags: &[String], runtime_tags: &[String], needle: &str) -> bool {
    exercise_tags
        .iter()
        .chain(runtime_tags.iter())
        .any(|t| t.eq_ignore_ascii_case(needle))
}

#[derive(Debug, Clone)]
pub struct SetCombatInput<'a> {
    pub boss: &'a BossConfig,
    pub hp: i64,
    pub max_hp: i64,
    pub armor: i64,
    pub max_armor: i64,
    pub phase: i64,
    pub daily_damage_dealt: i64,
    pub daily_shield_locked: bool,
    pub is_vulnerable_today: bool,
    pub is_cursed: bool,
    pub active_athletes_today: usize,
    pub sets_logged_before_today: usize,
    pub sets: i64,
    pub per_set_points: f64,
    pub exercise_tags: &'a [String],
    pub runtime_tags: &'a [String],
    pub is_pr: bool,
    pub next_set_buff: Option<NextSetBuff>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SetCombatOutcome {
    pub primary_action_type: &'static str,
    pub action_kind: ArenaActionKind,
    pub hp_damage: i64,
    pub armor_damage: i64,
    pub block_gained: i64,
    pub impact: i64,
    pub overflow_to_block: i64,
    pub armor_broken: bool,
    pub shield_triggered: bool,
    pub killed: bool,
    pub vulnerable_triggered: bool,
    pub is_crit: bool,
    pub theme_bonus_applied: bool,
    pub next_hp: i64,
    pub next_armor: i64,
    pub next_daily_damage_dealt: i64,
    pub next_daily_shield_locked: bool,
    pub next_is_vulnerable_today: bool,
    pub next_buff: Option<NextSetBuff>,
}

pub fn resolve_sets_combat(input: SetCombatInput<'_>) -> SetCombatOutcome {
    let action_kind = classify_action(input.exercise_tags, input.runtime_tags);
    let theme_bonus_applied = matches_weakness(
        input.exercise_tags,
        input.runtime_tags,
        input.boss.weakness_tags,
    );
    let heavy_tag = has_tag(input.exercise_tags, input.runtime_tags, "heavy");
    let daily_cap = daily_damage_cap(input.max_hp);
    let floor_hp = phase_floor_hp(input.max_hp, input.phase);

    let mut hp = input.hp.max(0);
    let mut armor = input.armor.max(0);
    let mut daily_damage_dealt = input.daily_damage_dealt.max(0);
    let mut daily_shield_locked = input.daily_shield_locked;
    let mut is_vulnerable = input.is_vulnerable_today;
    let mut buff = input.next_set_buff;

    let mut total_hp_damage = 0_i64;
    let mut total_armor_damage = 0_i64;
    let mut total_block = 0_i64;
    let mut total_overflow_to_block = 0_i64;
    let mut armor_broken = false;
    let mut shield_triggered = false;
    let mut killed = false;
    let mut vulnerable_triggered = false;
    let is_crit = input.is_pr;

    let synergy_mult = if input.active_athletes_today >= 3 {
        1.10
    } else {
        1.0
    };
    let curse_mult = if input.is_cursed { 0.85 } else { 1.0 };
    let pr_mult = if input.is_pr { 1.5 } else { 1.0 };
    let theme_mult = if theme_bonus_applied {
        input.boss.theme_bonus_mult
    } else {
        1.0
    };

    let set_count = input.sets.max(0) as usize;
    let base_pts = input.per_set_points.max(0.0);

    for i in 0..set_count {
        if hp <= 0 {
            break;
        }
        let one_indexed = input.sets_logged_before_today + i + 1;

        let (buff_mult, reset_stamina, ignore_armor, execute_below_pct) = match buff.as_mut() {
            Some(b) if b.charges_left > 0 => {
                let vals = (
                    b.dmg_mult,
                    b.reset_stamina,
                    b.ignore_armor,
                    b.execute_below_pct,
                );
                b.charges_left -= 1;
                vals
            }
            _ => (1.0, false, false, None),
        };
        if buff.as_ref().is_some_and(|b| b.charges_left == 0) {
            buff = None;
        }

        let stamina_mult = stamina_multiplier(one_indexed, reset_stamina);
        let base_impact = base_pts * stamina_mult * synergy_mult * curse_mult * pr_mult * buff_mult;
        let vuln_mult = if is_vulnerable { 1.25 } else { 1.0 };

        let mut candidate_hp_dmg = 0.0_f64;

        match action_kind {
            ArenaActionKind::Block => {
                let gained = (base_impact * theme_mult).round() as i64;
                total_block += gained.max(0);
                if theme_bonus_applied {
                    candidate_hp_dmg = base_impact * 0.5 * vuln_mult;
                }
            }
            ArenaActionKind::ArmorBreak => {
                let raw_dmg = base_impact * theme_mult * vuln_mult;
                if armor > 0 {
                    let eff_armor_dmg = (raw_dmg * 1.5).round() as i64;
                    if eff_armor_dmg >= armor {
                        let consumed_armor = armor;
                        let leftover_scaled = (eff_armor_dmg - armor) as f64 / 1.5;
                        armor = 0;
                        total_armor_damage += consumed_armor;
                        armor_broken = true;
                        if !is_vulnerable {
                            is_vulnerable = true;
                            vulnerable_triggered = true;
                        }
                        candidate_hp_dmg = leftover_scaled;
                    } else {
                        armor -= eff_armor_dmg;
                        total_armor_damage += eff_armor_dmg;
                    }
                } else {
                    candidate_hp_dmg = raw_dmg;
                }
                if heavy_tag && !is_vulnerable {
                    is_vulnerable = true;
                    vulnerable_triggered = true;
                }
            }
            ArenaActionKind::Attack => {
                let armor_mitigation = if armor > 0 && !ignore_armor {
                    0.80
                } else {
                    1.0
                };
                candidate_hp_dmg = base_impact * theme_mult * vuln_mult * armor_mitigation;
                if heavy_tag && !is_vulnerable {
                    is_vulnerable = true;
                    vulnerable_triggered = true;
                }
            }
        }

        let mut dmg_i64 = candidate_hp_dmg.round().max(0.0) as i64;

        // Executioner finish check (Phase 3 only, not shield-locked)
        if let Some(thresh) = execute_below_pct {
            if hp > 0
                && !daily_shield_locked
                && input.phase >= 3
                && input.max_hp > 0
                && (hp as f64 / input.max_hp as f64) < thresh
            {
                dmg_i64 = hp;
            }
        }

        if dmg_i64 > 0 {
            if daily_shield_locked {
                total_overflow_to_block += dmg_i64;
                total_block += dmg_i64;
            } else {
                let room_floor = (hp - floor_hp).max(0);
                let room_cap = (daily_cap - daily_damage_dealt).max(0);
                let allowed = room_floor.min(room_cap);
                let applied = dmg_i64.min(allowed);
                let overflow = dmg_i64 - applied;

                hp -= applied;
                daily_damage_dealt += applied;
                total_hp_damage += applied;

                if overflow > 0 {
                    total_overflow_to_block += overflow;
                    total_block += overflow;
                    if hp <= floor_hp || daily_damage_dealt >= daily_cap {
                        daily_shield_locked = true;
                        shield_triggered = true;
                    }
                } else if hp > 0 && (hp <= floor_hp || daily_damage_dealt >= daily_cap) {
                    daily_shield_locked = true;
                    shield_triggered = true;
                }

                if hp <= 0 {
                    hp = 0;
                    killed = true;
                    break;
                }
            }
        }
    }

    let primary_action_type = if killed {
        "kill"
    } else if armor_broken {
        "armor_break"
    } else if is_crit && total_hp_damage > 0 {
        "crit"
    } else if total_hp_damage == 0 && total_block > 0 {
        "block"
    } else {
        "hit"
    };

    let impact = total_hp_damage + total_armor_damage + total_block;

    SetCombatOutcome {
        primary_action_type,
        action_kind,
        hp_damage: total_hp_damage,
        armor_damage: total_armor_damage,
        block_gained: total_block,
        impact,
        overflow_to_block: total_overflow_to_block,
        armor_broken,
        shield_triggered,
        killed,
        vulnerable_triggered,
        is_crit,
        theme_bonus_applied,
        next_hp: hp,
        next_armor: armor,
        next_daily_damage_dealt: daily_damage_dealt,
        next_daily_shield_locked: daily_shield_locked,
        next_is_vulnerable_today: is_vulnerable,
        next_buff: buff,
    }
}

#[derive(Debug, Clone)]
pub struct DuelEntry {
    pub challenger_id: i64,
    pub target_id: i64,
}

#[derive(Debug, Clone)]
pub struct DuelResolution {
    pub challenger_id: i64,
    pub target_id: i64,
    pub winner_id: i64,
    pub loser_id: i64,
    pub reflected_by_mirror: bool,
    pub stolen_amount: i64,
}

#[derive(Debug, Clone)]
pub struct MidnightTurnInput {
    pub run_id: i64,
    pub next_ymd: String,
    pub max_hp: i64,
    pub max_armor: i64,
    pub phase: i64,
    pub armor: i64,
    pub daily_shield_locked: bool,
    pub team_hp: i64,
    pub team_max_hp: i64,
    pub daily_block: i64,
    pub intent: BossIntent,
    pub is_cursed: bool,
    pub daily_contributions: HashMap<i64, i64>,
    pub mirror_trap_users: Vec<i64>,
    pub duels: Vec<DuelEntry>,
}

#[derive(Debug, Clone)]
pub struct MidnightTurnOutcome {
    pub mirror_bonus_block: i64,
    pub mirror_bonus_users: Vec<i64>,
    pub duel_resolutions: Vec<DuelResolution>,
    pub contribution_deltas: HashMap<i64, i64>,
    pub total_block: i64,
    pub intent_damage: i64,
    pub team_hp_taken: i64,
    pub next_team_hp: i64,
    pub next_armor: i64,
    pub next_phase: i64,
    pub phase_broken: bool,
    pub next_is_cursed: bool,
    pub next_intent: BossIntent,
    pub team_wiped: bool,
}

pub fn resolve_midnight_turn(input: MidnightTurnInput) -> MidnightTurnOutcome {
    let mut contribution_deltas: HashMap<i64, i64> = HashMap::new();
    let mut triggered_mirrors: Vec<i64> = Vec::new();
    let mut duel_resolutions: Vec<DuelResolution> = Vec::new();

    for duel in &input.duels {
        let reflected = input.mirror_trap_users.contains(&duel.target_id);
        let challenger_contrib = input
            .daily_contributions
            .get(&duel.challenger_id)
            .copied()
            .unwrap_or(0)
            .max(0);
        let target_contrib = input
            .daily_contributions
            .get(&duel.target_id)
            .copied()
            .unwrap_or(0)
            .max(0);

        if reflected {
            if !triggered_mirrors.contains(&duel.target_id) {
                triggered_mirrors.push(duel.target_id);
            }
            let steal = ((challenger_contrib as f64) * 0.15).round() as i64;
            if steal > 0 {
                *contribution_deltas.entry(duel.target_id).or_insert(0) += steal;
                *contribution_deltas.entry(duel.challenger_id).or_insert(0) -= steal;
            }
            duel_resolutions.push(DuelResolution {
                challenger_id: duel.challenger_id,
                target_id: duel.target_id,
                winner_id: duel.target_id,
                loser_id: duel.challenger_id,
                reflected_by_mirror: true,
                stolen_amount: steal,
            });
        } else if challenger_contrib >= target_contrib {
            let steal = ((target_contrib as f64) * 0.15).round() as i64;
            if steal > 0 {
                *contribution_deltas.entry(duel.challenger_id).or_insert(0) += steal;
                *contribution_deltas.entry(duel.target_id).or_insert(0) -= steal;
            }
            duel_resolutions.push(DuelResolution {
                challenger_id: duel.challenger_id,
                target_id: duel.target_id,
                winner_id: duel.challenger_id,
                loser_id: duel.target_id,
                reflected_by_mirror: false,
                stolen_amount: steal,
            });
        } else {
            let steal = ((challenger_contrib as f64) * 0.15).round() as i64;
            if steal > 0 {
                *contribution_deltas.entry(duel.target_id).or_insert(0) += steal;
                *contribution_deltas.entry(duel.challenger_id).or_insert(0) -= steal;
            }
            duel_resolutions.push(DuelResolution {
                challenger_id: duel.challenger_id,
                target_id: duel.target_id,
                winner_id: duel.target_id,
                loser_id: duel.challenger_id,
                reflected_by_mirror: false,
                stolen_amount: steal,
            });
        }
    }

    let mut mirror_bonus_users: Vec<i64> = Vec::new();
    let mut mirror_bonus_block = 0_i64;
    for &uid in &input.mirror_trap_users {
        if !triggered_mirrors.contains(&uid) && !mirror_bonus_users.contains(&uid) {
            mirror_bonus_users.push(uid);
            mirror_bonus_block += 200;
        }
    }

    let total_block = input.daily_block.max(0) + mirror_bonus_block;
    let intent_damage = input.intent.base_damage();
    let team_hp_taken = (intent_damage - total_block).max(0);
    let mut next_team_hp = (input.team_hp - team_hp_taken).max(0);
    let team_wiped = next_team_hp == 0;
    if team_wiped {
        next_team_hp = input.team_max_hp;
    }

    let mut next_armor = input.armor.max(0);
    let mut next_is_cursed = input.is_cursed;
    match input.intent {
        BossIntent::Fortify => {
            let restore = ((input.max_armor.max(0) as f64) * 0.25).round() as i64;
            next_armor = (next_armor + restore).min(input.max_armor.max(0));
        }
        BossIntent::Curse => {
            next_is_cursed = true;
        }
        BossIntent::Slam | BossIntent::EnragedSlam => {}
    }

    let mut next_phase = input.phase.max(1);
    let mut phase_broken = false;
    if input.daily_shield_locked && next_phase < 3 {
        next_phase += 1;
        let restored = ((input.max_armor.max(0) as f64) * 0.50).round() as i64;
        next_armor = next_armor.max(restored).min(input.max_armor.max(0));
        phase_broken = true;
    }

    let next_intent = roll_next_intent(input.run_id, &input.next_ymd, next_phase);

    MidnightTurnOutcome {
        mirror_bonus_block,
        mirror_bonus_users,
        duel_resolutions,
        contribution_deltas,
        total_block,
        intent_damage,
        team_hp_taken,
        next_team_hp,
        next_armor,
        next_phase,
        phase_broken,
        next_is_cursed,
        next_intent,
        team_wiped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bosses::boss_by_type;

    #[test]
    fn test_dynamic_boss_hp_scaling_and_clamping() {
        assert_eq!(compute_dynamic_boss_hp(&[]), 10_000);
        assert_eq!(compute_dynamic_boss_hp(&[0.0, -5.0]), 10_000);
        // avg 10_000 * 1.05 = 10_500
        assert_eq!(compute_dynamic_boss_hp(&[8_000.0, 12_000.0]), 10_500);
        // clamp min 5_000
        assert_eq!(compute_dynamic_boss_hp(&[1_000.0]), 5_000);
        // clamp max 150_000
        assert_eq!(compute_dynamic_boss_hp(&[250_000.0]), 150_000);
    }

    #[test]
    fn test_action_classification() {
        assert_eq!(
            classify_action(&["core".into()], &[]),
            ArenaActionKind::Block
        );
        assert_eq!(
            classify_action(&["pull".into(), "isometric".into()], &[]),
            ArenaActionKind::Block
        );
        assert_eq!(
            classify_action(&[], &["cardio".into()]),
            ArenaActionKind::Block
        );
        assert_eq!(
            classify_action(&["legs".into()], &[]),
            ArenaActionKind::ArmorBreak
        );
        assert_eq!(
            classify_action(&["push".into()], &["heavy".into()]),
            ArenaActionKind::ArmorBreak
        );
        assert_eq!(
            classify_action(&["push".into(), "classic".into()], &[]),
            ArenaActionKind::Attack
        );
    }

    #[test]
    fn test_stamina_decay_sequential_multi_set() {
        assert!((stamina_multiplier(1, false) - 1.0).abs() < 1e-9);
        assert!((stamina_multiplier(3, false) - 1.0).abs() < 1e-9);
        assert!((stamina_multiplier(4, false) - 0.6).abs() < 1e-9);
        assert!((stamina_multiplier(6, false) - 0.6).abs() < 1e-9);
        assert!((stamina_multiplier(7, false) - 0.25).abs() < 1e-9);
        assert!((stamina_multiplier(9, true) - 1.0).abs() < 1e-9);

        let boss = boss_by_type("the_purist");
        let tags = vec!["push".to_string()]; // no weakness, Attack
        let out = resolve_sets_combat(SetCombatInput {
            boss,
            hp: 10_000,
            max_hp: 10_000,
            armor: 0,
            max_armor: 2_000,
            phase: 1,
            daily_damage_dealt: 0,
            daily_shield_locked: false,
            is_vulnerable_today: false,
            is_cursed: false,
            active_athletes_today: 1,
            sets_logged_before_today: 2, // sets 3,4,5,6,7 => 1.0 + 0.6 + 0.6 + 0.6 + 0.25 = 3.05
            sets: 5,
            per_set_points: 100.0,
            exercise_tags: &tags,
            runtime_tags: &[],
            is_pr: false,
            next_set_buff: None,
        });
        assert_eq!(out.hp_damage, 305);
        assert_eq!(out.primary_action_type, "hit");
    }

    #[test]
    fn test_modifiers_weakness_pr_vuln_synergy_curse() {
        let boss = boss_by_type("iron_golem"); // weak: heavy, compound, 1.5x
        let tags = vec!["push".to_string(), "compound".to_string()];
        let out = resolve_sets_combat(SetCombatInput {
            boss,
            hp: 10_000,
            max_hp: 10_000,
            armor: 0,
            max_armor: 2_000,
            phase: 1,
            daily_damage_dealt: 0,
            daily_shield_locked: false,
            is_vulnerable_today: true, // 1.25x
            is_cursed: true,           // 0.85x
            active_athletes_today: 3,  // 1.10x
            sets_logged_before_today: 0,
            sets: 1,
            per_set_points: 100.0,
            exercise_tags: &tags,
            runtime_tags: &[],
            is_pr: true, // 1.5x
            next_set_buff: None,
        });
        // 100 * 1.10 * 0.85 * 1.5 * 1.5 * 1.25 = 262.96875 -> 263
        assert_eq!(out.hp_damage, 263);
        assert!(out.theme_bonus_applied);
        assert!(out.is_crit);
        assert_eq!(out.primary_action_type, "crit");
    }

    #[test]
    fn test_armor_break_overflow_and_phase_shield_to_block() {
        let boss = boss_by_type("root_colossus"); // weak: legs, 1.55x
        let tags = vec!["legs".to_string()];
        let out = resolve_sets_combat(SetCombatInput {
            boss,
            hp: 6_700, // phase 1 floor is 6_600
            max_hp: 10_000,
            armor: 100,
            max_armor: 2_000,
            phase: 1,
            daily_damage_dealt: 0,
            daily_shield_locked: false,
            is_vulnerable_today: false,
            is_cursed: false,
            active_athletes_today: 1,
            sets_logged_before_today: 0,
            sets: 1,
            per_set_points: 500.0,
            exercise_tags: &tags,
            runtime_tags: &[],
            is_pr: false,
            next_set_buff: None,
        });
        assert!(out.armor_broken);
        assert!(out.vulnerable_triggered);
        assert!(out.shield_triggered);
        assert_eq!(out.next_armor, 0);
        assert_eq!(out.next_hp, 6_600);
        assert_eq!(out.hp_damage, 100);
        assert!(out.overflow_to_block > 0);
        assert_eq!(out.block_gained, out.overflow_to_block);
        assert!(out.next_daily_shield_locked);
        assert_eq!(out.primary_action_type, "armor_break");
    }

    #[test]
    fn test_executioner_finish_phase3() {
        let boss = boss_by_type("the_purist");
        let tags = vec!["push".to_string()];
        let out = resolve_sets_combat(SetCombatInput {
            boss,
            hp: 1_000, // 10% < 15%
            max_hp: 10_000,
            armor: 500,
            max_armor: 2_000,
            phase: 3,
            daily_damage_dealt: 0,
            daily_shield_locked: false,
            is_vulnerable_today: false,
            is_cursed: false,
            active_athletes_today: 1,
            sets_logged_before_today: 0,
            sets: 1,
            per_set_points: 50.0,
            exercise_tags: &tags,
            runtime_tags: &[],
            is_pr: false,
            next_set_buff: Some(NextSetBuff {
                card_id: "executioner".to_string(),
                charges_left: 1,
                dmg_mult: 1.8,
                reset_stamina: false,
                ignore_armor: true,
                execute_below_pct: Some(0.15),
            }),
        });
        assert!(out.killed);
        assert_eq!(out.next_hp, 0);
        assert_eq!(out.hp_damage, 1_000);
        assert_eq!(out.primary_action_type, "kill");
        assert!(out.next_buff.is_none());
    }

    #[test]
    fn test_midnight_turn_duel_mirror_and_phase_break() {
        let mut contribs = HashMap::new();
        contribs.insert(1, 200);
        contribs.insert(2, 100);
        let outcome = resolve_midnight_turn(MidnightTurnInput {
            run_id: 7,
            next_ymd: "2026-12-23".to_string(),
            max_hp: 10_000,
            max_armor: 2_000,
            phase: 1,
            armor: 0,
            daily_shield_locked: true,
            team_hp: 1_000,
            team_max_hp: 1_000,
            daily_block: 100,
            intent: BossIntent::Slam, // 260
            is_cursed: false,
            daily_contributions: contribs,
            mirror_trap_users: vec![2, 3], // 2 reflects duel; 3 grants +200 block
            duels: vec![DuelEntry {
                challenger_id: 1,
                target_id: 2,
            }],
        });

        assert_eq!(outcome.duel_resolutions.len(), 1);
        assert!(outcome.duel_resolutions[0].reflected_by_mirror);
        assert_eq!(outcome.duel_resolutions[0].winner_id, 2);
        assert_eq!(outcome.duel_resolutions[0].stolen_amount, 30); // 15% of 200
        assert_eq!(outcome.contribution_deltas.get(&2), Some(&30));
        assert_eq!(outcome.contribution_deltas.get(&1), Some(&-30));

        assert_eq!(outcome.mirror_bonus_users, vec![3]);
        assert_eq!(outcome.mirror_bonus_block, 200);
        assert_eq!(outcome.total_block, 300);
        assert_eq!(outcome.team_hp_taken, 0);
        assert!(outcome.phase_broken);
        assert_eq!(outcome.next_phase, 2);
        assert_eq!(outcome.next_armor, 1_000);
    }
}

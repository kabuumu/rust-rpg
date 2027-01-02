use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::actor::{Actor, PARRY_COOLDOWN_TICKS, PARRY_STAMINA_COST};
use crate::grid::{Footprint, TileGrid, TileKind};
use crate::items::{
    ArmourClass, ContentRegistry, HitZone, SkillKind, StanceDef, WeaponDef,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArmourResolution {
    pub zone: HitZone,
    pub armour_class: ArmourClass,
    pub item_name: String,
    pub gap_bypassed: bool,
    pub absorbed_slash: f32,
    pub absorbed_pierce: f32,
    pub absorbed_blunt: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttackOutcome {
    pub hit_zone: HitZone,
    pub blocked: bool,
    #[serde(default)]
    pub parried: bool,
    #[serde(default)]
    pub interrupted: bool,
    #[serde(default)]
    pub backstab: bool,
    #[serde(default)]
    pub grazed: bool,
    #[serde(default)]
    pub is_cleave: bool,
    #[serde(default)]
    pub knocked_back: bool,
    #[serde(default)]
    pub wall_slam_damage: i32,
    #[serde(default)]
    pub guard_crushed: bool,
    #[serde(default)]
    pub attacker_recoiled: bool,
    #[serde(default)]
    pub attacker_recoil_wall_slam: i32,
    #[serde(default)]
    pub defender_prone_applied: bool,
    #[serde(default)]
    pub flanked: bool,
    #[serde(default)]
    pub opening_hit: bool,
    #[serde(default)]
    pub shielded_front: bool,
    #[serde(default)]
    pub cqc_pressured: bool,
    #[serde(default)]
    pub defender_stamina_drained: i32,
    pub block_mitigated: i32,
    pub total_damage: i32,
    pub shock_damage: i32,
    pub impact_force: f32,
    pub bleed_applied: u32,
    pub armour: Option<ArmourResolution>,
    pub notes: Vec<String>,
}

/// Shared hit-impact fraction of an attack's total duration.
pub fn weapon_hit_fraction(attack_style: &str) -> f32 {
    if attack_style == "bow_2h" {
        0.58
    } else if attack_style == "bludgeon_2h"
        || attack_style == "slash_2h"
        || attack_style == "bludgeon_1h"
    {
        0.48
    } else {
        0.45
    }
}

/// Defense resolution outcome rolled when an idle, facing defender is attacked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefenseResult {
    /// Defender had no active block (not idle, rear-flanked, staggered, can't block, or failed roll).
    Open,
    /// Defender blocked the attack, mitigating damage by their shield/weapon mitigation.
    Blocked { with_shield: bool },
    /// Defender cleanly parried the strike (0 damage, staggers attacker).
    Parried,
}

/// Tick-aware deterministic defense resolution enforcing parry stamina and cooldown.
pub fn roll_defense_for_attack_at(
    attacker: &Actor,
    defender: &Actor,
    is_ranged: bool,
    now_tick: u64,
    reg: &ContentRegistry,
    rng: &mut ChaCha8Rng,
) -> DefenseResult {
    let att_stagger = attacker
        .equipment
        .main_weapon_def(reg)
        .map(|w| w.stagger_power)
        .unwrap_or(8);
    roll_defense_with_stagger_at(att_stagger, defender, is_ranged, now_tick, reg, rng)
}

/// Data-driven check: does an incoming attack's `stagger_power` classify as Crushing?
pub fn is_crushing_attack(stagger_power: i32, reg: &ContentRegistry) -> bool {
    stagger_power >= reg.combat.guard_crush_stagger_threshold
}

/// Geometric flanking classification of `attacker_fp` relative to `defender_fp`'s `defender_facing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlankState {
    Frontal,
    SideFlank,
    RearFlank,
}

pub fn classify_flank(
    attacker_fp: Footprint,
    defender_fp: Footprint,
    defender_facing: (i32, i32),
) -> FlankState {
    let (acx, acy) = attacker_fp.center_f32();
    let (dcx, dcy) = defender_fp.center_f32();
    let to_att_x = acx - dcx;
    let to_att_y = acy - dcy;
    let len = (to_att_x * to_att_x + to_att_y * to_att_y)
        .sqrt()
        .max(0.001);
    let f_len = ((defender_facing.0 * defender_facing.0 + defender_facing.1 * defender_facing.1)
        as f32)
        .sqrt()
        .max(0.001);
    let dot = (to_att_x / len) * (defender_facing.0 as f32 / f_len)
        + (to_att_y / len) * (defender_facing.1 as f32 / f_len);
    if dot >= 0.35 {
        FlankState::Frontal
    } else if dot >= -0.25 {
        FlankState::SideFlank
    } else {
        FlankState::RearFlank
    }
}

/// Tick-aware deterministic defense resolution using an explicit incoming attack `stagger_power`.
pub fn roll_defense_with_stagger_at(
    att_stagger: i32,
    defender: &Actor,
    is_ranged: bool,
    now_tick: u64,
    reg: &ContentRegistry,
    _rng: &mut ChaCha8Rng,
) -> DefenseResult {
    if defender.is_prone {
        return DefenseResult::Open;
    }
    let with_shield = defender.has_shield(reg);
    if is_ranged && !with_shield {
        return DefenseResult::Open;
    }
    let main_wep = defender.equipment.main_weapon_def(reg);
    let guard_item = if with_shield {
        defender.equipment.off_weapon_def(reg)
    } else {
        main_wep
    };
    let Some(bdef) = guard_item else {
        return DefenseResult::Open;
    };
    if !with_shield && bdef.block_chance <= 0.0 {
        return DefenseResult::Open;
    }
    let is_crushing = is_crushing_attack(att_stagger, reg);
    let has_parry_window = main_wep.is_some_and(|w| w.parry_window) || bdef.parry_window;
    let parry_bonus = main_wep
        .map(|w| w.parry_threshold_bonus)
        .unwrap_or(0)
        .max(bdef.parry_threshold_bonus);
    let parry_skill = defender
        .skill_value(SkillKind::Melee, reg)
        .max(defender.skill_value(SkillKind::BlockArmour, reg));
    let parry_threshold = reg.combat.parry_threshold_base + (parry_skill / 5) as i32 + parry_bonus;
    let parry_ready = defender.last_parry_tick == 0
        || now_tick >= defender.last_parry_tick.saturating_add(PARRY_COOLDOWN_TICKS);
    let defender_winded = defender.is_winded_at(now_tick, reg);
    if !is_ranged
        && !is_crushing
        && !defender_winded
        && has_parry_window
        && att_stagger <= parry_threshold
        && defender.stamina >= PARRY_STAMINA_COST
        && parry_ready
    {
        DefenseResult::Parried
    } else if defender.stamina > 0 {
        DefenseResult::Blocked { with_shield }
    } else {
        DefenseResult::Open
    }
}

/// Computes an actor's deterministic poise threshold for resisting mid-attack interrupts.
pub fn defender_poise(defender: &Actor, reg: &ContentRegistry) -> i32 {
    let cdef = reg.creatures.get(&defender.def_id);
    let base = cdef.and_then(|c| c.poise).unwrap_or(10);
    let innate_resist = cdef.map_or(0, |c| c.interrupt_resist_pct) as i32;
    let acc_resist = defender.equipment.accessory_totals(reg).stagger_resist_pct as i32;
    (base + innate_resist / 2 + acc_resist / 5).max(1)
}

/// Data-driven check: does an incoming attack's `stagger_power` qualify for heavy knockdown?
pub fn is_heavy_knockdown_attack(stagger_power: i32, reg: &ContentRegistry) -> bool {
    stagger_power >= reg.combat.heavy_knockdown_stagger_threshold
}

/// Symmetric defensive stability check against heavy knockdowns (used for both player and enemies).
/// Combines creature poise, BlockArmour stability training, worn armour mass, and penalizes
/// Winded or Off-Balance defenders so exhausted/staggered combatants are far easier to floor.
pub fn knockdown_resistance(defender: &Actor, now_tick: u64, reg: &ContentRegistry) -> i32 {
    let base = defender_poise(defender, reg);
    let block_skill = defender.skill_value(SkillKind::BlockArmour, reg);
    let skill_bonus = (block_skill.saturating_sub(20) / 10) as i32;
    let armour_weight_g: u32 = defender
        .equipment
        .armour
        .values()
        .map(|inst| inst.weight_g(reg))
        .sum();
    let armour_bonus = (armour_weight_g / 2500) as i32;
    let penalty = if defender.is_winded_at(now_tick, reg) || defender.is_off_balance_at(now_tick) {
        8
    } else {
        0
    };
    (base + skill_bonus + armour_bonus - penalty).max(1)
}

/// Deterministically checks whether a hit dealing `damage > 0` interrupts a winding-up defender.
pub fn roll_interrupt(
    attacker: &Actor,
    defender: &Actor,
    weapon: &WeaponDef,
    damage: i32,
    reg: &ContentRegistry,
    _rng: &mut ChaCha8Rng,
) -> bool {
    if damage <= 0 {
        return false;
    }
    let skill_bonus = (attacker.combat_skill() / 20) as f32;
    let eff_stagger = (weapon.stagger_power as f32 + skill_bonus)
        * (1.0 + weapon.interrupt_bonus_pct as f32 / 100.0);
    let poise = defender_poise(defender, reg) as f32;
    eff_stagger >= poise
}

/// Returns `true` when `attacker_fp` lies within `defender`'s frontal defense arc.
pub fn is_in_front_arc(
    attacker_fp: Footprint,
    defender_fp: Footprint,
    defender_facing: (i32, i32),
) -> bool {
    let (acx, acy) = attacker_fp.center_f32();
    let (dcx, dcy) = defender_fp.center_f32();
    let to_att_x = acx - dcx;
    let to_att_y = acy - dcy;
    let len = (to_att_x * to_att_x + to_att_y * to_att_y)
        .sqrt()
        .max(0.001);
    let f_len = ((defender_facing.0 * defender_facing.0 + defender_facing.1 * defender_facing.1)
        as f32)
        .sqrt()
        .max(0.001);
    let dot = (to_att_x / len) * (defender_facing.0 as f32 / f_len)
        + (to_att_y / len) * (defender_facing.1 as f32 / f_len);
    dot >= -0.25
}

pub fn pick_hit_zone(
    defender: &Actor,
    stance: Option<&StanceDef>,
    reg: &ContentRegistry,
    _rng: &mut ChaCha8Rng,
) -> HitZone {
    let zones: &[HitZone] = if defender.available_zones.is_empty() {
        &HitZone::ALL
    } else {
        &defender.available_zones
    };
    if let Some(st) = stance {
        if st.target_weakest_zone {
            let mut best_zone = zones[0];
            let mut best_score = f32::MAX;
            for &zone in zones {
                let sum = defender.equipment.zone_summary(zone, reg);
                let score = sum.slash_res + sum.pierce_res * 1.2 + sum.blunt_res * 0.8;
                if score < best_score {
                    best_score = score;
                    best_zone = zone;
                }
            }
            return best_zone;
        }
        if let Some(&preferred) = st.preferred_zones.iter().find(|z| zones.contains(z)) {
            return preferred;
        }
    }
    if zones.contains(&HitZone::Torso) {
        HitZone::Torso
    } else {
        zones[0]
    }
}

/// Fully deterministic attack resolution with optional backstab and graze multiplier (`0.5` for graze).
#[allow(clippy::too_many_arguments)]
pub fn resolve_attack_with_mult(
    attacker: &Actor,
    defender: &mut Actor,
    weapon: &WeaponDef,
    attacker_stance: Option<&StanceDef>,
    defender_stance: Option<&StanceDef>,
    flanking_bonus: bool,
    defense: DefenseResult,
    backstab_mult: Option<f32>,
    damage_mult: f32,
    reg: &ContentRegistry,
    rng: &mut ChaCha8Rng,
) -> AttackOutcome {
    resolve_attack_at(
        attacker,
        defender,
        weapon,
        attacker_stance,
        defender_stance,
        flanking_bonus,
        defense,
        backstab_mult,
        damage_mult,
        0,
        None,
        reg,
        rng,
    )
}

/// Tick-aware deterministic attack resolution supporting Prone vulnerability, Off-Balance/Winded
/// openings, Flanking, weapon Punish/Spacing/Armour-Pierce traits, and Guard-Crush metadata.
#[allow(clippy::too_many_arguments)]
pub fn resolve_attack_at(
    attacker: &Actor,
    defender: &mut Actor,
    weapon: &WeaponDef,
    attacker_stance: Option<&StanceDef>,
    _defender_stance: Option<&StanceDef>,
    flanking_bonus: bool,
    defense: DefenseResult,
    backstab_mult: Option<f32>,
    damage_mult: f32,
    now_tick: u64,
    stagger_override: Option<i32>,
    reg: &ContentRegistry,
    rng: &mut ChaCha8Rng,
) -> AttackOutcome {
    let hit_zone = pick_hit_zone(defender, attacker_stance, reg, rng);
    let mut notes = Vec::new();
    let grazed = damage_mult <= 0.55;
    // Dodge skill deterministically reduces graze damage (penalized by heavy armour);
    // at high effective Dodge it cleanly evades the graze for 0 damage.
    let dmg_mult = if grazed {
        let eff_dodge = defender.skill_value(SkillKind::Dodge, reg);
        let dodge_mult = reg.progression.dodge_graze_multiplier(eff_dodge);
        if dodge_mult <= 0.0 {
            notes.push("Dodged!".to_string());
            return AttackOutcome {
                hit_zone,
                blocked: false,
                parried: false,
                interrupted: false,
                backstab: false,
                grazed: true,
                is_cleave: false,
                knocked_back: false,
                wall_slam_damage: 0,
                guard_crushed: false,
                attacker_recoiled: false,
                attacker_recoil_wall_slam: 0,
                defender_prone_applied: false,
                flanked: false,
                opening_hit: false,
                shielded_front: false,
                cqc_pressured: false,
                defender_stamina_drained: 0,
                block_mitigated: 0,
                total_damage: 0,
                shock_damage: 0,
                impact_force: 0.0,
                bleed_applied: 0,
                armour: None,
                notes,
            };
        }
        let pct = (dodge_mult * 100.0).round() as u32;
        notes.push(format!("Graze ({pct}%)"));
        dodge_mult
    } else {
        damage_mult.clamp(0.0, 4.0)
    };

    let slash_mult = attacker_stance.map(|s| s.slash_mult).unwrap_or(1.0);
    let pierce_mult = attacker_stance.map(|s| s.pierce_mult).unwrap_or(1.0);
    let blunt_mult = attacker_stance.map(|s| s.blunt_mult).unwrap_or(1.0);
    let stance_gap = attacker_stance.map(|s| s.gap_find_bonus).unwrap_or(0.0);

    let weapon_df = attacker
        .equipment
        .main_hand
        .as_ref()
        .map(|i| i.durability_factor())
        .unwrap_or(1.0);

    // Deterministic Melee / Ranged skill damage scaling (+0% at 10 up to +30% at 100).
    // Heavy weapons (min_strength >= 6) are equippable by anyone but slightly less effective when untrained.
    let skill_mult = if weapon.is_ranged {
        let r_sk = attacker.skill_value(SkillKind::Ranged, reg);
        1.0 + (r_sk.saturating_sub(10).min(90) as f32 / 90.0) * 0.30
    } else {
        let m_sk = attacker.skill_value(SkillKind::Melee, reg);
        let base_m = 1.0 + (m_sk.saturating_sub(10).min(90) as f32 / 90.0) * 0.30;
        let heavy_eff = if weapon.min_strength >= 6 && m_sk < 25 {
            0.90
        } else {
            1.0
        };
        base_m * heavy_eff
    };

    let mut rem_slash = weapon.slash_dmg as f32 * slash_mult * weapon_df * dmg_mult * skill_mult;
    let mut rem_pierce = weapon.pierce_dmg as f32 * pierce_mult * weapon_df * dmg_mult * skill_mult;
    let mut rem_blunt = weapon.blunt_dmg as f32 * blunt_mult * weapon_df * dmg_mult * skill_mult;

    // Iron Spear / polearm spacing bonus when striking at 2+ tile edge distance
    let attack_dist = attacker.footprint.edge_distance(defender.footprint);
    if !weapon.is_ranged && weapon.spacing_bonus_mult > 1.0 && attack_dist >= 2 {
        rem_slash *= weapon.spacing_bonus_mult;
        rem_pierce *= weapon.spacing_bonus_mult;
        rem_blunt *= weapon.spacing_bonus_mult;
        notes.push("Reach Spacing".to_string());
    }

    let is_backstab = backstab_mult.is_some();
    if let Some(mult) = backstab_mult {
        rem_slash *= mult;
        rem_pierce *= mult;
        rem_blunt *= mult;
        notes.push("Backstab!".to_string());
    }

    let effective_defense = if defender.is_prone {
        DefenseResult::Open
    } else {
        defense
    };

    if let DefenseResult::Parried = effective_defense {
        let raw_mit = (rem_slash + rem_pierce + rem_blunt).round() as i32;
        defender.stamina = (defender.stamina - PARRY_STAMINA_COST).max(0);
        notes.push("Parried!".to_string());
        return AttackOutcome {
            hit_zone,
            blocked: true,
            parried: true,
            interrupted: false,
            backstab: false,
            grazed,
            is_cleave: false,
            knocked_back: false,
            wall_slam_damage: 0,
            guard_crushed: false,
            attacker_recoiled: false,
            attacker_recoil_wall_slam: 0,
            defender_prone_applied: false,
            flanked: false,
            opening_hit: false,
            shielded_front: false,
            cqc_pressured: false,
            defender_stamina_drained: PARRY_STAMINA_COST,
            block_mitigated: raw_mit.max(0),
            total_damage: 0,
            shock_damage: 0,
            impact_force: 0.2,
            bleed_applied: 0,
            armour: None,
            notes,
        };
    }

    // Geometric flanking (SideFlank / RearFlank) plus explicit pack-flanking.
    // Applies to both melee and ranged attacks so flanking a shield-advancing front-liner bypasses their shield!
    let flank_state = classify_flank(attacker.footprint, defender.footprint, defender.facing);
    let mut flanked = false;
    match flank_state {
        FlankState::RearFlank => {
            flanked = true;
            rem_slash *= 1.20;
            rem_pierce *= 1.20;
            rem_blunt *= 1.15;
            notes.push("Rear Flank".to_string());
        }
        FlankState::SideFlank => {
            flanked = true;
            rem_slash *= 1.15;
            rem_pierce *= 1.15;
            rem_blunt *= 1.10;
            notes.push("Flanked".to_string());
        }
        FlankState::Frontal => {
            if flanking_bonus {
                flanked = true;
                rem_slash *= 1.15;
                rem_pierce *= 1.15;
                rem_blunt *= 1.10;
                notes.push("Flanking".to_string());
            }
        }
    }

    // Prone vulnerability: bypasses normal frontal guard and takes bonus damage
    if defender.is_prone {
        let pm = reg.combat.prone_damage_mult;
        rem_slash *= pm;
        rem_pierce *= pm;
        rem_blunt *= pm;
        notes.push("Prone Target".to_string());
    }

    let defender_off_balance = now_tick > 0 && defender.is_off_balance_at(now_tick);
    let defender_winded = defender.is_winded_at(now_tick, reg);
    let defender_staggered = now_tick > 0 && defender.is_staggered_at(now_tick);
    let opening_hit = defender.is_prone
        || defender_off_balance
        || defender_winded
        || defender_staggered
        || flanked
        || is_backstab;

    // Frontal Shield-Advance projectile mitigation: when a shielded enemy actively advances
    // braced toward a ranged attacker (not Prone/Off-Balance/Winded/Staggered/Flanked/Backstab),
    // frontal shots strike the raised shield for strong data-driven mitigation.
    let shielded_front = weapon.is_ranged
        && flank_state == FlankState::Frontal
        && !opening_hit
        && defender.has_shield(reg)
        && (defender.shield_advancing || matches!(effective_defense, DefenseResult::Blocked { with_shield: true }));
    let effective_defense = if shielded_front && matches!(effective_defense, DefenseResult::Open) {
        DefenseResult::Blocked { with_shield: true }
    } else {
        effective_defense
    };

    // Opening punish multiplier (e.g. Rondel Dagger excels against Off-Balance/Winded/Flanked/Prone,
    // without multiplicatively stacking on top of stealth Backstab's own multiplier).
    if opening_hit
        && !is_backstab
        && !matches!(effective_defense, DefenseResult::Blocked { .. })
        && weapon.punish_mult > 1.0
    {
        rem_slash *= weapon.punish_mult;
        rem_pierce *= weapon.punish_mult;
        rem_blunt *= weapon.punish_mult;
        notes.push("Punish!".to_string());
    } else if opening_hit && !flanked && !is_backstab && !defender.is_prone {
        if defender_off_balance {
            notes.push("Off-Balance".to_string());
        } else if defender_winded {
            notes.push("Winded".to_string());
        }
    }

    let mut blocked = false;
    let mut guard_crushed = false;
    let mut block_mitigated = 0;
    let mut defender_stamina_drained = 0;
    let att_stagger = stagger_override
        .unwrap_or(weapon.stagger_power)
        .max(weapon.stagger_power);

    match effective_defense {
        DefenseResult::Blocked { with_shield } => {
            blocked = true;
            let bdef = if with_shield {
                defender.equipment.off_weapon_def(reg)
            } else {
                defender.equipment.main_weapon_def(reg)
            };
            let block_skill = defender.skill_value(SkillKind::BlockArmour, reg);
            let skill_mit_bonus = (block_skill.saturating_sub(20).min(80) as f32 / 80.0)
                * reg.progression.block_mitigation_skill_bonus_max;
            let raw_item_mit = bdef.map(|w| w.block_mitigation).unwrap_or(0.35);
            let mut base_mit = if shielded_front && defender.shield_advancing {
                (reg.combat.shield_advance_ranged_mitigation.max(raw_item_mit) + skill_mit_bonus * 0.5)
                    .clamp(0.1, 0.90)
            } else {
                (raw_item_mit + skill_mit_bonus).clamp(0.1, 0.90)
            };
            if defender_winded {
                base_mit *= reg.combat.winded_block_mult;
            }
            // Crushing heavy brute strikes overwhelm static blocks when defender poise < stagger_power.
            let is_guard_crush = is_crushing_attack(att_stagger, reg)
                && defender_poise(defender, reg) < att_stagger;
            guard_crushed = is_guard_crush;
            let mit = if is_guard_crush {
                base_mit * 0.5
            } else {
                base_mit
            };
            let before = rem_slash + rem_pierce + rem_blunt;
            rem_slash *= 1.0 - mit;
            rem_pierce *= 1.0 - mit;
            rem_blunt *= (1.0 - mit * reg.combat.block_blunt_mitigation_factor).max(0.0);
            let after = rem_slash + rem_pierce + rem_blunt;
            block_mitigated = (before - after).round() as i32;
            let label = bdef.map(|w| w.name.as_str()).unwrap_or("Guard");
            let block_stam_cost = if is_guard_crush {
                reg.combat.guard_crush_stamina_cost
            } else if shielded_front && defender.shield_advancing {
                4
            } else {
                6 + weapon.guard_stamina_drain.max(0)
            };
            let prev_stam = defender.stamina;
            defender.stamina = (defender.stamina - block_stam_cost).max(0);
            defender_stamina_drained = (prev_stam - defender.stamina).max(0);
            if is_guard_crush {
                notes.push(format!("Guard Crushed ({label})"));
            } else if shielded_front {
                notes.push("Shielded Front".to_string());
            } else {
                notes.push(format!("Blocked ({label})"));
            }
        }
        DefenseResult::Open => {}
        DefenseResult::Parried => unreachable!(),
    }

    let ranged_gap_bonus = if weapon.is_ranged {
        attacker
            .skill_value(SkillKind::Ranged, reg)
            .saturating_sub(20) as f32
            * 0.002
    } else {
        0.0
    };
    let opening_gap = if opening_hit && !blocked {
        reg.combat.opening_gap_bonus
    } else {
        0.0
    };
    let total_gap_find = (weapon.gap_find_bonus + stance_gap + ranged_gap_bonus + opening_gap).max(0.0);
    let mut armour_res = None;
    let mut blunt_shock = 0.0f32;

    if let Some(inst) = defender.equipment.armour.get_mut(&hit_zone) {
        if let (Some(def), Some(mat)) = (
            reg.armour.get(inst.def_id()),
            reg.materials.get(&inst.material_id),
        ) {
            let df = inst.durability_factor();
            // Opening-based armour bypass + weapon innate armour-piercing
            let opening_res_mult = if opening_hit && !blocked {
                reg.combat.opening_armour_res_mult
            } else {
                1.0
            };
            let wep_ap_mult = (1.0 - weapon.armour_pierce_pct).clamp(0.05, 1.0);
            let res_mult = opening_res_mult * wep_ap_mult;
            let r_slash = def.base_slash_res * mat.slash_mult * df * res_mult;
            let r_pierce = def.base_pierce_res * mat.pierce_mult * df * res_mult;
            let r_blunt = def.base_blunt_res * mat.blunt_mult * df * res_mult;

            // Deterministic coverage-blended pierce bypass (no combat RNG):
            // Backstab bypasses seams completely; normal pierce slips through `(1 - coverage + gap_find)`.
            let effective_cov = (def.coverage - total_gap_find).clamp(0.0, 1.0);
            let bypass_frac = (1.0 - effective_cov).clamp(0.0, 1.0);
            let gap_bypassed = is_backstab || (rem_pierce > 0.5 && bypass_frac >= 0.50);

            let mut abs_slash = 0.0f32;
            let mut abs_pierce = 0.0f32;
            let mut abs_blunt = 0.0f32;

            if is_backstab {
                notes.push(format!("Gap bypass ({})", def.armour_class.label()));
            } else {
                abs_slash = rem_slash.min(r_slash).max(0.0);
                rem_slash -= abs_slash;

                let pierce_bypass = rem_pierce * bypass_frac;
                let pierce_pool = rem_pierce - pierce_bypass;
                abs_pierce = pierce_pool.min(r_pierce).max(0.0);
                rem_pierce = (pierce_pool - abs_pierce) + pierce_bypass;
                if gap_bypassed {
                    notes.push(format!("Gap bypass ({})", def.armour_class.label()));
                }
            }

            // Blunt & shock: rigid pieces deflect part of the blow but transmit shock inward;
            // zero-transmission (soft) pieces cushion the blow outright.
            if rem_blunt > 0.0 {
                if def.blunt_transmission <= 0.0 {
                    abs_blunt = rem_blunt.min(r_blunt * 1.40);
                    rem_blunt -= abs_blunt;
                } else {
                    abs_blunt = rem_blunt.min(r_blunt * 0.45);
                    rem_blunt -= abs_blunt;
                    let shock_gen = rem_blunt * def.blunt_transmission * 0.65;
                    rem_blunt *= 1.0 - def.blunt_transmission * 0.5;
                    blunt_shock += shock_gen;
                }
            }

            let absorbed_total = abs_slash + abs_pierce + abs_blunt;
            let dur_loss = if absorbed_total > 1.0 {
                (absorbed_total * 0.25).ceil() as i32
            } else {
                0
            };
            if dur_loss > 0 {
                inst.durability = (inst.durability - dur_loss).max(0);
            }

            armour_res = Some(ArmourResolution {
                zone: hit_zone,
                armour_class: def.armour_class,
                item_name: inst.display_name(reg),
                gap_bypassed,
                absorbed_slash: abs_slash,
                absorbed_pierce: abs_pierce,
                absorbed_blunt: abs_blunt,
            });
        }
    }

    // Global accessory ward applies to everything that gets past the armour piece.
    let ward = defender.equipment.accessory_totals(reg);
    if ward.slash_res + ward.pierce_res + ward.blunt_res > 0 {
        rem_slash = (rem_slash - ward.slash_res as f32).max(0.0);
        rem_pierce = (rem_pierce - ward.pierce_res as f32).max(0.0);
        rem_blunt = (rem_blunt - ward.blunt_res as f32).max(0.0);
        notes.push("Warded".to_string());
    }

    let flesh_dmg = (rem_slash + rem_pierce + rem_blunt + blunt_shock).round() as i32;
    let shock_damage = blunt_shock.round() as i32;
    let total_damage = flesh_dmg.max(0);

    defender.hp = (defender.hp - total_damage).max(0);

    let raw_bleed = if !blocked && total_damage >= 5 && rem_slash >= 6.0 {
        (rem_slash / 6.0).floor() as u32
    } else {
        0
    };
    let bleed_applied = if raw_bleed > 0 {
        let kept = (raw_bleed as f32 * (1.0 - ward.bleed_resist_pct.min(100) as f32 / 100.0))
            .floor() as u32;
        if kept == 0 && ward.bleed_resist_pct > 0 {
            notes.push("Bleed resisted".to_string());
        }
        kept.min(3)
    } else {
        0
    };
    if bleed_applied > 0 {
        defender.bleed_turns = (defender.bleed_turns + bleed_applied).min(3);
        defender.bleed_source_id = Some(attacker.id);
        notes.push("Bleeding".to_string());
    }

    let base_force = weapon.effective_knockback_force();
    let stance_force_mult = attacker_stance
        .map(|s| 0.55 * s.blunt_mult + 0.45 * s.stagger_mult)
        .unwrap_or(1.0);
    let block_force_mult = if blocked { 0.45 } else { 1.0 };
    let flank_force_mult = if flanked { 1.15 } else { 1.0 };
    let dmg_factor = 0.75 + (total_damage as f32 / 30.0).clamp(0.0, 0.55);
    let impact_force = (base_force
        * stance_force_mult
        * block_force_mult
        * flank_force_mult
        * dmg_factor
        * weapon_df)
        .max(0.2);

    AttackOutcome {
        hit_zone,
        blocked,
        parried: false,
        interrupted: false,
        backstab: is_backstab,
        grazed,
        is_cleave: false,
        knocked_back: false,
        wall_slam_damage: 0,
        guard_crushed,
        attacker_recoiled: false,
        attacker_recoil_wall_slam: 0,
        defender_prone_applied: false,
        flanked,
        opening_hit,
        shielded_front,
        cqc_pressured: false,
        defender_stamina_drained,
        block_mitigated,
        total_damage,
        shock_damage,
        impact_force,
        bleed_applied,
        armour: armour_res,
        notes,
    }
}

/// Computes an 8-directional weapon-shaped telegraph tile zone aimed from `attacker_fp`
/// toward `target_fp`, guaranteed to overlap `target_fp` on the windup tick when in range.
/// Shapes: `"front"` (tight contact strip), `"line"` (corridor thrust), `"arc"` (wide cleave),
/// `"slam"` (heavy multi-tile slam / sweep).
pub fn compute_weapon_telegraph_tiles(
    grid: &TileGrid,
    attacker_fp: Footprint,
    target_fp: Footprint,
    reach: u32,
    shape: &str,
) -> Vec<(i32, i32)> {
    let (acx, acy) = attacker_fp.center_f32();
    let (tcx, tcy) = target_fp.center_f32();
    let dx = tcx - acx;
    let dy = tcy - acy;

    // Snap to 8 directions (cardinal or diagonal) using 22.5-degree ratio threshold (~0.414)
    let abs_x = dx.abs();
    let abs_y = dy.abs();
    let (dir_x, dir_y) = if abs_x < 0.001 && abs_y < 0.001 {
        (0, 1)
    } else if abs_x > abs_y * 2.414 {
        (if dx >= 0.0 { 1 } else { -1 }, 0)
    } else if abs_y > abs_x * 2.414 {
        (0, if dy >= 0.0 { 1 } else { -1 })
    } else {
        (if dx >= 0.0 { 1 } else { -1 }, if dy >= 0.0 { 1 } else { -1 })
    };

    let (depth, wing_pad) = match shape {
        "line" => (reach.max(2) as i32, 0i32),
        "front" => (reach.max(1) as i32, 0i32),
        "arc" => (reach.max(2) as i32, 1i32),
        _ => (reach.max(2) as i32, 1i32), // "slam"
    };

    let mut tiles = Vec::new();
    let push_tile = |tiles: &mut Vec<(i32, i32)>, x: i32, y: i32| {
        if let Some(kind) = grid.get(x, y) {
            if !matches!(
                kind,
                TileKind::Wall
                    | TileKind::Pillar
                    | TileKind::PropSolid
                    | TileKind::LinkedDoor { open: false, .. }
            ) && !attacker_fp.contains(x, y)
                && crate::fov::has_line_of_sight(grid, attacker_fp, Footprint::new(x, y, 1, 1))
                && !tiles.contains(&(x, y))
            {
                tiles.push((x, y));
            }
        }
    };

    // Always project the weapon zone from attacker toward target along the 8-way axis
    if dir_x != 0 && dir_y != 0 {
        // Diagonal 8-way projection anchored near the target footprint
        let tx0 = target_fp.x;
        let ty0 = target_fp.y;
        let tx1 = target_fp.x + target_fp.w as i32 - 1;
        let ty1 = target_fp.y + target_fp.h as i32 - 1;
        let extra = (depth - 1).max(0);
        let min_x = (tx0 - wing_pad).min(tx0 + if dir_x < 0 { -extra / 2 } else { 0 });
        let max_x = (tx1 + wing_pad).max(tx1 + if dir_x > 0 { extra / 2 } else { 0 });
        let min_y = (ty0 - wing_pad).min(ty0 + if dir_y < 0 { -extra / 2 } else { 0 });
        let max_y = (ty1 + wing_pad).max(ty1 + if dir_y > 0 { extra / 2 } else { 0 });
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                push_tile(&mut tiles, x, y);
            }
        }
    } else {
        // Cardinal projection centered on the target's cross-axis coordinate
        let (min_x, max_x, min_y, max_y) = if dir_x > 0 {
            (
                attacker_fp.x + attacker_fp.w as i32,
                attacker_fp.x + attacker_fp.w as i32 + depth - 1,
                attacker_fp.y - wing_pad,
                attacker_fp.y + attacker_fp.h as i32 - 1 + wing_pad,
            )
        } else if dir_x < 0 {
            (
                attacker_fp.x - depth,
                attacker_fp.x - 1,
                attacker_fp.y - wing_pad,
                attacker_fp.y + attacker_fp.h as i32 - 1 + wing_pad,
            )
        } else if dir_y > 0 {
            (
                attacker_fp.x - wing_pad,
                attacker_fp.x + attacker_fp.w as i32 - 1 + wing_pad,
                attacker_fp.y + attacker_fp.h as i32,
                attacker_fp.y + attacker_fp.h as i32 + depth - 1,
            )
        } else {
            (
                attacker_fp.x - wing_pad,
                attacker_fp.x + attacker_fp.w as i32 - 1 + wing_pad,
                attacker_fp.y - depth,
                attacker_fp.y - 1,
            )
        };
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                push_tile(&mut tiles, x, y);
            }
        }
    }

    // Guarantee invariant: if the target footprint is within reach, ensure at least its closest
    // walkable overlap tiles are included so the telegraph never whiffs at windup start.
    let overlaps_target = tiles.iter().any(|&(x, y)| target_fp.contains(x, y));
    if !overlaps_target && attacker_fp.edge_distance(target_fp) <= reach + 1 {
        for y in target_fp.y..(target_fp.y + target_fp.h as i32) {
            for x in target_fp.x..(target_fp.x + target_fp.w as i32) {
                push_tile(&mut tiles, x, y);
            }
        }
    }

    tiles.sort();
    tiles
}

/// Computes a multi-tile smash telegraph zone aimed from `attacker_fp` toward `target_fp`.
pub fn compute_ogre_telegraph_tiles(
    grid: &TileGrid,
    attacker_fp: Footprint,
    target_fp: Footprint,
    reach: u32,
) -> Vec<(i32, i32)> {
    compute_weapon_telegraph_tiles(grid, attacker_fp, target_fp, reach, "slam")
}

/// Returns true when a tile physically blocks projectile flight (walls, pillars, solid props, closed doors).
pub fn is_projectile_blocker(grid: &TileGrid, x: i32, y: i32) -> bool {
    match grid.get(x, y) {
        None => true,
        Some(
            TileKind::Wall
            | TileKind::Pillar
            | TileKind::PropSolid
            | TileKind::LinkedDoor { open: false, .. },
        ) => true,
        Some(_) => false,
    }
}

/// Traces an ordered projectile ray (`bolt_line`) from `attacker_fp` center through `target_fp`
/// up to `max_range` tiles (stopping cleanly at the first solid obstacle or 1 tile past `target_fp`).
/// Returned tiles are ordered strictly from shooter outward so execution can resolve cover/intercepts dynamically.
pub fn compute_bolt_line_tiles(
    grid: &TileGrid,
    attacker_fp: Footprint,
    target_fp: Footprint,
    max_range: u32,
) -> Vec<(i32, i32)> {
    let (acx, acy) = attacker_fp.center_f32();
    let (tcx, tcy) = target_fp.center_f32();
    let dx = tcx - acx;
    let dy = tcy - acy;
    let dist_center = (dx * dx + dy * dy).sqrt();
    if dist_center < 0.01 {
        return Vec::new();
    }
    let ux = dx / dist_center;
    let uy = dy / dist_center;
    // Extend cleanly through target footprint (+1.25 tiles past center), capped by weapon reach + footprint span
    let max_len = (dist_center + 1.25).min((max_range as f32) + 2.0);
    let step = 0.10f32;
    let steps = (max_len / step).ceil() as usize;
    let mut tiles: Vec<(i32, i32)> = Vec::new();
    for i in 1..=steps {
        let d = (i as f32) * step;
        let wx = acx + ux * d;
        let wy = acy + uy * d;
        let tx = wx.floor() as i32;
        let ty = wy.floor() as i32;
        if attacker_fp.contains(tx, ty) {
            continue;
        }
        if is_projectile_blocker(grid, tx, ty) {
            break;
        }
        if !tiles.contains(&(tx, ty)) {
            tiles.push((tx, ty));
        }
    }
    tiles
}

/// Returns `true` when `attacker` is pressured in close-quarters melee by an active hostile
/// (alive, alerted, non-prone, non-staggered) within `reg.combat.ranged_melee_pressure_range`.
pub fn is_ranged_cqc_pressured(
    attacker: &Actor,
    actors: &[Actor],
    now: u64,
    reg: &ContentRegistry,
) -> bool {
    let range = reg.combat.ranged_melee_pressure_range;
    actors.iter().any(|other| {
        other.id != attacker.id
            && other.is_alive()
            && other.is_hostile_to(attacker)
            && other.alert_state == crate::actor::AlertState::Alerted
            && !other.is_prone
            && !other.is_staggered_at(now)
            && attacker.footprint.edge_distance(other.footprint) <= range
    })
}

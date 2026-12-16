use rand::Rng;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::actor::Actor;
use crate::grid::{Footprint, TileGrid, TileKind};
use crate::items::{ArmourClass, ContentRegistry, HitZone, StanceDef, WeaponDef};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArmourResolution {
    pub zone: HitZone,
    pub armour_class: ArmourClass,
    pub item_name: String,
    pub gap_bypassed: bool,
    pub absorbed_slash: f32,
    pub absorbed_pierce: f32,
    pub absorbed_blunt: f32,
    pub shock_generated: f32,
    pub durability_lost: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttackOutcome {
    pub hit_zone: HitZone,
    pub blocked: bool,
    pub block_mitigated: i32,
    pub total_damage: i32,
    pub shock_damage: i32,
    pub impact_force: f32,
    pub stagger_applied: u32,
    pub bleed_applied: u32,
    pub armour: Option<ArmourResolution>,
    pub notes: Vec<String>,
}

pub fn pick_hit_zone(
    defender: &Actor,
    stance: Option<&StanceDef>,
    reg: &ContentRegistry,
    rng: &mut ChaCha8Rng,
) -> HitZone {
    if let Some(st) = stance {
        if st.target_weakest_zone {
            let mut best_zone = HitZone::Torso;
            let mut best_score = f32::MAX;
            let zones: &[HitZone] = if defender.available_zones.is_empty() {
                &HitZone::ALL
            } else {
                &defender.available_zones
            };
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
        if !st.preferred_zones.is_empty() && rng.gen_bool(0.72) {
            let idx = rng.gen_range(0..st.preferred_zones.len());
            return st.preferred_zones[idx];
        }
    }

    // Standard anatomical distribution weighted toward Torso/Hands/Head/Legs
    let roll = rng.gen_range(0..100);
    match roll {
        0..=14 => HitZone::Head,
        15..=54 => HitZone::Torso,
        55..=72 => HitZone::Hands,
        73..=91 => HitZone::Legs,
        _ => HitZone::Feet,
    }
}

/// Resolves an attack through shield/parry block, the single armour piece covering the struck
/// zone (Slash/Pierce/Blunt, Gap-Seeker coverage, blunt shock transmission), and the global accessory ward.
pub fn resolve_attack(
    attacker: &Actor,
    defender: &mut Actor,
    weapon: &WeaponDef,
    attacker_stance: Option<&StanceDef>,
    defender_stance: Option<&StanceDef>,
    flanking_bonus: bool,
    reg: &ContentRegistry,
    rng: &mut ChaCha8Rng,
) -> AttackOutcome {
    let hit_zone = pick_hit_zone(defender, attacker_stance, reg, rng);
    let mut notes = Vec::new();

    let slash_mult = attacker_stance.map(|s| s.slash_mult).unwrap_or(1.0);
    let pierce_mult = attacker_stance.map(|s| s.pierce_mult).unwrap_or(1.0);
    let blunt_mult = attacker_stance.map(|s| s.blunt_mult).unwrap_or(1.0);
    let stance_gap = attacker_stance.map(|s| s.gap_find_bonus).unwrap_or(0.0);
    let stagger_mult = attacker_stance.map(|s| s.stagger_mult).unwrap_or(1.0);

    let weapon_df = attacker
        .equipment
        .main_hand
        .as_ref()
        .map(|i| i.durability_factor())
        .unwrap_or(1.0);

    let mut rem_slash = weapon.slash_dmg as f32 * slash_mult * weapon_df;
    let mut rem_pierce = weapon.pierce_dmg as f32 * pierce_mult * weapon_df;
    let mut rem_blunt = weapon.blunt_dmg as f32 * blunt_mult * weapon_df;

    if flanking_bonus {
        rem_slash *= 1.15;
        rem_pierce *= 1.15;
        rem_blunt *= 1.10;
        notes.push("Flanking".to_string());
    }

    // Directional Shield or weapon parry block check
    let mut blocked = false;
    let mut block_mitigated = 0;
    let (acx, acy) = attacker.footprint.center_f32();
    let (dcx, dcy) = defender.footprint.center_f32();
    let to_att_x = acx - dcx;
    let to_att_y = acy - dcy;
    let len = (to_att_x * to_att_x + to_att_y * to_att_y)
        .sqrt()
        .max(0.001);
    let f_len = ((defender.facing.0 * defender.facing.0 + defender.facing.1 * defender.facing.1)
        as f32)
        .sqrt()
        .max(0.001);
    let dot = (to_att_x / len) * (defender.facing.0 as f32 / f_len)
        + (to_att_y / len) * (defender.facing.1 as f32 / f_len);
    let in_front_arc = dot >= -0.25;

    if !in_front_arc && !flanking_bonus {
        notes.push("Rear Flank".to_string());
    }

    if !flanking_bonus && in_front_arc {
        let shield_or_main = defender
            .equipment
            .off_weapon_def(reg)
            .or_else(|| defender.equipment.main_weapon_def(reg));
        if let Some(bdef) = shield_or_main {
            let def_block_bonus = defender_stance.map(|s| s.block_bonus).unwrap_or(0.0);
            let mut chance = (bdef.block_chance + def_block_bonus).clamp(0.0, 0.85);
            if defender.stagger_turns > 0 {
                chance *= 0.45;
            }
            if chance > 0.0 && rng.gen::<f32>() < chance {
                blocked = true;
                let mit = bdef.block_mitigation.clamp(0.1, 0.85);
                let before = rem_slash + rem_pierce + rem_blunt;
                rem_slash *= 1.0 - mit;
                rem_pierce *= 1.0 - mit;
                rem_blunt *= 1.0 - mit * 0.75;
                let after = rem_slash + rem_pierce + rem_blunt;
                block_mitigated = (before - after).round() as i32;
                notes.push(format!("Blocked ({})", bdef.name));
            }
        }
    }

    let total_gap_find = (weapon.gap_find_bonus + stance_gap).max(0.0);
    let mut armour_res = None;
    let mut blunt_shock = 0.0f32;

    if let Some(inst) = defender.equipment.armour.get_mut(&hit_zone) {
        if let (Some(def), Some(mat)) = (
            reg.armour.get(inst.def_id()),
            reg.materials.get(&inst.material_id),
        ) {
            let df = inst.durability_factor();
            let r_slash = def.base_slash_res * mat.slash_mult * df;
            let r_pierce = def.base_pierce_res * mat.pierce_mult * df;
            let r_blunt = def.base_blunt_res * mat.blunt_mult * df;

            // Pierce gap-finding check: can slip past high-tier but imperfect coverage
            let effective_cov = (def.coverage - total_gap_find).clamp(0.10, 1.0);
            let gap_bypassed = rem_pierce > 0.5 && rng.gen::<f32>() >= effective_cov;

            let mut abs_slash = 0.0f32;
            let mut abs_pierce = 0.0f32;
            let mut abs_blunt = 0.0f32;
            let mut shock_gen = 0.0f32;

            if !gap_bypassed {
                abs_slash = rem_slash.min(r_slash).max(0.0);
                rem_slash -= abs_slash;
                abs_pierce = rem_pierce.min(r_pierce).max(0.0);
                rem_pierce -= abs_pierce;
            } else {
                notes.push(format!("Gap bypass ({})", def.armour_class.label()));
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
                    shock_gen = rem_blunt * def.blunt_transmission * 0.65;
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
                shock_generated: shock_gen,
                durability_lost: dur_loss,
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

    let stagger_val = weapon.stagger_power as f32 * stagger_mult + (shock_damage as f32 * 0.8);
    let stagger_applied = if !blocked && stagger_val >= 18.0 && total_damage >= 4 {
        1
    } else if stagger_val >= 28.0 && total_damage >= 8 {
        1
    } else {
        0
    };
    let stagger_applied = if stagger_applied > 0
        && ward.stagger_resist_pct > 0
        && rng.gen_range(0..100u32) < ward.stagger_resist_pct
    {
        notes.push("Stagger resisted".to_string());
        0
    } else {
        stagger_applied
    };
    if stagger_applied > 0 {
        defender.stagger_turns = (defender.stagger_turns + stagger_applied).min(2);
        notes.push("Staggered".to_string());
    }

    let mut bleed_applied = if !blocked && rem_slash >= 5.0 && total_damage >= 5 {
        2
    } else {
        0
    };
    if bleed_applied > 0
        && ward.bleed_resist_pct > 0
        && rng.gen_range(0..100u32) < ward.bleed_resist_pct
    {
        notes.push("Bleed resisted".to_string());
        bleed_applied = 0;
    }
    if bleed_applied > 0 {
        defender.bleed_turns = (defender.bleed_turns + bleed_applied).min(3);
        notes.push("Bleeding".to_string());
    }

    let base_force = weapon.effective_knockback_force();
    let stance_force_mult = attacker_stance
        .map(|s| 0.55 * s.blunt_mult + 0.45 * s.stagger_mult)
        .unwrap_or(1.0);
    let block_force_mult = if blocked { 0.45 } else { 1.0 };
    let flank_force_mult = if flanking_bonus { 1.15 } else { 1.0 };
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
        block_mitigated,
        total_damage,
        shock_damage,
        impact_force,
        stagger_applied,
        bleed_applied,
        armour: armour_res,
        notes,
    }
}

/// Computes a multi-tile smash telegraph zone aimed from `attacker_fp` toward `target_fp`.
pub fn compute_ogre_telegraph_tiles(
    grid: &TileGrid,
    attacker_fp: Footprint,
    target_fp: Footprint,
    reach: u32,
) -> Vec<(i32, i32)> {
    let (acx, acy) = attacker_fp.center_f32();
    let (tcx, tcy) = target_fp.center_f32();
    let dx = tcx - acx;
    let dy = tcy - acy;

    let (dir_x, dir_y) = if dx.abs() >= dy.abs() {
        (if dx >= 0.0 { 1 } else { -1 }, 0)
    } else {
        (0, if dy >= 0.0 { 1 } else { -1 })
    };

    let depth = reach.max(2) as i32;
    let (min_x, max_x, min_y, max_y) = if dir_x > 0 {
        (
            attacker_fp.x + attacker_fp.w as i32,
            attacker_fp.x + attacker_fp.w as i32 + depth - 1,
            attacker_fp.y - 1,
            attacker_fp.y + attacker_fp.h as i32,
        )
    } else if dir_x < 0 {
        (
            attacker_fp.x - depth,
            attacker_fp.x - 1,
            attacker_fp.y - 1,
            attacker_fp.y + attacker_fp.h as i32,
        )
    } else if dir_y > 0 {
        (
            attacker_fp.x - 1,
            attacker_fp.x + attacker_fp.w as i32,
            attacker_fp.y + attacker_fp.h as i32,
            attacker_fp.y + attacker_fp.h as i32 + depth - 1,
        )
    } else {
        (
            attacker_fp.x - 1,
            attacker_fp.x + attacker_fp.w as i32,
            attacker_fp.y - depth,
            attacker_fp.y - 1,
        )
    };

    let mut tiles = Vec::new();
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            if let Some(kind) = grid.get(x, y) {
                if !matches!(kind, TileKind::Wall | TileKind::Pillar) {
                    tiles.push((x, y));
                }
            }
        }
    }
    tiles
}

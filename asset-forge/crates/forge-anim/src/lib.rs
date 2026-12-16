pub mod ik;
pub mod physics;
pub mod undulation;

use forge_geom::{CompiledAsset, EvaluatedSkeleton};
use forge_schema::{
    AnimConfig, ClipDef, ClipMode, ContactKind, ForgeConfig, PhysicsConfig, ResolvedChain,
    ResolvedCreature, StrikeStyleParams,
};
use glam::{EulerRot, Quat, Vec3};
use ik::{rotate_frame_to_tangent, solve_two_bone_ik};
use physics::{
    ballistic_swing_lift, compute_com, pendulum_walk_bob, traveling_wave_angle, zmp_lean_angles,
};
use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use undulation::solve_undulation;

#[derive(Debug, Clone)]
pub struct JointTrack {
    pub joint_index: usize,
    pub translations: Vec<[f32; 3]>,
    pub rotations: Vec<[f32; 4]>,
}

#[derive(Debug, Clone)]
pub struct AnimationClip {
    pub name: String,
    pub fps: f32,
    pub frame_count: usize,
    pub duration: f32,
    pub tracks: Vec<JointTrack>,
    pub strike_targets: Vec<[f32; 3]>,
}

pub fn generate_clips(creature: &ResolvedCreature, asset: &CompiledAsset) -> Vec<AnimationClip> {
    generate_clips_with_config(creature, asset, &ForgeConfig::default())
}

pub fn generate_clips_with_config(
    creature: &ResolvedCreature,
    asset: &CompiledAsset,
    cfg: &ForgeConfig,
) -> Vec<AnimationClip> {
    let Some(skel) = asset.skeleton.as_ref() else {
        return Vec::new();
    };
    if asset.bones.is_empty() {
        return Vec::new();
    }

    let phys_cfg = creature.physics.as_ref().unwrap_or(&cfg.physics);
    let anim_cfg = creature.anim.as_ref().unwrap_or(&cfg.anim);

    anim_cfg
        .clips
        .iter()
        .map(|clip_def| sample_clip(clip_def, creature, skel, phys_cfg, anim_cfg))
        .collect()
}

fn lookup_strike_style(style_name: &str, anim_cfg: &AnimConfig) -> StrikeStyleParams {
    anim_cfg
        .strike_styles
        .get(style_name)
        .cloned()
        .unwrap_or_default()
}

fn sample_clip(
    clip_def: &ClipDef,
    creature: &ResolvedCreature,
    skel: &EvaluatedSkeleton,
    phys_cfg: &PhysicsConfig,
    anim_cfg: &AnimConfig,
) -> AnimationClip {
    let frame_count = clip_def.frame_count.max(1);
    let fps = clip_def.fps.max(1.0);
    let mode = clip_def.mode;

    let num_joints = skel.bones.len();
    let mut tracks: Vec<JointTrack> = (0..num_joints)
        .map(|j| JointTrack {
            joint_index: j,
            translations: Vec::with_capacity(frame_count),
            rotations: Vec::with_capacity(frame_count),
        })
        .collect();

    let chain_specs: BTreeMap<&str, &ResolvedChain> = creature
        .chains
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    let mut strike_targets: Vec<[f32; 3]> = Vec::new();
    let mut primary_strike_target: Option<Vec3> = None;
    let mut primary_strike_style: Option<String> = None;
    let mut primary_reach_ext = 0.0f32;
    let mut avg_leg_len = 0.0f32;
    let mut leg_count = 0usize;
    let mut has_undulation = false;

    for ch in &creature.chains {
        if let Some(strike) = &ch.roles.combat_strike {
            if let Some(tp) = strike.target_point {
                strike_targets.push(tp);
                if primary_strike_target.is_none() {
                    primary_strike_target = Some(Vec3::from(tp));
                    primary_strike_style = Some(strike.style.clone());
                    primary_reach_ext = strike.reach_extension;
                }
            } else if primary_strike_style.is_none() {
                primary_strike_style = Some(strike.style.clone());
                primary_reach_ext = strike.reach_extension;
            }
        }
        if ch.roles.locomotion.is_some() {
            let l: f32 = ch.segments.iter().map(|s| s.length).sum();
            avg_leg_len += l;
            leg_count += 1;
        }
        if ch.roles.undulation.is_some() {
            has_undulation = true;
        }
    }
    if leg_count > 0 {
        avg_leg_len /= leg_count as f32;
    } else {
        avg_leg_len = 0.5;
    }

    let primary_style_params = primary_strike_style
        .as_deref()
        .map(|s| lookup_strike_style(s, anim_cfg))
        .unwrap_or_default();

    let mut frame_world_pos: Vec<Vec<Vec3>> = Vec::with_capacity(frame_count);
    let mut frame_world_rot: Vec<Vec<Quat>> = Vec::with_capacity(frame_count);

    for f in 0..frame_count {
        let u = if frame_count > 1 {
            f as f32 / (frame_count - 1) as f32
        } else {
            0.0
        };
        let cycle_u = match mode {
            ClipMode::Idle | ClipMode::Walk => f as f32 / frame_count as f32,
            ClipMode::Attack | ClipMode::Hit | ClipMode::Death => u,
        };

        let mut world_pos: Vec<Vec3> = skel.bones.iter().map(|b| b.world_pos).collect();
        let mut world_rot: Vec<Quat> = skel.bones.iter().map(|b| b.world_rot).collect();

        let (root_dx, root_dy, root_dz, root_pitch, root_yaw, root_roll) = match mode {
            ClipMode::Idle => {
                let breath = (cycle_u * TAU).sin();
                (
                    0.0,
                    breath * anim_cfg.idle_breath_bob,
                    0.0,
                    breath * anim_cfg.idle_breath_pitch,
                    0.0,
                    0.0,
                )
            }
            ClipMode::Walk => {
                let bob = if leg_count > 0 {
                    pendulum_walk_bob(avg_leg_len, cycle_u, phys_cfg)
                } else {
                    0.0
                };
                let sway = (cycle_u * TAU).sin();
                let lat_shift = if leg_count == 2 {
                    -sway * phys_cfg.biped_lateral_shift
                } else {
                    -sway * phys_cfg.multipod_lateral_shift
                };
                let (zmp_pitch, zmp_roll) = zmp_lean_angles(sway * 0.6, 0.35, phys_cfg);
                (
                    lat_shift,
                    bob,
                    0.0,
                    anim_cfg.walk_forward_pitch + zmp_pitch * 0.5,
                    sway * anim_cfg.walk_yaw_sway,
                    sway * anim_cfg.walk_roll_sway + zmp_roll * 0.4,
                )
            }
            ClipMode::Attack => {
                let env = attack_impulse_envelope(cycle_u, anim_cfg);
                let lunge_z = if has_undulation {
                    0.0
                } else {
                    env * primary_reach_ext * anim_cfg.attack_lunge_reach_scale
                };
                let twist =
                    attack_spine_twist(cycle_u, anim_cfg) * primary_style_params.spine_twist_scale;
                let pitch =
                    attack_spine_pitch(cycle_u, anim_cfg) * primary_style_params.spine_pitch_scale;
                let drop_y = if has_undulation {
                    0.0
                } else {
                    -env.max(0.0)
                        * (avg_leg_len * phys_cfg.lunge_crouch_ratio).min(phys_cfg.max_lunge_crouch)
                };
                (0.0, drop_y, lunge_z, pitch, twist, 0.0)
            }
            ClipMode::Hit => {
                let recoil = if cycle_u < 0.28 {
                    smoothstep(cycle_u / 0.28)
                } else {
                    1.0 - smoothstep((cycle_u - 0.28) / 0.72)
                };
                let dz = if has_undulation {
                    0.0
                } else {
                    recoil * anim_cfg.hit_recoil_z
                };
                let dy = if has_undulation {
                    0.0
                } else {
                    -recoil * 0.035
                };
                (0.0, dy, dz, recoil * anim_cfg.hit_recoil_pitch, recoil * 0.14, 0.0)
            }
            ClipMode::Death => {
                let fall = (cycle_u / 0.80).clamp(0.0, 1.0);
                let fall_sq = fall * fall;
                let root_y = skel.bones.first().map(|b| b.world_pos.y).unwrap_or(0.8);
                let dy = if has_undulation {
                    0.0
                } else {
                    -fall_sq * (root_y * anim_cfg.death_drop_ratio)
                };
                let dz = if has_undulation {
                    0.0
                } else {
                    -fall_sq * (root_y * 0.35)
                };
                (
                    0.0,
                    dy,
                    dz,
                    fall_sq * anim_cfg.death_collapse_pitch,
                    fall_sq * 0.18,
                    fall_sq * 0.12,
                )
            }
        };

        // Pass A: Propagate root motion to root-parented non-undulating chains
        for id in &skel.chain_order {
            let eval_ch = &skel.chains[id];
            let spec = chain_specs[id.as_str()];
            let first_j = eval_ch.first_joint_index;
            let n_seg = eval_ch.segments.len();

            if eval_ch.parent == "root" && spec.roles.undulation.is_none() {
                let delta_q = Quat::from_euler(EulerRot::XYZ, root_pitch, root_yaw, root_roll);
                let pivot = skel.bones[first_j].world_pos + Vec3::new(root_dx, root_dy, root_dz);
                let mut cur_pos = pivot;
                for i in 0..n_seg {
                    let j = first_j + i;
                    let frac = (i as f32 + 1.0) / n_seg as f32;
                    let seg_q = Quat::IDENTITY.slerp(delta_q, frac);
                    world_pos[j] = cur_pos;
                    world_rot[j] = (seg_q * skel.bones[j].world_rot).normalize();
                    let new_t = (world_rot[j] * Vec3::Y).normalize();
                    cur_pos += new_t * skel.bones[j].length;
                }
            } else if eval_ch.parent != "root" {
                propagate_from_parent(eval_ch, skel, &mut world_pos, &mut world_rot);
            }
        }

        // Compute mass-weighted horizontal CoM and midfoot support centroid
        let com = compute_com(&skel.bones, &world_pos, &world_rot);
        let mut support_sum_z = 0.0f32;
        let mut support_count = 0usize;
        for id in &skel.chain_order {
            let spec = chain_specs[id.as_str()];
            if let Some(loc) = &spec.roles.locomotion {
                let eval_ch = &skel.chains[id];
                let n_seg = eval_ch.segments.len();
                let use_ankle = loc.foot_align_ground && n_seg >= 3;
                let ik_len = if use_ankle { n_seg - 1 } else { n_seg };
                if ik_len >= 2 {
                    let ankle_z = eval_ch.segments[ik_len - 1].end.z;
                    let foot_mid_z = if use_ankle {
                        ankle_z + eval_ch.segments[n_seg - 1].length * phys_cfg.foot_mid_ratio
                    } else {
                        ankle_z
                    };
                    support_sum_z += foot_mid_z;
                    support_count += 1;
                }
            }
        }
        let balance_dz = if support_count > 0 {
            com.z - (support_sum_z / support_count as f32)
        } else {
            0.0
        };

        // Pass B: Topological role evaluation
        for id in &skel.chain_order {
            let eval_ch = &skel.chains[id];
            let spec = chain_specs[id.as_str()];

            if eval_ch.parent != "root" {
                propagate_from_parent(eval_ch, skel, &mut world_pos, &mut world_rot);
            }

            if let Some(und) = &spec.roles.undulation {
                solve_undulation(
                    mode,
                    cycle_u,
                    und,
                    anim_cfg,
                    primary_strike_target,
                    eval_ch,
                    skel,
                    &mut world_pos,
                    &mut world_rot,
                );
            }

            apply_chain_roles(
                mode,
                cycle_u,
                balance_dz,
                root_dz,
                spec,
                eval_ch,
                skel,
                anim_cfg,
                &mut world_pos,
                &mut world_rot,
            );
        }

        frame_world_pos.push(world_pos);
        frame_world_rot.push(world_rot);
    }

    let mut prev_quats: Vec<Option<Quat>> = vec![None; num_joints];
    for f in 0..frame_count {
        let wp = &frame_world_pos[f];
        let wr = &frame_world_rot[f];

        for j in 0..num_joints {
            let (local_t, mut local_r) = if let Some(pj) = skel.bones[j].parent_joint {
                let inv_p = wr[pj].inverse();
                let lt = inv_p * (wp[j] - wp[pj]);
                let lr = (inv_p * wr[j]).normalize();
                (lt, lr)
            } else {
                (wp[j], wr[j].normalize())
            };

            if let Some(pq) = prev_quats[j] {
                if pq.dot(local_r) < 0.0 {
                    local_r = -local_r;
                }
            }
            prev_quats[j] = Some(local_r);

            tracks[j].translations.push(local_t.to_array());
            tracks[j].rotations.push(local_r.to_array());
        }
    }

    AnimationClip {
        name: clip_def.name.clone(),
        fps,
        frame_count,
        duration: if frame_count > 1 {
            (frame_count - 1) as f32 / fps
        } else {
            0.0
        },
        tracks,
        strike_targets,
    }
}

fn propagate_from_parent(
    eval_ch: &forge_geom::skeleton::EvaluatedChain,
    skel: &EvaluatedSkeleton,
    world_pos: &mut [Vec3],
    world_rot: &mut [Quat],
) {
    let Some(pj) = eval_ch.parent_joint else {
        return;
    };
    let first_j = eval_ch.first_joint_index;
    let n_seg = eval_ch.segments.len();
    let parent_rest_pos = skel.bones[pj].world_pos;
    let parent_rest_rot = skel.bones[pj].world_rot;
    let parent_anim_pos = world_pos[pj];
    let parent_anim_rot = world_rot[pj];
    let delta_rot = parent_anim_rot * parent_rest_rot.inverse();

    for i in 0..n_seg {
        let j = first_j + i;
        let rel = skel.bones[j].world_pos - parent_rest_pos;
        world_pos[j] = parent_anim_pos + delta_rot * rel;
        world_rot[j] = (delta_rot * skel.bones[j].world_rot).normalize();
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_chain_roles(
    mode: ClipMode,
    u: f32,
    balance_dz: f32,
    root_lunge_z: f32,
    spec: &ResolvedChain,
    eval_ch: &forge_geom::skeleton::EvaluatedChain,
    skel: &EvaluatedSkeleton,
    anim_cfg: &AnimConfig,
    world_pos: &mut [Vec3],
    world_rot: &mut [Quat],
) {
    let first_j = eval_ch.first_joint_index;
    let n_seg = eval_ch.segments.len();
    if n_seg == 0 {
        return;
    }

    if let Some(sens) = &spec.roles.sensory {
        let sway = match mode {
            ClipMode::Idle => (u * TAU).sin() * anim_cfg.sensory_idle_sway,
            ClipMode::Walk => (u * TAU).cos() * anim_cfg.sensory_walk_sway,
            ClipMode::Attack => {
                -attack_spine_twist(u, anim_cfg) * anim_cfg.sensory_attack_counter_twist
            }
            ClipMode::Hit => -0.18 * (1.0 - (u - 0.28).abs().min(1.0)),
            ClipMode::Death => 0.12 * u,
        };
        let pitch = match mode {
            ClipMode::Idle => (u * TAU).cos() * anim_cfg.sensory_idle_pitch * sens.bob_gain,
            ClipMode::Walk => anim_cfg.sensory_walk_pitch * sens.forward_look_gain,
            ClipMode::Attack => anim_cfg.sensory_attack_pitch * sens.forward_look_gain,
            ClipMode::Hit => -0.22 * (1.0 - (u - 0.28).abs().min(1.0)),
            ClipMode::Death => -0.15 * u,
        };
        let q = Quat::from_euler(EulerRot::XYZ, pitch, sway, 0.0);
        let mut cur = world_pos[first_j];
        for i in 0..n_seg {
            let j = first_j + i;
            world_pos[j] = cur;
            world_rot[j] = (q * world_rot[j]).normalize();
            cur += (world_rot[j] * Vec3::Y).normalize() * skel.bones[j].length;
        }
    }

    if let Some(cb) = &spec.roles.counterbalance {
        let phase = (u + cb.lag_phase).rem_euclid(1.0);
        let amp_scale = match mode {
            ClipMode::Idle => anim_cfg.counterbalance_idle_scale,
            ClipMode::Walk => anim_cfg.counterbalance_walk_scale,
            ClipMode::Attack => anim_cfg.counterbalance_attack_scale,
            ClipMode::Hit => anim_cfg.counterbalance_walk_scale * 1.1,
            ClipMode::Death => anim_cfg.counterbalance_idle_scale * (1.0 - u),
        };
        let mut cur = world_pos[first_j];
        for i in 0..n_seg {
            let j = first_j + i;
            let s = i as f32 / n_seg.max(1) as f32;
            let yaw = traveling_wave_angle(
                s,
                phase,
                anim_cfg.counterbalance_wavelength_yaw,
                anim_cfg.counterbalance_base_yaw * cb.sway_gain * amp_scale,
            );
            let pitch = traveling_wave_angle(
                s,
                phase * 2.0,
                anim_cfg.counterbalance_wavelength_pitch,
                anim_cfg.counterbalance_base_pitch * cb.sway_gain * amp_scale,
            );
            let q = Quat::from_euler(EulerRot::XYZ, pitch, yaw, 0.0);
            world_pos[j] = cur;
            world_rot[j] = (q * world_rot[j]).normalize();
            cur += (world_rot[j] * Vec3::Y).normalize() * skel.bones[j].length;
        }
    }

    if mode != ClipMode::Death {
    if let Some(loc) = &spec.roles.locomotion {
        let use_ankle = loc.foot_align_ground && n_seg >= 3;
        let ik_len = if use_ankle { n_seg - 1 } else { n_seg };
        if ik_len >= 2 {
            let j0 = first_j + (ik_len - 2);
            let j1 = first_j + (ik_len - 1);
            let rest_ankle = eval_ch.segments[ik_len - 1].end;
            let neutral_ankle = rest_ankle + Vec3::new(0.0, 0.0, balance_dz);
            let stance_off = Vec3::from(loc.idle_stance_offset);

            let (target, foot_pitch) = match mode {
                ClipMode::Idle | ClipMode::Hit => (neutral_ankle + stance_off, 0.0f32),
                ClipMode::Death => (neutral_ankle + stance_off, 0.0f32),
                ClipMode::Attack => {
                    let step_z = if loc.idle_stance_offset[2] >= 0.0 {
                        root_lunge_z.max(0.0) * anim_cfg.attack_lead_step_scale
                    } else {
                        0.0
                    };
                    let step_lift = if step_z > 0.02 {
                        let lift_u = ((u - 0.25) / 0.25).clamp(0.0, 1.0);
                        ballistic_swing_lift(lift_u, loc.lift_height * anim_cfg.attack_lead_lift_scale)
                    } else {
                        0.0
                    };
                    (
                        neutral_ankle + stance_off + Vec3::new(0.0, step_lift, step_z),
                        0.0,
                    )
                }
                ClipMode::Walk => {
                    let cyc = (u + loc.phase).rem_euclid(1.0);
                    if cyc < loc.duty_factor {
                        let s = cyc / loc.duty_factor.max(0.01);
                        let z_off = (0.5 - s) * loc.stride_length;
                        (neutral_ankle + Vec3::new(0.0, 0.0, z_off), 0.0)
                    } else {
                        let s = (cyc - loc.duty_factor) / (1.0 - loc.duty_factor).max(0.01);
                        let z_off = (-0.5 + s) * loc.stride_length;
                        let y_off = ballistic_swing_lift(s, loc.lift_height);
                        (
                            neutral_ankle + Vec3::new(0.0, y_off, z_off),
                            ballistic_swing_lift(s, anim_cfg.walk_swing_foot_pitch),
                        )
                    }
                }
            };

            let root_p = world_pos[j0];
            let l1 = skel.bones[j0].length;
            let l2 = skel.bones[j1].length;
            let pole = Vec3::from(loc.pole_hint);
            let (p0, p1, p2) = solve_two_bone_ik(
                root_p,
                l1,
                l2,
                target,
                pole,
                anim_cfg.ik_min_reach_margin,
                anim_cfg.ik_max_reach_ratio,
            );

            world_pos[j0] = p0;
            world_rot[j0] = rotate_frame_to_tangent(skel.bones[j0].world_rot, p1 - p0);
            world_pos[j1] = p1;
            world_rot[j1] = rotate_frame_to_tangent(skel.bones[j1].world_rot, p2 - p1);

            if use_ankle {
                let j_foot = first_j + (n_seg - 1);
                world_pos[j_foot] = p2;
                let rest_foot_t = (skel.bones[j_foot].world_rot * Vec3::Y).normalize();
                let pitch_q = Quat::from_rotation_x(foot_pitch);
                world_rot[j_foot] =
                    rotate_frame_to_tangent(skel.bones[j_foot].world_rot, pitch_q * rest_foot_t);
            }
        }
    }
    }

    if mode == ClipMode::Attack {
        if let Some(strike) = &spec.roles.combat_strike {
            solve_combat_strike(u, strike, anim_cfg, eval_ch, skel, world_pos, world_rot);
            return;
        }
    }

    if mode != ClipMode::Death {
    if let Some(manip) = &spec.roles.manipulation {
        if n_seg >= 2 {
            let j0 = first_j + (n_seg - 2);
            let j1 = first_j + (n_seg - 1);
            let rest_tip = eval_ch.segments[n_seg - 1].end;
            let extra = match mode {
                ClipMode::Idle => Vec3::new(0.0, (u * TAU).sin() * anim_cfg.idle_breath_bob * 1.5, 0.0),
                ClipMode::Walk => {
                    let phase = (u + manip.swing_phase).rem_euclid(1.0);
                    let swing = (phase * TAU).cos() * manip.swing_amplitude;
                    Vec3::new(0.0, swing.abs() * 0.04, swing)
                }
                ClipMode::Attack => Vec3::new(0.0, 0.03, -0.05),
                ClipMode::Hit => {
                    let recoil = if u < 0.28 { smoothstep(u / 0.28) } else { 1.0 - smoothstep((u - 0.28) / 0.72) };
                    Vec3::new(0.0, 0.06 * recoil, -0.10 * recoil)
                }
                ClipMode::Death => Vec3::ZERO,
            };
            let target = rest_tip + Vec3::from(manip.guard_offset) + extra;
            let (p0, p1, p2) = solve_two_bone_ik(
                world_pos[j0],
                skel.bones[j0].length,
                skel.bones[j1].length,
                target,
                Vec3::from(manip.pole_hint),
                anim_cfg.ik_min_reach_margin,
                anim_cfg.ik_max_reach_ratio,
            );
            world_pos[j0] = p0;
            world_rot[j0] = rotate_frame_to_tangent(skel.bones[j0].world_rot, p1 - p0);
            world_pos[j1] = p1;
            world_rot[j1] = rotate_frame_to_tangent(skel.bones[j1].world_rot, p2 - p1);
        }
    }
    }
}

fn solve_combat_strike(
    u: f32,
    strike: &forge_schema::CombatStrikeRole,
    anim_cfg: &AnimConfig,
    eval_ch: &forge_geom::skeleton::EvaluatedChain,
    skel: &EvaluatedSkeleton,
    world_pos: &mut [Vec3],
    world_rot: &mut [Quat],
) {
    let first_j = eval_ch.first_joint_index;
    let n_seg = eval_ch.segments.len();
    let rest_tip = eval_ch.segments[n_seg - 1].end;
    let contact_off_local = Vec3::from(strike.contact_offset);
    let style_params = lookup_strike_style(&strike.style, anim_cfg);

    let contact_kind = strike.contact_kind.unwrap_or(ContactKind::Edge);

    let impact_tip_target = if let Some(tp) = strike.target_point {
        let target_world = Vec3::from(tp);
        let root_p = world_pos[first_j];
        let to_target = (target_world - root_p).normalize_or_zero();
        let contact_len = contact_off_local.length();
        match contact_kind {
            ContactKind::Point => target_world - to_target * (contact_len * style_params.contact_back_scale),
            ContactKind::Edge | ContactKind::Blunt => {
                let back_dir = (to_target + Vec3::new(0.0, -0.2, 0.0)).normalize_or_zero();
                target_world - back_dir * (contact_len * style_params.contact_back_scale)
            }
            ContactKind::Jaws | ContactKind::Claws => {
                target_world - to_target * (contact_len * style_params.contact_back_scale)
            }
        }
    } else {
        rest_tip + Vec3::from(strike.impact_offset)
    };

    let windup_tip_target = rest_tip + Vec3::from(strike.windup_offset);
    let target = sample_strike_trajectory(
        u,
        &style_params,
        anim_cfg,
        rest_tip,
        windup_tip_target,
        impact_tip_target,
    );

    if n_seg >= 2 {
        let j0 = first_j + (n_seg - 2);
        let j1 = first_j + (n_seg - 1);
        let (p0, p1, p2) = solve_two_bone_ik(
            world_pos[j0],
            skel.bones[j0].length,
            skel.bones[j1].length,
            target,
            Vec3::from(strike.pole_hint),
            anim_cfg.ik_min_reach_margin,
            anim_cfg.ik_max_reach_ratio,
        );
        world_pos[j0] = p0;
        world_rot[j0] = rotate_frame_to_tangent(skel.bones[j0].world_rot, p1 - p0);
        world_pos[j1] = p1;

        let base_wrist_rot = rotate_frame_to_tangent(skel.bones[j1].world_rot, p2 - p1);
        let wrist_snap = if let Some(tp) = strike.target_point {
            let w_end = anim_cfg.attack_windup_end.clamp(0.05, 0.9);
            let windup_w = if u < w_end {
                smoothstep(u / w_end)
            } else {
                1.0 - smoothstep((u - w_end) / 0.14)
            };
            let impact_w = impact_bell(u, anim_cfg);
            match contact_kind {
                ContactKind::Point => {
                    if impact_w > 0.01 {
                        let to_tgt = (Vec3::from(tp) - p2).normalize_or_zero();
                        let cur_dir = (base_wrist_rot * Vec3::Y).normalize();
                        Quat::IDENTITY.slerp(
                            Quat::from_rotation_arc(cur_dir, to_tgt),
                            impact_w * style_params.point_align_weight,
                        )
                    } else {
                        Quat::IDENTITY
                    }
                }
                ContactKind::Edge | ContactKind::Blunt => {
                    let ew = style_params.wrist_windup_euler;
                    let es = style_params.wrist_snap_euler;
                    let rx = ew[0] * windup_w + es[0] * impact_w;
                    let ry = ew[1] * windup_w + es[1] * impact_w;
                    let rz = ew[2] * windup_w + es[2] * impact_w;
                    Quat::from_euler(EulerRot::XYZ, rx, ry, rz)
                }
                _ => Quat::IDENTITY,
            }
        } else {
            Quat::IDENTITY
        };
        world_rot[j1] = (wrist_snap * base_wrist_rot).normalize();
    } else {
        let j0 = first_j;
        let w_end = anim_cfg.attack_windup_end.clamp(0.05, 0.9);
        let i_end = anim_cfg.attack_impact_end.clamp(w_end + 0.02, 0.98);
        if contact_kind == ContactKind::Jaws {
            let open = style_params.jaw_open_rad;
            let bite = style_params.jaw_bite_rad;
            let jaw_ang = if u < w_end {
                open * smoothstep(u / w_end)
            } else if u < i_end {
                open * (1.0 - smoothstep((u - w_end) / (i_end - w_end))) + bite
            } else {
                bite * (1.0 - smoothstep((u - i_end) / (1.0 - i_end)))
            };
            let q = Quat::from_rotation_x(jaw_ang);
            world_rot[j0] = (world_rot[j0] * q).normalize();
        } else {
            let dir = (target - world_pos[j0]).normalize_or_zero();
            world_rot[j0] = rotate_frame_to_tangent(skel.bones[j0].world_rot, dir);
        }
    }
}

fn sample_strike_trajectory(
    u: f32,
    style: &StrikeStyleParams,
    anim_cfg: &AnimConfig,
    rest: Vec3,
    windup: Vec3,
    impact: Vec3,
) -> Vec3 {
    let w_end = anim_cfg.attack_windup_end.clamp(0.05, 0.9);
    let i_end = anim_cfg.attack_impact_end.clamp(w_end + 0.02, 0.98);
    if u < w_end {
        let t = smoothstep(u / w_end);
        rest.lerp(windup, t)
    } else if u < i_end {
        let t = smoothstep((u - w_end) / (i_end - w_end));
        let base = windup.lerp(impact, t);
        let arc = Vec3::from(style.arc_offset) * (t * PI).sin();
        base + arc
    } else {
        let t = smoothstep((u - i_end) / (1.0 - i_end));
        impact.lerp(rest, t)
    }
}

fn impact_bell(u: f32, anim_cfg: &AnimConfig) -> f32 {
    let w_end = anim_cfg.attack_windup_end.clamp(0.05, 0.9);
    let i_end = anim_cfg.attack_impact_end.clamp(w_end + 0.02, 0.98);
    let center = i_end;
    let half_w = (i_end - w_end).max(0.10);
    let dist = (u - center).abs() / half_w;
    (1.0 - dist).clamp(0.0, 1.0)
}

fn attack_impulse_envelope(u: f32, anim_cfg: &AnimConfig) -> f32 {
    let w_end = anim_cfg.attack_windup_end.clamp(0.05, 0.9);
    let i_end = anim_cfg.attack_impact_end.clamp(w_end + 0.02, 0.98);
    let r = anim_cfg.attack_windup_recoil;
    if u < w_end {
        r * smoothstep(u / w_end)
    } else if u < i_end {
        r + (1.0 - r) * smoothstep((u - w_end) / (i_end - w_end))
    } else {
        1.0 - smoothstep((u - i_end) / (1.0 - i_end))
    }
}

fn attack_spine_twist(u: f32, anim_cfg: &AnimConfig) -> f32 {
    let w_end = anim_cfg.attack_windup_end.clamp(0.05, 0.9);
    let i_end = anim_cfg.attack_impact_end.clamp(w_end + 0.02, 0.98);
    let tw = anim_cfg.attack_spine_twist_windup;
    let tf = anim_cfg.attack_spine_twist_follow;
    if u < w_end {
        tw * smoothstep(u / w_end)
    } else if u < i_end {
        tw + (tf - tw) * smoothstep((u - w_end) / (i_end - w_end))
    } else {
        tf * (1.0 - smoothstep((u - i_end) / (1.0 - i_end)))
    }
}

fn attack_spine_pitch(u: f32, anim_cfg: &AnimConfig) -> f32 {
    let w_end = anim_cfg.attack_windup_end.clamp(0.05, 0.9);
    let i_end = anim_cfg.attack_impact_end.clamp(w_end + 0.02, 0.98);
    let pw = anim_cfg.attack_spine_pitch_windup;
    let pf = anim_cfg.attack_spine_pitch_follow;
    if u < w_end {
        pw * smoothstep(u / w_end)
    } else if u < i_end {
        pw + (pf - pw) * smoothstep((u - w_end) / (i_end - w_end))
    } else {
        pf * (1.0 - smoothstep((u - i_end) / (1.0 - i_end)))
    }
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

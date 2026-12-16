use crate::ik::rotate_frame_to_tangent;
use crate::physics::traveling_wave_angle;
use forge_geom::skeleton::{EvaluatedChain, EvaluatedSkeleton};
use forge_schema::{AnimConfig, ClipMode, UndulationRole};
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

/// Solve accurate serpentine muscle locomotion & coiled strike mechanics for `UndulationRole` chains,
/// driven purely by `UndulationRole` and `AnimConfig`.
#[allow(clippy::too_many_arguments)]
pub fn solve_undulation(
    mode: ClipMode,
    u: f32,
    und: &UndulationRole,
    anim_cfg: &AnimConfig,
    strike_target: Option<Vec3>,
    eval_ch: &EvaluatedChain,
    skel: &EvaluatedSkeleton,
    world_pos: &mut [Vec3],
    world_rot: &mut [Quat],
) {
    let first_j = eval_ch.first_joint_index;
    let n_seg = eval_ch.segments.len();
    if n_seg < 2 {
        return;
    }

    let rest_dir = (eval_ch.segments[n_seg - 1].end - eval_ch.segments[0].start).normalize_or_zero();
    let tail_to_head = rest_dir.z >= 0.0;

    let mut seg_yaws = vec![0.0f32; n_seg];
    let mut seg_pitches = vec![0.0f32; n_seg];

    let w_end = anim_cfg.attack_windup_end.clamp(0.05, 0.9);
    let i_end = anim_cfg.attack_impact_end.clamp(w_end + 0.02, 0.98);
    let anchor_split = anim_cfg.undulation_anchor_split.clamp(0.1, 0.9);

    match mode {
        ClipMode::Idle => {
            for i in 0..n_seg {
                let frac = i as f32 / (n_seg - 1).max(1) as f32;
                let s = if tail_to_head { 1.0 - frac } else { frac };
                let env = (s * PI).sin().max(0.25);
                let breath = (u * TAU).sin() * 0.08;
                seg_yaws[i] = traveling_wave_angle(
                    s,
                    0.15 + breath * 0.25,
                    und.wavelength * 0.9,
                    und.amplitude_rad * anim_cfg.undulation_idle_amp_scale * env,
                );
                if s < 0.28 {
                    let lift = (1.0 - s / 0.28) * anim_cfg.undulation_idle_head_lift;
                    seg_pitches[i] = lift + breath * 0.06;
                }
            }
        }
        ClipMode::Walk => {
            for i in 0..n_seg {
                let frac = i as f32 / (n_seg - 1).max(1) as f32;
                let s = if tail_to_head { 1.0 - frac } else { frac };
                let head_damp = 1.0 - und.head_stabilize * (1.0 - (s * 2.8).min(1.0));
                let tail_taper = 1.0 - 0.18 * s * s;
                let amp = und.amplitude_rad * head_damp * tail_taper;
                seg_yaws[i] = traveling_wave_angle(s, u, und.wavelength, amp);
            }
        }
        ClipMode::Attack => {
            let coil_factor = if u < w_end {
                smoothstep(u / w_end)
            } else if u < i_end {
                1.0 - smoothstep((u - w_end) / (i_end - w_end)) * 1.15
            } else {
                let t = smoothstep((u - i_end) / (1.0 - i_end));
                -0.15 * (1.0 - t) + 0.35 * t
            };

            let mid_impact = 0.5 * (w_end + i_end);
            let lunge_elev = if u < w_end {
                anim_cfg.undulation_strike_elev * smoothstep(u / w_end)
            } else if u < i_end {
                anim_cfg.undulation_strike_elev
                    + 0.16 * (1.0 - ((u - mid_impact) / ((i_end - w_end) * 0.5)).abs().min(1.0))
            } else {
                anim_cfg.undulation_strike_elev * 0.8 * (1.0 - smoothstep((u - i_end) / (1.0 - i_end)))
            };

            let target_dir_yaw = if let Some(tgt) = strike_target {
                let base_p = eval_ch.segments[0].start;
                let d = tgt - base_p;
                d.x.atan2(d.z.max(0.05)).clamp(-0.6, 0.6)
            } else {
                0.0
            };

            for i in 0..n_seg {
                let frac = i as f32 / (n_seg - 1).max(1) as f32;
                let s = if tail_to_head { 1.0 - frac } else { frac };
                if s >= anchor_split {
                    seg_yaws[i] =
                        traveling_wave_angle(s, 0.25, und.wavelength, und.amplitude_rad * 0.85);
                } else {
                    let ant_t = 1.0 - (s / anchor_split);
                    let coil_wave = (s * TAU * 2.2).sin()
                        * und.amplitude_rad
                        * anim_cfg.undulation_coil_amp_scale
                        * und.strike_coil_gain;
                    seg_yaws[i] = coil_wave * coil_factor.max(0.0)
                        + target_dir_yaw * (1.0 - coil_factor.clamp(0.0, 1.0)) * 0.35;
                    seg_pitches[i] = lunge_elev * ant_t;
                }
            }
        }
        ClipMode::Hit => {
            let spasm = if u < 0.3 { smoothstep(u / 0.3) } else { 1.0 - smoothstep((u - 0.3) / 0.7) };
            for i in 0..n_seg {
                let frac = i as f32 / (n_seg - 1).max(1) as f32;
                let s = if tail_to_head { 1.0 - frac } else { frac };
                seg_yaws[i] = traveling_wave_angle(s, 0.35 + spasm * 0.25, und.wavelength, und.amplitude_rad * (0.7 + 0.6 * spasm));
                if s < 0.3 {
                    seg_pitches[i] = (1.0 - s / 0.3) * 0.18 * spasm;
                }
            }
        }
        ClipMode::Death => {
            let relax = 1.0 - smoothstep(u);
            for i in 0..n_seg {
                let frac = i as f32 / (n_seg - 1).max(1) as f32;
                let s = if tail_to_head { 1.0 - frac } else { frac };
                seg_yaws[i] = traveling_wave_angle(s, 0.15, und.wavelength, und.amplitude_rad * (0.35 + 0.3 * relax));
                seg_pitches[i] = 0.0;
            }
        }
    }

    let mut positions = vec![Vec3::ZERO; n_seg + 1];
    let base_dir_xz = Vec3::new(rest_dir.x, 0.0, rest_dir.z).normalize_or_zero();
    let base_yaw = base_dir_xz.x.atan2(base_dir_xz.z);
    let rest_y0 = skel.bones[first_j].world_pos.y;

    positions[0] = skel.bones[first_j].world_pos;
    for i in 0..n_seg {
        let j = first_j + i;
        let len = skel.bones[j].length;
        let cur_yaw = base_yaw + seg_yaws[i];
        let pitch = seg_pitches[i];

        let mut t = Vec3::new(
            cur_yaw.sin() * pitch.cos(),
            pitch.sin(),
            cur_yaw.cos() * pitch.cos(),
        )
        .normalize();

        let frac = i as f32 / (n_seg - 1).max(1) as f32;
        let s = if tail_to_head { 1.0 - frac } else { frac };
        if s < 0.12 && mode == ClipMode::Walk {
            let fwd = Vec3::new(base_yaw.sin(), 0.0, base_yaw.cos());
            t = t.lerp(fwd, und.head_stabilize * 0.75).normalize();
        }

        let mut next_p = positions[i] + t * len;
        if und.ground_hug {
            let min_y = skel.bones[j].world_pos.y;
            if next_p.y < min_y {
                next_p.y = min_y;
            }
        }
        positions[i + 1] = next_p;
    }

    if mode != ClipMode::Attack {
        let rest_centroid_xz: Vec3 = eval_ch
            .segments
            .iter()
            .map(|s| Vec3::new(s.start.x, 0.0, s.start.z))
            .sum::<Vec3>()
            / n_seg as f32;
        let cur_centroid_xz: Vec3 = positions[0..n_seg]
            .iter()
            .map(|p| Vec3::new(p.x, 0.0, p.z))
            .sum::<Vec3>()
            / n_seg as f32;
        let shift = rest_centroid_xz - cur_centroid_xz;
        for p in &mut positions {
            p.x += shift.x;
            p.z += shift.z;
        }
    } else if !tail_to_head {
        let rest_anchor = eval_ch.segments[n_seg - 1].end;
        let cur_anchor = positions[n_seg];
        let shift = Vec3::new(rest_anchor.x - cur_anchor.x, 0.0, rest_anchor.z - cur_anchor.z);
        for p in &mut positions {
            p.x += shift.x;
            p.z += shift.z;
        }
    }

    if und.ground_hug {
        let min_p_y = positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        if min_p_y < rest_y0 {
            let dy = rest_y0 - min_p_y;
            for p in &mut positions {
                p.y += dy;
            }
        }
    }

    for i in 0..n_seg {
        let j = first_j + i;
        world_pos[j] = positions[i];
        let seg_t = (positions[i + 1] - positions[i]).normalize_or_zero();
        world_rot[j] = rotate_frame_to_tangent(skel.bones[j].world_rot, seg_t);
    }
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

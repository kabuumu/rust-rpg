use forge_geom::BoneNode;
use forge_schema::PhysicsConfig;
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

/// Mass-weighted 3D Centre of Mass across all bones.
pub fn compute_com(bones: &[BoneNode], world_pos: &[Vec3], world_rot: &[Quat]) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut total_m = 0.0f32;
    for (j, bone) in bones.iter().enumerate() {
        let dir = (world_rot[j] * Vec3::Y).normalize_or_zero();
        let mid = world_pos[j] + dir * (bone.length * 0.5);
        let m = bone.mass.max(0.001);
        sum += mid * m;
        total_m += m;
    }
    if total_m > 1e-6 {
        sum / total_m
    } else {
        Vec3::ZERO
    }
}

/// Inverted-pendulum vertical walk bob scaled by leg length and `PhysicsConfig`.
pub fn pendulum_walk_bob(leg_len: f32, cycle_u: f32, cfg: &PhysicsConfig) -> f32 {
    let l = leg_len.clamp(0.08, 4.0);
    let amp = (l * cfg.pendulum_bob_ratio).min(cfg.max_walk_bob);
    let wave = -((cycle_u * TAU * 2.0).cos());
    (wave * 0.5 + 0.5) * amp
}

/// Parabolic gravity-consistent foot swing lift (`4 * s * (1 - s)` has constant downward acceleration).
pub fn ballistic_swing_lift(s: f32, lift_height: f32) -> f32 {
    let s = s.clamp(0.0, 1.0);
    4.0 * s * (1.0 - s) * lift_height
}

/// Compute dynamic ZMP pitch/roll counter-lean from horizontal acceleration under `cfg.gravity`.
pub fn zmp_lean_angles(accel_x: f32, accel_z: f32, cfg: &PhysicsConfig) -> (f32, f32) {
    let g = cfg.gravity.max(0.1);
    let pitch = (accel_z / g).atan().clamp(-cfg.zmp_max_pitch, cfg.zmp_max_pitch);
    let roll = (-accel_x / g).atan().clamp(-cfg.zmp_max_roll, cfg.zmp_max_roll);
    (pitch, roll)
}

/// Shared traveling curvature wave used by both serpentine undulation and tail counterbalance.
pub fn traveling_wave_angle(s: f32, u: f32, wavelength: f32, amplitude_rad: f32) -> f32 {
    let phase = (wavelength * s - u) * TAU;
    phase.sin() * amplitude_rad
}

use glam::{Quat, Vec3};

/// Analytical 2-bone IK solver with config-driven reach clamping and explicit world-space pole hint.
/// Returns `(root_pos, mid_pos, end_pos)`.
pub fn solve_two_bone_ik(
    root_pos: Vec3,
    l1: f32,
    l2: f32,
    target: Vec3,
    pole_hint: Vec3,
    min_reach_margin: f32,
    max_reach_ratio: f32,
) -> (Vec3, Vec3, Vec3) {
    let dir = target - root_pos;
    let dist = dir.length();
    let min_reach = (l1 - l2).abs() + min_reach_margin.max(0.001);
    let max_reach = (l1 + l2) * max_reach_ratio.clamp(0.5, 0.999);
    let d = dist.clamp(min_reach, max_reach.max(min_reach + 0.005));

    let d_hat = if dist > 1e-5 {
        dir / dist
    } else {
        Vec3::NEG_Y
    };

    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();

    let mut bend_dir = pole_hint - d_hat * pole_hint.dot(d_hat);
    if bend_dir.length_squared() < 1e-5 {
        bend_dir = d_hat.any_orthonormal_vector();
    } else {
        bend_dir = bend_dir.normalize();
    }

    let mid_pos = root_pos + d_hat * (l1 * cos_a) + bend_dir * (l1 * sin_a);
    let end_pos = root_pos + d_hat * d;
    (root_pos, mid_pos, end_pos)
}

/// Rotate a rest-pose frame rotation so its segment tangent (`+Y` in `frame_rot`)
/// aligns with `new_tangent` without twist singularities.
pub fn rotate_frame_to_tangent(rest_frame_rot: Quat, new_tangent: Vec3) -> Quat {
    let rest_tangent = (rest_frame_rot * Vec3::Y).normalize();
    let target_t = new_tangent.normalize_or_zero();
    if target_t.length_squared() < 1e-6 {
        return rest_frame_rot;
    }
    let arc = Quat::from_rotation_arc(rest_tangent, target_t);
    (arc * rest_frame_rot).normalize()
}

use crate::loft::MeshPrimitive;
use crate::skeleton::EvaluatedSkeleton;
use forge_schema::AoConfig;
use glam::Vec3;

/// Compute pure grayscale vertex AO (`COLOR_0`) driven by `AoConfig`, kept separate from
/// material base color so glTF multiplication never crushes dark surfaces to black.
pub fn apply_vertex_ao(
    primitives: &mut [MeshPrimitive],
    skeleton: Option<&EvaluatedSkeleton>,
    cfg: &AoConfig,
) {
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for prim in primitives.iter() {
        for p in &prim.positions {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
    }
    let height = (max_y - min_y).max(1e-3);

    // Collect non-root attachment origins to subtly darken recessed junctions
    let junctions: Vec<Vec3> = skeleton
        .map(|sk| {
            sk.chains
                .values()
                .filter(|c| c.parent != "root")
                .map(|c| c.origin)
                .collect()
        })
        .unwrap_or_default();

    let ramp_span = 1.0 - cfg.ground_base;
    let j_r2 = cfg.junction_radius_sq.max(1e-6);

    for prim in primitives.iter_mut() {
        for i in 0..prim.positions.len() {
            let pos = Vec3::from(prim.positions[i]);
            let norm = Vec3::from(prim.normals[i]);

            let h_t = ((pos.y - min_y) / height).clamp(0.0, 1.0);
            let mut ao = cfg.ground_base + ramp_span * h_t;

            if norm.y < 0.0 {
                ao -= (-norm.y) * cfg.underside_darken;
            }

            for j in &junctions {
                let d2 = pos.distance_squared(*j);
                if d2 < j_r2 {
                    let factor = 1.0 - (d2 / j_r2);
                    ao -= cfg.junction_darken * factor;
                }
            }

            let ao = ao.clamp(cfg.min_ao, 1.0);
            prim.colors[i] = [ao, ao, ao, 1.0];
        }
    }
}

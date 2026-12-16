use crate::loft::MeshPrimitive;
use crate::skeleton::{finalize_bone_hierarchy, BoneNode, SocketNode};
use forge_schema::MeshLayer;

/// Shift the creature along Y so the lowest vertex across Base-layer `ground_contact` chains
/// (falling back to overall Base-layer min-Y if none) sits at `y = 0.0`.
pub fn auto_ground(
    primitives: &mut [MeshPrimitive],
    bones: &mut [BoneNode],
    sockets: &mut [SocketNode],
) -> f32 {
    let mut contact_min_y = f32::MAX;
    let mut overall_min_y = f32::MAX;

    for prim in primitives.iter() {
        if prim.layer != MeshLayer::Base {
            continue;
        }
        for p in &prim.positions {
            if p[1] < overall_min_y {
                overall_min_y = p[1];
            }
            if prim.ground_contact && p[1] < contact_min_y {
                contact_min_y = p[1];
            }
        }
    }

    let min_y = if contact_min_y < f32::MAX {
        contact_min_y
    } else if overall_min_y < f32::MAX {
        overall_min_y
    } else {
        0.0
    };

    let dy = -min_y;
    for prim in primitives.iter_mut() {
        for p in &mut prim.positions {
            p[1] += dy;
        }
    }
    for b in bones.iter_mut() {
        b.world_pos.y += dy;
    }
    for s in sockets.iter_mut() {
        s.translation.y += dy;
    }
    finalize_bone_hierarchy(bones, sockets);

    dy
}

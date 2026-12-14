pub mod compiler;
pub mod export;
pub mod mesher;
pub mod spec;

pub use compiler::{compile_creature, compile_creature_with_options, CompiledRig};
pub use export::{export_model_blueprint, ExportedModelBlueprint};
pub use spec::CreatureSpec;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    fn presets_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("presets")
    }

    #[test]
    fn all_nine_presets_compile_and_export_cleanly() {
        let dir = presets_dir();
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("presets dir should exist")
            .filter_map(|e| e.ok().map(|de| de.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        entries.sort();
        assert_eq!(entries.len(), 9, "expected exactly 9 creature presets");

        for path in entries {
            let raw = std::fs::read_to_string(&path).expect("read preset");
            let spec: CreatureSpec = serde_json::from_str(&raw)
                .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));
            let rig = compile_creature(&spec)
                .unwrap_or_else(|e| panic!("failed to compile {}: {e}", path.display()));

            // Parent-before-child bone ordering
            let mut seen = BTreeSet::new();
            for bone in &rig.bones {
                if let Some(parent) = &bone.parent {
                    assert!(
                        seen.contains(parent),
                        "{}: bone '{}' appeared before parent '{}'",
                        spec.id,
                        bone.id,
                        parent
                    );
                }
                for c in bone.rest_pos {
                    assert!(c.is_finite(), "{}: non-finite rest_pos", spec.id);
                }
                for c in bone.local_offset {
                    assert!(c.is_finite(), "{}: non-finite local_offset", spec.id);
                }
                seen.insert(bone.id.clone());
            }

            // Auto-grounding near y = 0
            assert!(
                rig.bounds_min[1].abs() <= 0.02,
                "{}: bounds_min[1]={} should be near 0",
                spec.id,
                rig.bounds_min[1]
            );

            // Skin mesh invariants: non-empty, finite normals, ao in [0, 1], normalized weights, outward winding
            let sm = &rig.skin_mesh;
            assert!(sm.vertex_count > 100, "{}: skin_mesh too small", spec.id);
            assert!(
                sm.triangle_count > 100,
                "{}: skin_mesh tris too small",
                spec.id
            );
            for v in 0..sm.vertex_count {
                let n = [
                    sm.normals[v * 3],
                    sm.normals[v * 3 + 1],
                    sm.normals[v * 3 + 2],
                ];
                let nlen = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                assert!(
                    nlen.is_finite() && (nlen - 1.0).abs() < 1e-2,
                    "{}: bad normal len {nlen}",
                    spec.id
                );
                assert!(
                    (0.0..=1.0).contains(&sm.ao[v]),
                    "{}: ao {} out of [0,1]",
                    spec.id,
                    sm.ao[v]
                );
                let wsum: f32 = (0..4).map(|k| sm.joint_weights[v * 4 + k]).sum();
                assert!(
                    (wsum - 1.0).abs() < 1e-3,
                    "{}: joint weights sum {wsum} != 1.0",
                    spec.id
                );
            }
            let mut outward_ok = 0usize;
            for t in 0..sm.triangle_count {
                let i0 = sm.indices[t * 3] as usize;
                let i1 = sm.indices[t * 3 + 1] as usize;
                let i2 = sm.indices[t * 3 + 2] as usize;
                let p0 = [
                    sm.positions[i0 * 3],
                    sm.positions[i0 * 3 + 1],
                    sm.positions[i0 * 3 + 2],
                ];
                let p1 = [
                    sm.positions[i1 * 3],
                    sm.positions[i1 * 3 + 1],
                    sm.positions[i1 * 3 + 2],
                ];
                let p2 = [
                    sm.positions[i2 * 3],
                    sm.positions[i2 * 3 + 1],
                    sm.positions[i2 * 3 + 2],
                ];
                let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
                let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
                let fn_ = [
                    e1[1] * e2[2] - e1[2] * e2[1],
                    e1[2] * e2[0] - e1[0] * e2[2],
                    e1[0] * e2[1] - e1[1] * e2[0],
                ];
                let avg_n = [
                    sm.normals[i0 * 3] + sm.normals[i1 * 3] + sm.normals[i2 * 3],
                    sm.normals[i0 * 3 + 1] + sm.normals[i1 * 3 + 1] + sm.normals[i2 * 3 + 1],
                    sm.normals[i0 * 3 + 2] + sm.normals[i1 * 3 + 2] + sm.normals[i2 * 3 + 2],
                ];
                if fn_[0] * avg_n[0] + fn_[1] * avg_n[1] + fn_[2] * avg_n[2] > 0.0 {
                    outward_ok += 1;
                }
            }
            assert!(
                outward_ok * 100 >= sm.triangle_count * 95,
                "{}: outward winding {outward_ok}/{} < 95%",
                spec.id,
                sm.triangle_count
            );

            // Export and validate against rpg_core::model_schema::validate_blueprint
            let exported = export_model_blueprint(&rig);
            let json = serde_json::to_string(&exported).expect("serialize exported blueprint");
            let bp: rpg_core::model_schema::ModelBlueprint = serde_json::from_str(&json)
                .unwrap_or_else(|e| panic!("{}: deserialize ModelBlueprint: {e}", spec.id));
            rpg_core::model_schema::validate_blueprint(&bp)
                .unwrap_or_else(|e| panic!("{}: validate_blueprint failed: {e}", spec.id));
        }
    }

    #[test]
    fn rejects_invalid_specs() {
        let mut spec = CreatureSpec {
            id: "test".to_string(),
            name: "Test".to_string(),
            scale: 1.0,
            spine: vec![SpineNodeSpec {
                length: 0.4,
                pitch_deg: 0.0,
                radius_x: 0.2,
                radius_y: 0.2,
                ground_contact: false,
                flexibility: 0.5,
                blend_k: None,
                color_role: None,
            }],
            head: HeadSpec {
                attach_spine_index: None,
                cranium: CraniumSpec {
                    width: 0.2,
                    height: 0.2,
                    depth: 0.2,
                    pitch_deg: 0.0,
                    brow_scale: 1.0,
                    jaw_width: None,
                    jaw_height: None,
                    jaw_depth: None,
                },
                snout: SnoutSpec {
                    enabled: false,
                    length: 0.1,
                    width: 0.1,
                    height: 0.1,
                    taper: 0.5,
                    pitch_deg: 0.0,
                    hinged_jaw: false,
                },
                eyes: EyeSpec {
                    offset_x: 0.05,
                    offset_y: 0.02,
                    offset_z: 0.08,
                    radius: 0.02,
                    socket_depth: 0.018,
                    socket_radius_scale: 1.55,
                },
                attachments: vec![],
            },
            limb_chains: vec![],
            default_attack_id: "unarmed_strike".to_string(),
            palette: PaletteSpec {
                primary: "#888888".to_string(),
                secondary: "#555555".to_string(),
                accent: "#aa4444".to_string(),
                eye: "#ffffff".to_string(),
            },
        };
        assert!(compile_creature(&spec).is_err(), "1-node spine must fail");

        spec.spine.push(SpineNodeSpec {
            length: 0.4,
            pitch_deg: 0.0,
            radius_x: 0.2,
            radius_y: 0.2,
            ground_contact: false,
            flexibility: 0.5,
            blend_k: None,
            color_role: None,
        });
        spec.head.attach_spine_index = Some(99);
        assert!(
            compile_creature(&spec).is_err(),
            "out-of-range attach_spine_index must fail"
        );
    }

    #[test]
    fn dynamic_hybrid_creature_compiles_and_grounds() {
        let leg = |spine_index: usize, splay_deg: f32| LimbChainSpec {
            spine_index,
            mirrored: true,
            role: LimbRole::Locomotion,
            attach_offset: [0.22, 0.0, 0.0],
            splay_deg,
            segments: vec![
                LimbSegmentSpec {
                    length: 0.45,
                    radius_start: 0.08,
                    radius_end: 0.06,
                    radius_x_start: None,
                    radius_y_start: None,
                    radius_x_end: None,
                    radius_y_end: None,
                    blend_k: None,
                    color_role: None,
                    rest_pitch_deg: -60.0,
                    bend_dir: [0.0, 0.0, 1.0],
                    min_deg: -110.0,
                    max_deg: 110.0,
                },
                LimbSegmentSpec {
                    length: 0.45,
                    radius_start: 0.06,
                    radius_end: 0.04,
                    radius_x_start: None,
                    radius_y_start: None,
                    radius_x_end: None,
                    radius_y_end: None,
                    blend_k: None,
                    color_role: None,
                    rest_pitch_deg: -105.0,
                    bend_dir: [0.0, 0.0, 1.0],
                    min_deg: 5.0,
                    max_deg: 150.0,
                },
            ],
            end_effector: EndEffectorSpec {
                length: 0.18,
                width: 0.1,
                height: 0.06,
                radius_x: None,
                radius_y: None,
                color_role: None,
                align_to_ground: true,
                socket_pair: None,
            },
            membrane: None,
        };

        let wing = LimbChainSpec {
            spine_index: 3,
            mirrored: true,
            role: LimbRole::Wing,
            attach_offset: [0.2, 0.1, -0.05],
            splay_deg: 82.0,
            segments: vec![
                LimbSegmentSpec {
                    length: 0.5,
                    radius_start: 0.05,
                    radius_end: 0.04,
                    radius_x_start: None,
                    radius_y_start: None,
                    radius_x_end: None,
                    radius_y_end: None,
                    blend_k: None,
                    color_role: None,
                    rest_pitch_deg: 35.0,
                    bend_dir: [0.0, 1.0, 0.0],
                    min_deg: -70.0,
                    max_deg: 70.0,
                },
                LimbSegmentSpec {
                    length: 0.65,
                    radius_start: 0.04,
                    radius_end: 0.02,
                    radius_x_start: None,
                    radius_y_start: None,
                    radius_x_end: None,
                    radius_y_end: None,
                    blend_k: None,
                    color_role: None,
                    rest_pitch_deg: 5.0,
                    bend_dir: [0.0, 1.0, 0.0],
                    min_deg: -90.0,
                    max_deg: 90.0,
                },
            ],
            end_effector: EndEffectorSpec {
                length: 0.12,
                width: 0.04,
                height: 0.04,
                radius_x: None,
                radius_y: None,
                color_role: None,
                align_to_ground: false,
                socket_pair: None,
            },
            membrane: Some(MembraneSpec {
                chord_scale: 0.85,
                color_role: "accent".to_string(),
            }),
        };

        let spec = CreatureSpec {
            id: "hybrid_sixleg_winged".to_string(),
            name: "Hybrid Winged Hexapod".to_string(),
            scale: 1.0,
            spine: vec![
                SpineNodeSpec {
                    length: 0.35,
                    pitch_deg: 5.0,
                    radius_x: 0.24,
                    radius_y: 0.2,
                    ground_contact: false,
                    flexibility: 0.4,
                    blend_k: None,
                    color_role: None,
                },
                SpineNodeSpec {
                    length: 0.35,
                    pitch_deg: 10.0,
                    radius_x: 0.25,
                    radius_y: 0.22,
                    ground_contact: false,
                    flexibility: 0.4,
                    blend_k: None,
                    color_role: None,
                },
                SpineNodeSpec {
                    length: 0.35,
                    pitch_deg: 45.0,
                    radius_x: 0.22,
                    radius_y: 0.2,
                    ground_contact: false,
                    flexibility: 0.5,
                    blend_k: None,
                    color_role: None,
                },
                SpineNodeSpec {
                    length: 0.3,
                    pitch_deg: 78.0,
                    radius_x: 0.24,
                    radius_y: 0.2,
                    ground_contact: false,
                    flexibility: 0.4,
                    blend_k: None,
                    color_role: None,
                },
            ],
            head: HeadSpec {
                attach_spine_index: None,
                cranium: CraniumSpec {
                    width: 0.24,
                    height: 0.26,
                    depth: 0.26,
                    pitch_deg: 0.0,
                    brow_scale: 1.1,
                    jaw_width: None,
                    jaw_height: None,
                    jaw_depth: None,
                },
                snout: SnoutSpec {
                    enabled: true,
                    length: 0.18,
                    width: 0.14,
                    height: 0.12,
                    taper: 0.5,
                    pitch_deg: -5.0,
                    hinged_jaw: true,
                },
                eyes: EyeSpec {
                    offset_x: 0.07,
                    offset_y: 0.04,
                    offset_z: 0.11,
                    radius: 0.025,
                    socket_depth: 0.018,
                    socket_radius_scale: 1.55,
                },
                attachments: vec![],
            },
            limb_chains: vec![leg(0, 120.0), leg(1, 80.0), leg(2, 40.0), wing],
            default_attack_id: "claw_swipe".to_string(),
            palette: PaletteSpec {
                primary: "#6a7b8c".to_string(),
                secondary: "#3b4754".to_string(),
                accent: "#c45a3b".to_string(),
                eye: "#ffdd66".to_string(),
            },
        };

        let rig = compile_creature(&spec).expect("hybrid compiles");
        assert_eq!(rig.limb_chains.len(), 8);
        assert_eq!(rig.membranes.len(), 2);
        assert!(rig.bounds_min[1].abs() <= 0.02);
        let loco: Vec<_> = rig
            .limb_chains
            .iter()
            .filter(|c| c.role == LimbRole::Locomotion)
            .collect();
        assert_eq!(loco.len(), 6);
        for chain in loco {
            assert!((chain.rest_foothold[1] - chain.end_effector_height * 0.5).abs() <= 0.01);
        }
    }

    #[test]
    fn human_bind_pose_clearance_and_skinning_isolation() {
        let raw = std::fs::read_to_string(presets_dir().join("human.json")).expect("read human");
        let spec: CreatureSpec = serde_json::from_str(&raw).expect("parse human");
        let rig = compile_creature(&spec).expect("compile human");

        // 1. True mesh grounding
        assert!(
            rig.bounds_min[1].abs() <= 0.02,
            "human bounds_min[1]={} > 0.02",
            rig.bounds_min[1]
        );

        // 2. A-pose bind clearance: mid-bicep and elbow sit >= 0.10 outside torso lateral envelope
        let torso_max_rx = rig
            .bones
            .iter()
            .filter(|b| b.role_tag == "spine")
            .map(|b| b.radius_x)
            .fold(0.0f32, f32::max);
        let bone_idx: std::collections::BTreeMap<&str, usize> = rig
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id.as_str(), i))
            .collect();

        for chain in rig
            .limb_chains
            .iter()
            .filter(|c| c.role == LimbRole::Manipulation)
        {
            let shoulder = rig.bones[bone_idx[chain.segments[0].bone_id.as_str()]].rest_pos;
            let elbow = rig.bones[bone_idx[chain.segments[1].bone_id.as_str()]].rest_pos;
            let mid_bicep_x = 0.5 * (shoulder[0].abs() + elbow[0].abs());
            assert!(
                mid_bicep_x - torso_max_rx >= 0.10,
                "{}: mid_bicep clearance {:.3} < 0.10",
                chain.id,
                mid_bicep_x - torso_max_rx
            );
            assert!(
                elbow[0].abs() - torso_max_rx >= 0.10,
                "{}: elbow clearance {:.3} < 0.10",
                chain.id,
                elbow[0].abs() - torso_max_rx
            );
        }

        // 3. Zero cross-chain weight bleeding on arm/forearm/hand vertices
        let mut arm_bone_parent: std::collections::BTreeMap<usize, Option<usize>> =
            std::collections::BTreeMap::new();
        for chain in rig
            .limb_chains
            .iter()
            .filter(|c| c.role == LimbRole::Manipulation)
        {
            for seg in &chain.segments {
                let idx = bone_idx[seg.bone_id.as_str()];
                let p_idx = rig.bones[idx]
                    .parent
                    .as_deref()
                    .and_then(|p| bone_idx.get(p).copied());
                arm_bone_parent.insert(idx, p_idx);
            }
            let tip_idx = bone_idx[chain.tip_bone_id.as_str()];
            let p_idx = rig.bones[tip_idx]
                .parent
                .as_deref()
                .and_then(|p| bone_idx.get(p).copied());
            arm_bone_parent.insert(tip_idx, p_idx);
        }

        let sm = &rig.skin_mesh;
        for v in 0..sm.vertex_count {
            let primary = sm.joint_indices[v * 4] as usize;
            if let Some(&allowed_parent) = arm_bone_parent.get(&primary) {
                for k in 0..4 {
                    let b = sm.joint_indices[v * 4 + k] as usize;
                    let w = sm.joint_weights[v * 4 + k];
                    if w <= 1e-6 {
                        continue;
                    }
                    let is_arm_bone = arm_bone_parent.contains_key(&b);
                    let is_direct_parent = allowed_parent == Some(b);
                    assert!(
                        is_arm_bone || is_direct_parent,
                        "arm vertex {v} (primary={}) bled weight {w} onto non-parent bone {}",
                        rig.bones[primary].id,
                        rig.bones[b].id
                    );
                }
            }
        }
    }
}

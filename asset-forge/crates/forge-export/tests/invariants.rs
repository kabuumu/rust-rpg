use forge_anim::generate_clips_with_config;
use forge_export::export_glb;
use forge_geom::loft::build_loft_layered;
use forge_geom::primitives::{build_attachment, build_lathe, build_profile_extrude, mirror_mesh_yz};
use forge_geom::skeleton::evaluate_skeleton_with_config;
use forge_geom::{
    build_creature_with_config, build_item_with_config, signed_volume, validate_primitives,
};
use forge_schema::{
    load_forge_config, parse_creature_toml, parse_item_toml, resolve_creature, AnimConfig,
    AttachmentSpec, CapStyle, ChainRoles, ChainSpec, ClipDef, ClipMode, CombatStrikeRole,
    ContactKind, CounterbalanceRole, CreatureSpec, ForgeConfig, LocomotionRole, LoftSpec,
    MaterialSpec, MeshLayer, PhysicsConfig, RingOverride, RingSpec, RootSpec, SegmentSpec,
    SensoryRole, StrikeStyleParams, TexturePattern,
};
use glam::{Mat4, Quat, Vec3};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn assert_valid_glb(glb: &[u8]) {
    assert_eq!(glb.len() % 4, 0, "GLB must be 4-byte aligned");
    assert!(glb.len() >= 28, "GLB too short");
    assert_eq!(&glb[0..4], b"glTF");
    let version = u32::from_le_bytes(glb[4..8].try_into().unwrap());
    assert_eq!(version, 2);
    let total_len = u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize;
    assert_eq!(total_len, glb.len());
}

#[test]
fn starter_creatures_meet_invariants() {
    let root = repo_root();
    let cfg = load_forge_config(&root.join("recipes")).expect("load forge config");

    for name in [
        "human_fighter",
        "goblin",
        "triped_stalker",
        "asymmetric_brute",
        "rat",
        "wolf",
        "snake",
    ] {
        let path = root.join(format!("recipes/creatures/{name}.toml"));
        let toml_str = fs::read_to_string(&path).expect("read creature recipe");
        let spec = parse_creature_toml(&toml_str).expect("parse creature");
        let compiled = build_creature_with_config(&spec, &cfg).expect("build creature");

        validate_primitives(&compiled.primitives).expect("valid base primitives");
        if !compiled.armour_primitives.is_empty() {
            validate_primitives(&compiled.armour_primitives).expect("valid armour primitives");
        }
        assert!(
            (250..=1500).contains(&compiled.tri_count),
            "{name} tri count {} (base {} + armour {}) outside 250..=1500",
            compiled.tri_count,
            compiled.base_tri_count,
            compiled.armour_tri_count
        );
        assert!(
            (compiled.min_y - 0.0).abs() <= 0.02,
            "{name} min_y {} not grounded at 0.0",
            compiled.min_y
        );

        if name == "human_fighter" || name == "asymmetric_brute" {
            assert!(compiled.base_tri_count >= 250);
            assert!(compiled.armour_tri_count > 0);
        }

        // Verify outward winding on every loft & attachment
        let resolved = resolve_creature(&spec).unwrap();
        let skel = evaluate_skeleton_with_config(&resolved, &cfg.geometry).unwrap();
        for chain in &resolved.chains {
            if let Some(loft) = &chain.loft {
                let prims = build_loft_layered(
                    &skel.chains[&chain.id],
                    loft,
                    chain.layer,
                    &cfg.geometry,
                    &cfg.shapes,
                )
                .unwrap();
                let total_vol: f32 = prims.iter().map(signed_volume).sum();
                assert!(
                    total_vol > 0.0,
                    "{name} chain '{}' loft has non-positive signed volume {total_vol}",
                    chain.id
                );
            }
            for (idx, att) in chain.attachments.iter().enumerate() {
                let prim = build_attachment(att, Mat4::IDENTITY, &chain.id, false).unwrap();
                let vol = signed_volume(&prim);
                assert!(
                    vol > 0.0,
                    "{name} chain '{}' attachment {idx} has non-positive signed volume {vol}",
                    chain.id
                );
            }
        }

        // Skinning invariants: weights sum to 1.0, valid joint indices, and bind-pose round-trip
        let num_joints = compiled.bones.len();
        assert!(num_joints > 0, "{name} should have bones");
        let mut world_mats = vec![Mat4::IDENTITY; num_joints];
        for (j, bone) in compiled.bones.iter().enumerate() {
            let local = Mat4::from_rotation_translation(bone.local_rotation, bone.local_translation);
            world_mats[j] = if let Some(pj) = bone.parent_joint {
                world_mats[pj] * local
            } else {
                local
            };
        }
        for prim in compiled
            .primitives
            .iter()
            .chain(compiled.armour_primitives.iter())
        {
            assert_eq!(prim.joints.len(), prim.positions.len());
            assert_eq!(prim.weights.len(), prim.positions.len());
            for v_idx in 0..prim.positions.len() {
                let js = prim.joints[v_idx];
                let ws = prim.weights[v_idx];
                let w_sum: f32 = ws.iter().sum();
                assert!(
                    (w_sum - 1.0).abs() <= 1e-4,
                    "{name} vertex {v_idx} weights sum {w_sum} != 1.0"
                );
                let v = Vec3::from(prim.positions[v_idx]);
                let mut skinned = Vec3::ZERO;
                for k in 0..4 {
                    let ji = js[k] as usize;
                    assert!(ji < num_joints, "{name} invalid joint index {ji}");
                    if ws[k] > 0.0 {
                        let m = world_mats[ji] * compiled.bones[ji].inverse_bind_matrix;
                        skinned += m.transform_point3(v) * ws[k];
                    }
                }
                assert!(
                    (skinned - v).length() <= 1e-4,
                    "{name} bind-pose skinning round-trip failed: {v:?} -> {skinned:?}"
                );
            }
        }

        let clips = generate_clips_with_config(&resolved, &compiled, &cfg);
        assert_eq!(clips.len(), cfg.anim.clips.len());
        for clip in &clips {
            for tr in &clip.tracks {
                for t in &tr.translations {
                    assert!(t.iter().all(|x| x.is_finite()));
                }
                for r in &tr.rotations {
                    assert!(r.iter().all(|x| x.is_finite()));
                }
            }
        }

        // Centre-of-Balance check on Idle frame 0
        let idle = &clips[0];
        let mut anim_world = vec![Mat4::IDENTITY; num_joints];
        for (j, bone) in compiled.bones.iter().enumerate() {
            let t = Vec3::from(idle.tracks[j].translations[0]);
            let r = Quat::from_array(idle.tracks[j].rotations[0]);
            let local = Mat4::from_rotation_translation(r, t);
            anim_world[j] = if let Some(pj) = bone.parent_joint {
                anim_world[pj] * local
            } else {
                local
            };
        }
        let mut wz = 0.0f32;
        let mut tm = 0.0f32;
        for (j, bone) in compiled.bones.iter().enumerate() {
            let start = anim_world[j].transform_point3(Vec3::ZERO);
            let dir = anim_world[j].transform_vector3(Vec3::Y).normalize_or_zero();
            let mid = start + dir * (bone.length * 0.5);
            let m = bone.mass.max(0.001);
            wz += mid.z * m;
            tm += m;
        }
        let com_z = wz / tm;

        let eval_skel = compiled.skeleton.as_ref().unwrap();
        let mut sup_z = 0.0f32;
        let mut sup_n = 0usize;
        for ch in &resolved.chains {
            if let Some(loc) = &ch.roles.locomotion {
                let ech = &eval_skel.chains[&ch.id];
                let n = ech.segments.len();
                let use_ankle = loc.foot_align_ground && n >= 3;
                let ik_len = if use_ankle { n - 1 } else { n };
                if ik_len >= 2 {
                    let j_last = ech.first_joint_index + (ik_len - 1);
                    let start = anim_world[j_last].transform_point3(Vec3::ZERO);
                    let dir = anim_world[j_last]
                        .transform_vector3(Vec3::Y)
                        .normalize_or_zero();
                    let ankle_z = (start + dir * compiled.bones[j_last].length).z;
                    let foot_mid_z = if use_ankle {
                        ankle_z + ech.segments[n - 1].length * cfg.physics.foot_mid_ratio
                    } else {
                        ankle_z
                    };
                    sup_z += foot_mid_z;
                    sup_n += 1;
                }
            }
        }
        if sup_n > 0 {
            let mean_sup_z = sup_z / sup_n as f32;
            assert!(
                (com_z - mean_sup_z).abs() <= 0.08,
                "{name} Idle CoM Z ({com_z:.3}) vs support centroid Z ({mean_sup_z:.3}) out of balance"
            );
        }

        if name == "snake" {
            let walk = &clips[1];
            let mut min_x = f32::MAX;
            let mut max_x = f32::MIN;
            let mut body_xs_f0 = Vec::new();
            let mut body_xs_f3 = Vec::new();
            for f in [0usize, 3usize] {
                let mut w_mats = vec![Mat4::IDENTITY; num_joints];
                for (j, bone) in compiled.bones.iter().enumerate() {
                    let t = Vec3::from(walk.tracks[j].translations[f]);
                    let r = Quat::from_array(walk.tracks[j].rotations[f]);
                    let local = Mat4::from_rotation_translation(r, t);
                    w_mats[j] = if let Some(pj) = bone.parent_joint {
                        w_mats[pj] * local
                    } else {
                        local
                    };
                    if bone.chain_id == "body" {
                        let p = w_mats[j].transform_point3(Vec3::ZERO);
                        min_x = min_x.min(p.x);
                        max_x = max_x.max(p.x);
                        assert!(p.y >= -0.02, "snake body dipped below ground: {}", p.y);
                        if f == 0 {
                            body_xs_f0.push(p.x);
                        } else {
                            body_xs_f3.push(p.x);
                        }
                    }
                }
            }
            assert!(max_x - min_x > 0.12);
            let phase_diff: f32 = body_xs_f0
                .iter()
                .zip(body_xs_f3.iter())
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(phase_diff > 0.2);
        }

        if name == "human_fighter" {
            let tags: std::collections::BTreeSet<&str> = compiled
                .armour_primitives
                .iter()
                .filter_map(|p| p.layer_tag.as_deref())
                .collect();
            for req in [
                "Head:plate",
                "Head:padded",
                "Torso",
                "Hands",
                "Legs",
                "Feet",
                "Cloak",
            ] {
                assert!(tags.contains(req), "human_fighter missing armour slot tag '{req}'");
            }
        }
        let glb = export_glb(&compiled, &clips).expect("export glb");
        assert_valid_glb(&glb);
    }
}

#[test]
fn starter_items_meet_invariants() {
    let root = repo_root();
    let cfg = load_forge_config(&root.join("recipes")).expect("load forge config");
    for name in [
        "arming_sword",
        "spear",
        "battle_axe",
        "heater_shield",
        "rondel_dagger",
        "raven_warhammer",
        "ogre_greatclub",
    ] {
        let path = root.join(format!("recipes/items/{name}.toml"));
        let toml_str = fs::read_to_string(&path).expect("read item toml");
        let spec = parse_item_toml(&toml_str).expect("parse item");
        assert!(spec.contact.is_some());
        let compiled = build_item_with_config(&spec, &cfg).expect("build item");

        validate_primitives(&compiled.primitives).expect("valid primitives");
        assert!(compiled.tri_count > 50);
        assert!(
            compiled.min_y < 0.0 && compiled.max_y > 0.25,
            "{name} bounds ({}, {}) should span grip origin",
            compiled.min_y,
            compiled.max_y
        );

        let glb = export_glb(&compiled, &[]).expect("export glb");
        assert_valid_glb(&glb);
    }
}

#[test]
fn synthetic_five_chain_star_with_mirror_overrides() {
    let root = repo_root();
    let cfg = load_forge_config(&root.join("recipes")).expect("load forge config");

    let spec = CreatureSpec {
        name: "synth_star".to_string(),
        root: RootSpec {
            position: [0.0, 1.0, 0.0],
        },
        materials: BTreeMap::new(),
        geometry: None,
        ao: None,
        physics: None,
        anim: None,
        chains: vec![
            ChainSpec {
                id: "hub".to_string(),
                parent: Some("root".to_string()),
                attach_segment: None,
                attach_t: None,
                attach_offset: Some([0.0, 0.0, 0.0]),
                base_rotation: Some([0.0, 0.0, 0.0]),
                up_axis: Some([0.0, 0.0, 1.0]),
                ground_contact: Some(false),
                mirror_from: None,
                enabled: None,
                layer: None,
                segments: Some(vec![SegmentSpec {
                    length: 0.4,
                    bend: [0.0, 0.0, 0.0],
                }]),
                loft: Some(LoftSpec {
                    material_id: "chitin_dark".to_string(),
                    layer_tag: None,
                    hard_edges: true,
                    start_cap: CapStyle::Flat,
                    end_cap: CapStyle::Dome,
                    rings: vec![
                        RingSpec {
                            segment: 0,
                            t: 0.0,
                            width: 0.3,
                            depth: 0.3,
                            shape: "oct".to_string(),
                            custom_points: None,
                            offset: [0.0, 0.0],
                            material_id: None,
                            layer_tag: None,
                        },
                        RingSpec {
                            segment: 0,
                            t: 1.0,
                            width: 0.25,
                            depth: 0.25,
                            shape: "oct".to_string(),
                            custom_points: None,
                            offset: [0.0, 0.0],
                            material_id: None,
                            layer_tag: None,
                        },
                    ],
                }),
                armour_loft: None,
                loft_material_override: None,
                ring_overrides: None,
                attachments: None,
                extra_attachments: None,
                sockets: None,
                roles: Some(ChainRoles {
                    sensory: Some(SensoryRole {
                        bob_gain: 0.8,
                        forward_look_gain: 1.0,
                    }),
                    counterbalance: Some(CounterbalanceRole {
                        sway_gain: 0.6,
                        lag_phase: 0.2,
                    }),
                    ..Default::default()
                }),
            },
            ChainSpec {
                id: "prong_a".to_string(),
                parent: Some("hub".to_string()),
                attach_segment: Some(0),
                attach_t: Some(0.5),
                attach_offset: Some([0.2, 0.0, 0.1]),
                base_rotation: Some([20.0, 15.0, -120.0]),
                up_axis: Some([0.0, 0.0, 1.0]),
                ground_contact: Some(true),
                mirror_from: None,
                enabled: None,
                layer: None,
                segments: Some(vec![
                    SegmentSpec {
                        length: 0.5,
                        bend: [0.0, 0.0, 0.0],
                    },
                    SegmentSpec {
                        length: 0.5,
                        bend: [-15.0, 10.0, 0.0],
                    },
                ]),
                loft: Some(LoftSpec {
                    material_id: "bone_aged".to_string(),
                    layer_tag: None,
                    hard_edges: true,
                    start_cap: CapStyle::Tuck,
                    end_cap: CapStyle::Point,
                    rings: vec![
                        RingSpec {
                            segment: 0,
                            t: 0.0,
                            width: 0.12,
                            depth: 0.12,
                            shape: "shield".to_string(),
                            custom_points: None,
                            offset: [0.02, 0.0],
                            material_id: None,
                            layer_tag: None,
                        },
                        RingSpec {
                            segment: 1,
                            t: 1.0,
                            width: 0.06,
                            depth: 0.06,
                            shape: "diamond".to_string(),
                            custom_points: None,
                            offset: [0.0, 0.0],
                            material_id: None,
                            layer_tag: None,
                        },
                    ],
                }),
                armour_loft: None,
                loft_material_override: None,
                ring_overrides: None,
                attachments: Some(vec![AttachmentSpec::ProfileExtrude {
                    attach_segment: 0,
                    attach_t: 0.6,
                    offset: [0.05, 0.0, 0.0],
                    rotation: [0.0, 15.0, 0.0],
                    material_id: "iron_hammered".to_string(),
                    layer: MeshLayer::Base,
                    layer_tag: None,
                    mirrored_x: false,
                    points: vec![[-0.04, 0.0], [0.06, 0.0], [0.02, 0.12]],
                    thickness: 0.03,
                    bevel: 0.005,
                }]),
                extra_attachments: None,
                sockets: None,
                roles: None,
            },
            ChainSpec {
                id: "prong_b".to_string(),
                parent: None,
                attach_segment: None,
                attach_t: None,
                attach_offset: None,
                base_rotation: None,
                up_axis: None,
                ground_contact: None,
                mirror_from: Some("prong_a".to_string()),
                enabled: None,
                layer: None,
                segments: None,
                loft: None,
                armour_loft: None,
                loft_material_override: Some("chitin_dark".to_string()),
                ring_overrides: Some(vec![RingOverride {
                    index: 0,
                    width: Some(0.18),
                    depth: None,
                    shape: None,
                    offset: None,
                    material_id: None,
                }]),
                attachments: None,
                extra_attachments: Some(vec![AttachmentSpec::Lathe {
                    attach_segment: 1,
                    attach_t: 0.5,
                    offset: [0.0, 0.0, 0.0],
                    rotation: [0.0, 0.0, 0.0],
                    material_id: "iron_hammered".to_string(),
                    layer: MeshLayer::Base,
                    layer_tag: None,
                    mirrored_x: false,
                    profile: vec![[0.05, -0.04], [0.07, 0.0], [0.04, 0.04]],
                    segments: 6,
                    hard_edges: true,
                    closed: true,
                }]),
                sockets: None,
                roles: Some(ChainRoles {
                    locomotion: Some(LocomotionRole {
                        stride_length: 0.35,
                        lift_height: 0.12,
                        phase: 0.5,
                        duty_factor: 0.6,
                        pole_hint: [0.0, 0.0, 1.0],
                        foot_align_ground: false,
                        idle_stance_offset: [0.0, 0.0, 0.0],
                    }),
                    combat_strike: Some(CombatStrikeRole {
                        style: "thrust".to_string(),
                        windup_offset: [0.0, 0.1, -0.1],
                        impact_offset: [0.0, 0.0, 0.25],
                        pole_hint: [0.0, 0.0, 1.0],
                        contact_kind: None,
                        contact_offset: [0.0, 0.0, 0.0],
                        contact_axis: [0.0, 1.0, 0.0],
                        target_point: None,
                        reach_extension: 0.25,
                    }),
                    ..Default::default()
                }),
            },
            ChainSpec {
                id: "prong_c".to_string(),
                parent: None,
                attach_segment: None,
                attach_t: None,
                attach_offset: None,
                base_rotation: None,
                up_axis: None,
                ground_contact: None,
                mirror_from: Some("prong_a".to_string()),
                enabled: Some(false),
                layer: None,
                segments: None,
                loft: None,
                armour_loft: None,
                loft_material_override: None,
                ring_overrides: None,
                attachments: None,
                extra_attachments: None,
                sockets: None,
                roles: None,
            },
            ChainSpec {
                id: "tip_b".to_string(),
                parent: Some("prong_b".to_string()),
                attach_segment: Some(1),
                attach_t: Some(1.0),
                attach_offset: Some([0.0, 0.0, 0.0]),
                base_rotation: Some([-25.0, 0.0, 0.0]),
                up_axis: Some([0.0, 0.0, 1.0]),
                ground_contact: Some(true),
                mirror_from: None,
                enabled: None,
                layer: None,
                segments: Some(vec![SegmentSpec {
                    length: 0.25,
                    bend: [0.0, 0.0, 0.0],
                }]),
                loft: Some(LoftSpec {
                    material_id: "iron_hammered".to_string(),
                    layer_tag: None,
                    hard_edges: true,
                    start_cap: CapStyle::Tuck,
                    end_cap: CapStyle::Point,
                    rings: vec![
                        RingSpec {
                            segment: 0,
                            t: 0.0,
                            width: 0.06,
                            depth: 0.06,
                            shape: "diamond".to_string(),
                            custom_points: None,
                            offset: [0.0, 0.0],
                            material_id: None,
                            layer_tag: None,
                        },
                        RingSpec {
                            segment: 0,
                            t: 1.0,
                            width: 0.02,
                            depth: 0.02,
                            shape: "diamond".to_string(),
                            custom_points: None,
                            offset: [0.0, 0.0],
                            material_id: None,
                            layer_tag: None,
                        },
                    ],
                }),
                armour_loft: None,
                loft_material_override: None,
                ring_overrides: None,
                attachments: None,
                extra_attachments: None,
                sockets: None,
                roles: None,
            },
        ],
    };

    let resolved = resolve_creature(&spec).expect("resolve synthetic star");
    assert_eq!(resolved.chains.len(), 4);
    assert!(!resolved.chains.iter().any(|c| c.id == "prong_c"));

    let prong_a = resolved.chains.iter().find(|c| c.id == "prong_a").unwrap();
    let prong_b = resolved.chains.iter().find(|c| c.id == "prong_b").unwrap();
    assert_eq!(prong_a.loft.as_ref().unwrap().material_id, "bone_aged");
    assert_eq!(prong_a.loft.as_ref().unwrap().rings[0].width, 0.12);
    assert_eq!(prong_b.loft.as_ref().unwrap().material_id, "chitin_dark");
    assert_eq!(prong_b.loft.as_ref().unwrap().rings[0].width, 0.18);
    assert_eq!(prong_b.attach_offset, [-0.2, 0.0, 0.1]);
    assert_eq!(prong_b.base_rotation, [20.0, -15.0, 120.0]);

    let mut extrude = build_profile_extrude(
        &[[-0.04, 0.0], [0.06, 0.0], [0.02, 0.12]],
        0.03,
        0.005,
        "iron_hammered",
        "prong_b",
        false,
    )
    .unwrap();
    assert!(signed_volume(&extrude) > 0.0);
    mirror_mesh_yz(&mut extrude);
    assert!(signed_volume(&extrude) > 0.0);

    let mut lathe = build_lathe(
        &[[0.05, -0.04], [0.07, 0.0], [0.04, 0.04]],
        6,
        true,
        true,
        "iron_hammered",
        "prong_b",
        false,
    )
    .unwrap();
    assert!(signed_volume(&lathe) > 0.0);
    mirror_mesh_yz(&mut lathe);
    assert!(signed_volume(&lathe) > 0.0);

    let compiled = build_creature_with_config(&spec, &cfg).expect("compile synthetic star");
    validate_primitives(&compiled.primitives).expect("valid primitives");
    assert!((compiled.min_y - 0.0).abs() <= 0.005);
    let clips = generate_clips_with_config(&resolved, &compiled, &cfg);
    assert_eq!(clips.len(), ForgeConfig::default().anim.clips.len());
    let glb = export_glb(&compiled, &clips).expect("export glb");
    assert_valid_glb(&glb);
}

#[test]
fn procedural_game_logic_creature_zero_hardcoding() {
    // Prove game logic can procedurally synthesize a completely novel creature with:
    // - EMPTY texture catalog (100% inline MaterialSpec RGB + TexturePattern)
    // - Custom 5-point inline cross-section polygon
    // - Custom strike style ("tail_whip") & custom 20fps clip list
    // - Custom low-gravity physics override
    let empty_cfg = ForgeConfig::default();
    assert!(empty_cfg.textures.is_empty());

    let mut materials = BTreeMap::new();
    materials.insert(
        "crystal_violet".to_string(),
        MaterialSpec {
            base_rgb: Some([148, 106, 178]),
            grain_amp: Some(0.11),
            pattern: Some(TexturePattern::Scales),
            pattern_scale: Some([4, 4]),
            pattern_blend: Some(0.6),
            roughness: Some(0.45),
            metallic: Some(0.25),
            ..Default::default()
        },
    );

    let mut custom_anim = AnimConfig::default();
    custom_anim.clips = vec![
        ClipDef {
            name: "HoverIdle".to_string(),
            mode: ClipMode::Idle,
            frame_count: 10,
            fps: 20.0,
        },
        ClipDef {
            name: "WhipStrike".to_string(),
            mode: ClipMode::Attack,
            frame_count: 14,
            fps: 20.0,
        },
    ];
    custom_anim.strike_styles.insert(
        "tail_whip".to_string(),
        StrikeStyleParams {
            spine_twist_scale: 1.2,
            spine_pitch_scale: 0.6,
            arc_offset: [0.25, 0.1, 0.15],
            contact_back_scale: 0.6,
            ..Default::default()
        },
    );

    let custom_pentagon = vec![
        [1.0, 0.0],
        [0.31, -0.95],
        [-0.81, -0.59],
        [-0.81, 0.59],
        [0.31, 0.95],
    ];

    let spec = CreatureSpec {
        name: "proc_crystal_stalker".to_string(),
        root: RootSpec {
            position: [0.0, 0.5, 0.0],
        },
        materials,
        geometry: None,
        ao: None,
        physics: Some(PhysicsConfig {
            gravity: 3.72, // Mars-like gravity from game world config!
            ..Default::default()
        }),
        anim: Some(custom_anim),
        chains: vec![
            ChainSpec {
                id: "core".to_string(),
                parent: Some("root".to_string()),
                attach_segment: None,
                attach_t: None,
                attach_offset: Some([0.0, 0.0, 0.0]),
                base_rotation: Some([0.0, 0.0, 0.0]),
                up_axis: Some([0.0, 0.0, 1.0]),
                ground_contact: Some(true),
                mirror_from: None,
                enabled: None,
                layer: None,
                segments: Some(vec![
                    SegmentSpec {
                        length: 0.35,
                        bend: [0.0, 0.0, 0.0],
                    },
                    SegmentSpec {
                        length: 0.35,
                        bend: [15.0, 0.0, 0.0],
                    },
                ]),
                loft: Some(LoftSpec {
                    material_id: "crystal_violet".to_string(),
                    layer_tag: None,
                    hard_edges: true,
                    start_cap: CapStyle::Flat,
                    end_cap: CapStyle::Point,
                    rings: vec![
                        RingSpec {
                            segment: 0,
                            t: 0.0,
                            width: 0.25,
                            depth: 0.25,
                            shape: "custom".to_string(),
                            custom_points: Some(custom_pentagon.clone()),
                            offset: [0.0, 0.0],
                            material_id: None,
                            layer_tag: None,
                        },
                        RingSpec {
                            segment: 1,
                            t: 1.0,
                            width: 0.14,
                            depth: 0.14,
                            shape: "custom".to_string(),
                            custom_points: Some(custom_pentagon),
                            offset: [0.0, 0.0],
                            material_id: None,
                            layer_tag: None,
                        },
                    ],
                }),
                armour_loft: None,
                loft_material_override: None,
                ring_overrides: None,
                attachments: None,
                extra_attachments: None,
                sockets: None,
                roles: Some(ChainRoles {
                    combat_strike: Some(CombatStrikeRole {
                        style: "tail_whip".to_string(),
                        windup_offset: [0.2, 0.1, -0.2],
                        impact_offset: [-0.2, 0.0, 0.3],
                        pole_hint: [0.0, 1.0, 0.0],
                        contact_kind: Some(ContactKind::Edge),
                        contact_offset: [0.0, 0.15, 0.0],
                        contact_axis: [0.0, 1.0, 0.0],
                        target_point: Some([0.0, 0.5, 0.6]),
                        reach_extension: 0.2,
                    }),
                    ..Default::default()
                }),
            },
        ],
    };

    let resolved = resolve_creature(&spec).expect("resolve procedural creature");
    let compiled = build_creature_with_config(&spec, &empty_cfg).expect("compile with empty catalog");
    validate_primitives(&compiled.primitives).expect("valid primitives");
    assert!((compiled.min_y - 0.0).abs() <= 0.01);

    let clips = generate_clips_with_config(&resolved, &compiled, &empty_cfg);
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0].name, "HoverIdle");
    assert_eq!(clips[0].fps, 20.0);
    assert_eq!(clips[1].name, "WhipStrike");
    assert_eq!(clips[1].frame_count, 14);

    let glb = export_glb(&compiled, &clips).expect("export glb");
    assert_valid_glb(&glb);
}

pub mod ao;
pub mod grounding;
pub mod loft;
pub mod primitives;
pub mod skeleton;
pub mod textures;

pub use loft::MeshPrimitive;
pub use skeleton::{BoneNode, EvaluatedSkeleton, GeomError, SocketNode};
pub use textures::{GeneratedTexture, ResolvedMaterial};

use ao::apply_vertex_ao;
use forge_schema::{resolve_creature, CreatureSpec, ForgeConfig, ItemSpec, MeshLayer};
use glam::Vec3;
use grounding::auto_ground;
use loft::build_loft_layered;
use primitives::{build_attachment, build_item_part};
use skeleton::{euler_deg_to_quat, evaluate_skeleton_with_config};
use std::collections::{BTreeMap, BTreeSet};
use textures::resolve_materials;

#[derive(Debug, Clone)]
pub struct CompiledAsset {
    pub name: String,
    pub is_skinned: bool,
    pub primitives: Vec<MeshPrimitive>,
    pub armour_primitives: Vec<MeshPrimitive>,
    pub materials: Vec<ResolvedMaterial>,
    pub textures: Vec<GeneratedTexture>,
    pub bones: Vec<BoneNode>,
    pub sockets: Vec<SocketNode>,
    pub skeleton: Option<EvaluatedSkeleton>,
    pub base_tri_count: usize,
    pub armour_tri_count: usize,
    pub tri_count: usize,
    pub min_y: f32,
    pub max_y: f32,
}

impl CompiledAsset {
    pub fn height(&self) -> f32 {
        (self.max_y - self.min_y).max(0.0)
    }
}

pub fn build_creature(spec: &CreatureSpec) -> Result<CompiledAsset, GeomError> {
    build_creature_with_config(spec, &ForgeConfig::default())
}

pub fn build_creature_with_config(
    spec: &CreatureSpec,
    cfg: &ForgeConfig,
) -> Result<CompiledAsset, GeomError> {
    let resolved =
        resolve_creature(spec).map_err(|e| GeomError::ValidationFailed(e.to_string()))?;
    let geom_cfg = resolved.geometry.as_ref().unwrap_or(&cfg.geometry);
    let ao_cfg = resolved.ao.as_ref().unwrap_or(&cfg.ao);

    let mut skel = evaluate_skeleton_with_config(&resolved, geom_cfg)?;

    let mut raw_prims: Vec<MeshPrimitive> = Vec::new();
    for chain in &resolved.chains {
        let eval_chain = &skel.chains[&chain.id];
        if let Some(loft) = &chain.loft {
            let mut loft_prims =
                build_loft_layered(eval_chain, loft, chain.layer, geom_cfg, &cfg.shapes)?;
            raw_prims.append(&mut loft_prims);
        }
        if let Some(armour_loft) = &chain.armour_loft {
            let mut al_prims = build_loft_layered(
                eval_chain,
                armour_loft,
                MeshLayer::Armour,
                geom_cfg,
                &cfg.shapes,
            )?;
            raw_prims.append(&mut al_prims);
        }
        for att in &chain.attachments {
            let (seg, t, offset, rot) = match att {
                forge_schema::AttachmentSpec::ProfileExtrude {
                    attach_segment,
                    attach_t,
                    offset,
                    rotation,
                    ..
                } => (*attach_segment, *attach_t, *offset, *rotation),
                forge_schema::AttachmentSpec::Lathe {
                    attach_segment,
                    attach_t,
                    offset,
                    rotation,
                    ..
                } => (*attach_segment, *attach_t, *offset, *rotation),
            };
            let xform = eval_chain.attachment_transform(seg, t, offset, rot)?;
            let mut prim = build_attachment(att, xform, &chain.id, chain.ground_contact)?;
            prim.set_uniform_skin((eval_chain.first_joint_index + seg) as u16);
            raw_prims.push(prim);
        }
    }

    let dy = auto_ground(&mut raw_prims, &mut skel.bones, &mut skel.sockets);
    for ch in skel.chains.values_mut() {
        ch.origin.y += dy;
        for seg in &mut ch.segments {
            seg.start.y += dy;
            seg.end.y += dy;
        }
    }
    apply_vertex_ao(&mut raw_prims, Some(&skel), ao_cfg);

    let (base_raw, armour_raw): (Vec<_>, Vec<_>) = raw_prims
        .into_iter()
        .partition(|p| p.layer == MeshLayer::Base);

    let merged_base = merge_by_material(base_raw, MeshLayer::Base);
    let merged_armour = merge_by_material(armour_raw, MeshLayer::Armour);
    validate_primitives(&merged_base)?;
    if !merged_armour.is_empty() {
        validate_primitives(&merged_armour)?;
    }

    let mut all_mats = collect_material_ids(&merged_base);
    for m in collect_material_ids(&merged_armour) {
        if !all_mats.contains(&m) {
            all_mats.push(m);
        }
    }
    all_mats.sort();
    let (materials, textures) = resolve_materials(&all_mats, &resolved.materials, &cfg.textures)?;
    let (base_tri_count, min_y, max_y) = compute_stats(&merged_base);
    let (armour_tri_count, _, _) = compute_stats(&merged_armour);

    Ok(CompiledAsset {
        name: resolved.name,
        is_skinned: true,
        primitives: merged_base,
        armour_primitives: merged_armour,
        materials,
        textures,
        bones: skel.bones.clone(),
        sockets: skel.sockets.clone(),
        skeleton: Some(skel),
        base_tri_count,
        armour_tri_count,
        tri_count: base_tri_count + armour_tri_count,
        min_y,
        max_y,
    })
}

pub fn build_item(spec: &ItemSpec) -> Result<CompiledAsset, GeomError> {
    build_item_with_config(spec, &ForgeConfig::default())
}

pub fn build_item_with_config(
    spec: &ItemSpec,
    cfg: &ForgeConfig,
) -> Result<CompiledAsset, GeomError> {
    let mut raw_prims: Vec<MeshPrimitive> = Vec::new();
    for part in &spec.parts {
        raw_prims.push(build_item_part(part)?);
    }

    apply_vertex_ao(&mut raw_prims, None, &cfg.ao);
    let merged = merge_by_material(raw_prims, MeshLayer::Base);
    validate_primitives(&merged)?;

    let used_mats = collect_material_ids(&merged);
    let (materials, textures) = resolve_materials(&used_mats, &spec.materials, &cfg.textures)?;
    let (tri_count, min_y, max_y) = compute_stats(&merged);

    let sockets = spec
        .sockets
        .iter()
        .map(|s| SocketNode {
            id: s.id.clone(),
            parent_joint: None,
            translation: Vec3::from(s.offset),
            rotation: euler_deg_to_quat(s.rotation),
            local_translation: Vec3::from(s.offset),
            local_rotation: euler_deg_to_quat(s.rotation),
        })
        .collect();

    Ok(CompiledAsset {
        name: spec.name.clone(),
        is_skinned: false,
        primitives: merged,
        armour_primitives: Vec::new(),
        materials,
        textures,
        bones: Vec::new(),
        sockets,
        skeleton: None,
        base_tri_count: tri_count,
        armour_tri_count: 0,
        tri_count,
        min_y,
        max_y,
    })
}

fn merge_by_material(prims: Vec<MeshPrimitive>, layer: MeshLayer) -> Vec<MeshPrimitive> {
    let mut map: BTreeMap<(Option<String>, String), MeshPrimitive> = BTreeMap::new();
    for p in prims {
        if p.indices.is_empty() {
            continue;
        }
        let key = (p.layer_tag.clone(), p.material_id.clone());
        let entry = map.entry(key).or_insert_with(|| {
            let mut m =
                MeshPrimitive::new_layered(p.material_id.clone(), layer, String::new(), false);
            m.layer_tag = p.layer_tag.clone();
            m
        });
        let base = entry.positions.len() as u32;
        entry.positions.extend(p.positions);
        entry.normals.extend(p.normals);
        entry.uvs.extend(p.uvs);
        entry.colors.extend(p.colors);
        entry.joints.extend(p.joints);
        entry.weights.extend(p.weights);
        entry.indices.extend(p.indices.into_iter().map(|i| i + base));
    }
    map.into_values().collect()
}

fn collect_material_ids(prims: &[MeshPrimitive]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for p in prims {
        set.insert(p.material_id.clone());
    }
    set.into_iter().collect()
}

fn compute_stats(prims: &[MeshPrimitive]) -> (usize, f32, f32) {
    let mut tris = 0usize;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for p in prims {
        tris += p.indices.len() / 3;
        for pos in &p.positions {
            min_y = min_y.min(pos[1]);
            max_y = max_y.max(pos[1]);
        }
    }
    if min_y == f32::MAX {
        min_y = 0.0;
        max_y = 0.0;
    }
    (tris, min_y, max_y)
}

pub fn validate_primitives(prims: &[MeshPrimitive]) -> Result<(), GeomError> {
    if prims.is_empty() {
        return Err(GeomError::ValidationFailed(
            "asset produced zero geometry".to_string(),
        ));
    }
    for prim in prims {
        for p in &prim.positions {
            if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
                return Err(GeomError::ValidationFailed("NaN/inf position".to_string()));
            }
        }
        for n in &prim.normals {
            if !n[0].is_finite() || !n[1].is_finite() || !n[2].is_finite() {
                return Err(GeomError::ValidationFailed("NaN/inf normal".to_string()));
            }
        }
        for tri in prim.indices.chunks_exact(3) {
            let p0 = Vec3::from(prim.positions[tri[0] as usize]);
            let p1 = Vec3::from(prim.positions[tri[1] as usize]);
            let p2 = Vec3::from(prim.positions[tri[2] as usize]);
            let area2 = (p1 - p0).cross(p2 - p0).length();
            if area2 < 1e-9 {
                return Err(GeomError::ValidationFailed(
                    "degenerate zero-area triangle".to_string(),
                ));
            }
        }
    }
    Ok(())
}

/// Compute signed volume of a closed triangle mesh (`> 0` means outward winding).
pub fn signed_volume(prim: &MeshPrimitive) -> f32 {
    let mut vol6 = 0.0f32;
    for tri in prim.indices.chunks_exact(3) {
        let p0 = Vec3::from(prim.positions[tri[0] as usize]);
        let p1 = Vec3::from(prim.positions[tri[1] as usize]);
        let p2 = Vec3::from(prim.positions[tri[2] as usize]);
        vol6 += p0.dot(p1.cross(p2));
    }
    vol6 / 6.0
}

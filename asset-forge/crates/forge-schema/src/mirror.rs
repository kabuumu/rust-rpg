use crate::types::{
    AttachmentSpec, ChainRoles, ChainSpec, CombatStrikeRole, CreatureSpec, LocomotionRole,
    LoftSpec, ManipulationRole, MeshLayer, ResolvedChain, ResolvedCreature, RingSpec, SegmentSpec,
    SocketSpec,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Debug, Clone)]
pub enum SchemaError {
    DuplicateChainId(String),
    MissingMirrorSource { chain: String, source: String },
    MirrorCycle(Vec<String>),
    MissingSegments(String),
    InvalidRingOverride { chain: String, index: usize, len: usize },
    NoLoftForOverride(String),
    TomlError(String),
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchemaError::DuplicateChainId(id) => write!(f, "duplicate chain id: {id}"),
            SchemaError::MissingMirrorSource { chain, source } => {
                write!(f, "chain '{chain}' mirrors missing source '{source}'")
            }
            SchemaError::MirrorCycle(cycle) => {
                write!(f, "mirror_from cycle detected: {}", cycle.join(" -> "))
            }
            SchemaError::MissingSegments(id) => {
                write!(f, "chain '{id}' has no segments and no mirror_from")
            }
            SchemaError::InvalidRingOverride { chain, index, len } => {
                write!(
                    f,
                    "chain '{chain}' ring_override index {index} out of bounds (len {len})"
                )
            }
            SchemaError::NoLoftForOverride(id) => {
                write!(f, "chain '{id}' has ring_overrides/loft_material_override without a loft")
            }
            SchemaError::TomlError(msg) => write!(f, "TOML parse error: {msg}"),
        }
    }
}

impl std::error::Error for SchemaError {}

/// Resolve all chains in a `CreatureSpec`, expanding `mirror_from` across the YZ plane
/// without ever mutating the input `CreatureSpec`.
pub fn resolve_creature(spec: &CreatureSpec) -> Result<ResolvedCreature, SchemaError> {
    let mut by_id: BTreeMap<String, &ChainSpec> = BTreeMap::new();
    for chain in &spec.chains {
        if by_id.insert(chain.id.clone(), chain).is_some() {
            return Err(SchemaError::DuplicateChainId(chain.id.clone()));
        }
    }

    let mut resolved_map: BTreeMap<String, ResolvedChainWithEnabled> = BTreeMap::new();
    let mut visiting: BTreeSet<String> = BTreeSet::new();
    let mut order: Vec<String> = Vec::with_capacity(spec.chains.len());

    for chain in &spec.chains {
        if !resolved_map.contains_key(&chain.id) {
            resolve_chain_rec(
                &chain.id,
                &by_id,
                &mut visiting,
                &mut resolved_map,
                &mut order,
            )?;
        }
    }

    // Preserve original declaration order for enabled chains.
    let mut chains = Vec::with_capacity(spec.chains.len());
    for chain in &spec.chains {
        if let Some(entry) = resolved_map.get(&chain.id) {
            if entry.enabled {
                chains.push(entry.chain.clone());
            }
        }
    }

    Ok(ResolvedCreature {
        name: spec.name.clone(),
        root: spec.root.clone(),
        materials: spec.materials.clone(),
        chains,
        geometry: spec.geometry.clone(),
        ao: spec.ao.clone(),
        physics: spec.physics.clone(),
        anim: spec.anim.clone(),
    })
}

#[derive(Debug, Clone)]
struct ResolvedChainWithEnabled {
    enabled: bool,
    chain: ResolvedChain,
}

fn resolve_chain_rec(
    id: &str,
    by_id: &BTreeMap<String, &ChainSpec>,
    visiting: &mut BTreeSet<String>,
    resolved_map: &mut BTreeMap<String, ResolvedChainWithEnabled>,
    order: &mut Vec<String>,
) -> Result<(), SchemaError> {
    if resolved_map.contains_key(id) {
        return Ok(());
    }
    if !visiting.insert(id.to_string()) {
        let cycle: Vec<String> = visiting.iter().cloned().collect();
        return Err(SchemaError::MirrorCycle(cycle));
    }

    let spec = by_id
        .get(id)
        .copied()
        .ok_or_else(|| SchemaError::MissingMirrorSource {
            chain: id.to_string(),
            source: id.to_string(),
        })?;

    let mut base = if let Some(src_id) = &spec.mirror_from {
        if !by_id.contains_key(src_id) {
            return Err(SchemaError::MissingMirrorSource {
                chain: spec.id.clone(),
                source: src_id.clone(),
            });
        }
        resolve_chain_rec(src_id, by_id, visiting, resolved_map, order)?;
        let src_resolved = &resolved_map[src_id].chain;
        mirror_resolved_chain(&spec.id, src_resolved)
    } else {
        ResolvedChain {
            id: spec.id.clone(),
            parent: "root".to_string(),
            attach_segment: 0,
            attach_t: 1.0,
            attach_offset: [0.0, 0.0, 0.0],
            base_rotation: [0.0, 0.0, 0.0],
            up_axis: [0.0, 0.0, 1.0],
            ground_contact: false,
            layer: MeshLayer::Base,
            segments: Vec::new(),
            loft: None,
            armour_loft: None,
            attachments: Vec::new(),
            sockets: Vec::new(),
            roles: ChainRoles::default(),
        }
    };

    // Apply field-level overrides
    if let Some(parent) = &spec.parent {
        base.parent = parent.clone();
    }
    if let Some(seg) = spec.attach_segment {
        base.attach_segment = seg;
    }
    if let Some(t) = spec.attach_t {
        base.attach_t = t;
    }
    if let Some(off) = spec.attach_offset {
        base.attach_offset = off;
    }
    if let Some(rot) = spec.base_rotation {
        base.base_rotation = rot;
    }
    if let Some(up) = spec.up_axis {
        base.up_axis = up;
    }
    if let Some(gc) = spec.ground_contact {
        base.ground_contact = gc;
    }
    if let Some(layer) = spec.layer {
        base.layer = layer;
    }
    if let Some(segs) = &spec.segments {
        base.segments = segs.clone();
    }
    if base.segments.is_empty() && spec.enabled.unwrap_or(true) {
        return Err(SchemaError::MissingSegments(spec.id.clone()));
    }

    if let Some(loft) = &spec.loft {
        base.loft = Some(loft.clone());
    }
    if let Some(al) = &spec.armour_loft {
        base.armour_loft = Some(al.clone());
    }
    if let Some(mat_id) = &spec.loft_material_override {
        let loft = base
            .loft
            .as_mut()
            .ok_or_else(|| SchemaError::NoLoftForOverride(spec.id.clone()))?;
        loft.material_id = mat_id.clone();
    }
    if let Some(overrides) = &spec.ring_overrides {
        let loft = base
            .loft
            .as_mut()
            .ok_or_else(|| SchemaError::NoLoftForOverride(spec.id.clone()))?;
        let len = loft.rings.len();
        for ov in overrides {
            if ov.index >= len {
                return Err(SchemaError::InvalidRingOverride {
                    chain: spec.id.clone(),
                    index: ov.index,
                    len,
                });
            }
            let ring = &mut loft.rings[ov.index];
            if let Some(w) = ov.width {
                ring.width = w;
            }
            if let Some(d) = ov.depth {
                ring.depth = d;
            }
            if let Some(s) = &ov.shape {
                ring.shape = s.clone();
            }
            if let Some(off) = ov.offset {
                ring.offset = off;
            }
            if let Some(m) = &ov.material_id {
                ring.material_id = Some(m.clone());
            }
        }
    }

    if let Some(atts) = &spec.attachments {
        base.attachments = atts.clone();
    }
    if let Some(extra) = &spec.extra_attachments {
        base.attachments.extend(extra.iter().cloned());
    }
    if let Some(socks) = &spec.sockets {
        base.sockets = socks.clone();
    }
    if let Some(roles) = &spec.roles {
        if let Some(loc) = &roles.locomotion {
            base.roles.locomotion = Some(loc.clone());
        }
        if let Some(manip) = &roles.manipulation {
            base.roles.manipulation = Some(manip.clone());
        }
        if let Some(strike) = &roles.combat_strike {
            base.roles.combat_strike = Some(strike.clone());
        }
        if let Some(sens) = &roles.sensory {
            base.roles.sensory = Some(sens.clone());
        }
        if let Some(cb) = &roles.counterbalance {
            base.roles.counterbalance = Some(cb.clone());
        }
        if let Some(und) = &roles.undulation {
            base.roles.undulation = Some(und.clone());
        }
        if roles.disable_combat_strike {
            base.roles.combat_strike = None;
            base.roles.disable_combat_strike = true;
        }
    }

    let enabled = spec.enabled.unwrap_or(true);
    visiting.remove(id);
    resolved_map.insert(
        id.to_string(),
        ResolvedChainWithEnabled {
            enabled,
            chain: base,
        },
    );
    order.push(id.to_string());
    Ok(())
}

/// Mirror a resolved chain across the YZ plane (`x -> -x`, `(rx, ry, rz) -> (rx, -ry, -rz)`).
fn mirror_resolved_chain(new_id: &str, src: &ResolvedChain) -> ResolvedChain {
    ResolvedChain {
        id: new_id.to_string(),
        parent: src.parent.clone(),
        attach_segment: src.attach_segment,
        attach_t: src.attach_t,
        attach_offset: [-src.attach_offset[0], src.attach_offset[1], src.attach_offset[2]],
        base_rotation: [src.base_rotation[0], -src.base_rotation[1], -src.base_rotation[2]],
        up_axis: [-src.up_axis[0], src.up_axis[1], src.up_axis[2]],
        ground_contact: src.ground_contact,
        layer: src.layer,
        segments: src
            .segments
            .iter()
            .map(|s| SegmentSpec {
                length: s.length,
                bend: [s.bend[0], -s.bend[1], -s.bend[2]],
            })
            .collect(),
        loft: src.loft.as_ref().map(mirror_loft),
        armour_loft: src.armour_loft.as_ref().map(mirror_loft),
        attachments: src.attachments.iter().map(mirror_attachment).collect(),
        sockets: src
            .sockets
            .iter()
            .map(|s| SocketSpec {
                id: s.id.clone(),
                attach_segment: s.attach_segment,
                attach_t: s.attach_t,
                offset: [-s.offset[0], s.offset[1], s.offset[2]],
                rotation: [s.rotation[0], -s.rotation[1], -s.rotation[2]],
            })
            .collect(),
        roles: mirror_roles(&src.roles),
    }
}

fn mirror_loft(l: &LoftSpec) -> LoftSpec {
    LoftSpec {
        material_id: l.material_id.clone(),
        layer_tag: l.layer_tag.clone(),
        hard_edges: l.hard_edges,
        start_cap: l.start_cap,
        end_cap: l.end_cap,
        rings: l
            .rings
            .iter()
            .map(|r| RingSpec {
                segment: r.segment,
                t: r.t,
                width: r.width,
                depth: r.depth,
                shape: r.shape.clone(),
                custom_points: r
                    .custom_points
                    .as_ref()
                    .map(|pts| pts.iter().map(|p| [-p[0], p[1]]).collect()),
                offset: [-r.offset[0], r.offset[1]],
                material_id: r.material_id.clone(),
                layer_tag: r.layer_tag.clone(),
            })
            .collect(),
    }
}

fn mirror_roles(r: &ChainRoles) -> ChainRoles {
    ChainRoles {
        locomotion: r.locomotion.as_ref().map(|l| LocomotionRole {
            stride_length: l.stride_length,
            lift_height: l.lift_height,
            phase: l.phase,
            duty_factor: l.duty_factor,
            pole_hint: [-l.pole_hint[0], l.pole_hint[1], l.pole_hint[2]],
            foot_align_ground: l.foot_align_ground,
            idle_stance_offset: [
                -l.idle_stance_offset[0],
                l.idle_stance_offset[1],
                l.idle_stance_offset[2],
            ],
        }),
        manipulation: r.manipulation.as_ref().map(|m| ManipulationRole {
            socket_id: m.socket_id.clone(),
            guard_offset: [-m.guard_offset[0], m.guard_offset[1], m.guard_offset[2]],
            pole_hint: [-m.pole_hint[0], m.pole_hint[1], m.pole_hint[2]],
            swing_phase: m.swing_phase,
            swing_amplitude: m.swing_amplitude,
        }),
        combat_strike: r.combat_strike.as_ref().map(|c| CombatStrikeRole {
            style: c.style.clone(),
            windup_offset: [-c.windup_offset[0], c.windup_offset[1], c.windup_offset[2]],
            impact_offset: [-c.impact_offset[0], c.impact_offset[1], c.impact_offset[2]],
            pole_hint: [-c.pole_hint[0], c.pole_hint[1], c.pole_hint[2]],
            contact_kind: c.contact_kind,
            contact_offset: [-c.contact_offset[0], c.contact_offset[1], c.contact_offset[2]],
            contact_axis: [-c.contact_axis[0], c.contact_axis[1], c.contact_axis[2]],
            target_point: c.target_point.map(|t| [-t[0], t[1], t[2]]),
            reach_extension: c.reach_extension,
        }),
        sensory: r.sensory.clone(),
        counterbalance: r.counterbalance.clone(),
        undulation: r.undulation.clone(),
        disable_combat_strike: r.disable_combat_strike,
    }
}

fn mirror_attachment(att: &AttachmentSpec) -> AttachmentSpec {
    match att {
        AttachmentSpec::ProfileExtrude {
            attach_segment,
            attach_t,
            offset,
            rotation,
            material_id,
            layer,
            layer_tag,
            mirrored_x,
            points,
            thickness,
            bevel,
        } => AttachmentSpec::ProfileExtrude {
            attach_segment: *attach_segment,
            attach_t: *attach_t,
            offset: [-offset[0], offset[1], offset[2]],
            rotation: [rotation[0], -rotation[1], -rotation[2]],
            material_id: material_id.clone(),
            layer: *layer,
            layer_tag: layer_tag.clone(),
            mirrored_x: !mirrored_x,
            points: points.clone(),
            thickness: *thickness,
            bevel: *bevel,
        },
        AttachmentSpec::Lathe {
            attach_segment,
            attach_t,
            offset,
            rotation,
            material_id,
            layer,
            layer_tag,
            mirrored_x,
            profile,
            segments,
            hard_edges,
            closed,
        } => AttachmentSpec::Lathe {
            attach_segment: *attach_segment,
            attach_t: *attach_t,
            offset: [-offset[0], offset[1], offset[2]],
            rotation: [rotation[0], -rotation[1], -rotation[2]],
            material_id: material_id.clone(),
            layer: *layer,
            layer_tag: layer_tag.clone(),
            mirrored_x: !mirrored_x,
            profile: profile.clone(),
            segments: *segments,
            hard_edges: *hard_edges,
            closed: *closed,
        },
    }
}

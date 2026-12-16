use forge_anim::AnimationClip;
use forge_geom::CompiledAsset;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
struct GltfRoot {
    asset: GltfAssetInfo,
    scene: usize,
    scenes: Vec<GltfScene>,
    nodes: Vec<GltfNode>,
    meshes: Vec<GltfMesh>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skins: Option<Vec<GltfSkin>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    animations: Option<Vec<GltfAnimation>>,
    materials: Vec<GltfMaterial>,
    textures: Vec<GltfTexture>,
    images: Vec<GltfImage>,
    samplers: Vec<GltfSampler>,
    buffers: Vec<GltfBuffer>,
    #[serde(rename = "bufferViews")]
    buffer_views: Vec<GltfBufferView>,
    accessors: Vec<GltfAccessor>,
}

#[derive(Serialize)]
struct GltfAssetInfo {
    version: &'static str,
    generator: &'static str,
}

#[derive(Serialize)]
struct GltfScene {
    nodes: Vec<usize>,
}

#[derive(Serialize)]
struct GltfNode {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    mesh: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skin: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    children: Option<Vec<usize>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    translation: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rotation: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    extras: Option<serde_json::Value>,
}

#[derive(Serialize)]
struct GltfMesh {
    name: String,
    primitives: Vec<GltfPrimitive>,
}

#[derive(Serialize)]
struct GltfPrimitive {
    attributes: GltfAttributes,
    indices: usize,
    material: usize,
}

#[derive(Serialize)]
struct GltfAttributes {
    #[serde(rename = "POSITION")]
    position: usize,
    #[serde(rename = "NORMAL")]
    normal: usize,
    #[serde(rename = "TEXCOORD_0")]
    texcoord_0: usize,
    #[serde(rename = "COLOR_0")]
    color_0: usize,
    #[serde(rename = "JOINTS_0", skip_serializing_if = "Option::is_none")]
    joints_0: Option<usize>,
    #[serde(rename = "WEIGHTS_0", skip_serializing_if = "Option::is_none")]
    weights_0: Option<usize>,
}

#[derive(Serialize)]
struct GltfSkin {
    #[serde(rename = "inverseBindMatrices")]
    inverse_bind_matrices: usize,
    joints: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skeleton: Option<usize>,
}

#[derive(Serialize)]
struct GltfAnimation {
    name: String,
    samplers: Vec<GltfAnimSampler>,
    channels: Vec<GltfAnimChannel>,
}

#[derive(Serialize)]
struct GltfAnimSampler {
    input: usize,
    output: usize,
    interpolation: &'static str,
}

#[derive(Serialize)]
struct GltfAnimChannel {
    sampler: usize,
    target: GltfAnimTarget,
}

#[derive(Serialize)]
struct GltfAnimTarget {
    node: usize,
    path: &'static str,
}

#[derive(Serialize)]
struct GltfMaterial {
    name: String,
    #[serde(rename = "pbrMetallicRoughness")]
    pbr_metallic_roughness: GltfPbr,
}

#[derive(Serialize)]
struct GltfPbr {
    #[serde(rename = "baseColorFactor")]
    base_color_factor: [f32; 4],
    #[serde(rename = "baseColorTexture")]
    base_color_texture: GltfTextureInfo,
    #[serde(rename = "metallicFactor")]
    metallic_factor: f32,
    #[serde(rename = "roughnessFactor")]
    roughness_factor: f32,
}

#[derive(Serialize)]
struct GltfTextureInfo {
    index: usize,
}

#[derive(Serialize)]
struct GltfTexture {
    sampler: usize,
    source: usize,
}

#[derive(Serialize)]
struct GltfImage {
    #[serde(rename = "bufferView")]
    buffer_view: usize,
    #[serde(rename = "mimeType")]
    mime_type: &'static str,
    name: String,
}

#[derive(Serialize)]
struct GltfSampler {
    #[serde(rename = "magFilter")]
    mag_filter: u32,
    #[serde(rename = "minFilter")]
    min_filter: u32,
    #[serde(rename = "wrapS")]
    wrap_s: u32,
    #[serde(rename = "wrapT")]
    wrap_t: u32,
}

#[derive(Serialize)]
struct GltfBuffer {
    #[serde(rename = "byteLength")]
    byte_length: usize,
}

#[derive(Serialize)]
struct GltfBufferView {
    buffer: usize,
    #[serde(rename = "byteOffset")]
    byte_offset: usize,
    #[serde(rename = "byteLength")]
    byte_length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<u32>,
}

#[derive(Serialize)]
struct GltfAccessor {
    #[serde(rename = "bufferView")]
    buffer_view: usize,
    #[serde(rename = "componentType")]
    component_type: u32,
    count: usize,
    #[serde(rename = "type")]
    accessor_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<Vec<f32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<Vec<f32>>,
}

fn align4(buf: &mut Vec<u8>, pad_byte: u8) {
    while buf.len() % 4 != 0 {
        buf.push(pad_byte);
    }
}

fn push_bytes_aligned(bin: &mut Vec<u8>, data: &[u8]) -> (usize, usize) {
    align4(bin, 0x00);
    let offset = bin.len();
    bin.extend_from_slice(data);
    let len = data.len();
    align4(bin, 0x00);
    (offset, len)
}

fn push_f32_scalars(bin: &mut Vec<u8>, slice: &[f32]) -> (usize, usize) {
    align4(bin, 0x00);
    let offset = bin.len();
    for &f in slice {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    let len = slice.len() * 4;
    align4(bin, 0x00);
    (offset, len)
}

fn push_f32_slice<const N: usize>(bin: &mut Vec<u8>, slice: &[[f32; N]]) -> (usize, usize) {
    align4(bin, 0x00);
    let offset = bin.len();
    for item in slice {
        for &f in item {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    let len = slice.len() * N * 4;
    align4(bin, 0x00);
    (offset, len)
}

fn push_u16_slice<const N: usize>(bin: &mut Vec<u8>, slice: &[[u16; N]]) -> (usize, usize) {
    align4(bin, 0x00);
    let offset = bin.len();
    for item in slice {
        for &v in item {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let len = slice.len() * N * 2;
    align4(bin, 0x00);
    (offset, len)
}

fn push_u32_slice(bin: &mut Vec<u8>, slice: &[u32]) -> (usize, usize) {
    align4(bin, 0x00);
    let offset = bin.len();
    for &v in slice {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let len = slice.len() * 4;
    align4(bin, 0x00);
    (offset, len)
}

pub fn export_glb(asset: &CompiledAsset, clips: &[AnimationClip]) -> Result<Vec<u8>, String> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<GltfBufferView> = Vec::new();
    let mut accessors: Vec<GltfAccessor> = Vec::new();

    // 1. Pack embedded PNGs
    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut tex_index_by_id: BTreeMap<String, usize> = BTreeMap::new();

    for tex in &asset.textures {
        let (byte_offset, byte_length) = push_bytes_aligned(&mut bin, &tex.png_bytes);
        let bv_idx = buffer_views.len();
        buffer_views.push(GltfBufferView {
            buffer: 0,
            byte_offset,
            byte_length,
            target: None,
        });
        let img_idx = images.len();
        images.push(GltfImage {
            buffer_view: bv_idx,
            mime_type: "image/png",
            name: tex.id.clone(),
        });
        let tex_idx = textures.len();
        textures.push(GltfTexture {
            sampler: 0,
            source: img_idx,
        });
        tex_index_by_id.insert(tex.id.clone(), tex_idx);
    }

    // 2. Pack materials
    let mut materials = Vec::new();
    let mut mat_index_by_id: BTreeMap<String, usize> = BTreeMap::new();
    for mat in &asset.materials {
        let tex_idx = tex_index_by_id[&mat.texture_id];
        let mat_idx = materials.len();
        materials.push(GltfMaterial {
            name: mat.id.clone(),
            pbr_metallic_roughness: GltfPbr {
                base_color_factor: mat.base_color,
                base_color_texture: GltfTextureInfo { index: tex_idx },
                metallic_factor: mat.metallic,
                roughness_factor: mat.roughness,
            },
        });
        mat_index_by_id.insert(mat.id.clone(), mat_idx);
    }

    let use_skin = asset.is_skinned && !asset.bones.is_empty();

    // 3. Pack mesh primitives (Base body = mesh 0, optional Armour layer = mesh 1)
    let pack_prims = |prims: &[forge_geom::MeshPrimitive],
                      bin: &mut Vec<u8>,
                      buffer_views: &mut Vec<GltfBufferView>,
                      accessors: &mut Vec<GltfAccessor>|
     -> Vec<GltfPrimitive> {
        let mut out = Vec::with_capacity(prims.len());
        for prim in prims {
            let count = prim.positions.len();
            let mut min_p = [f32::MAX; 3];
            let mut max_p = [f32::MIN; 3];
            for p in &prim.positions {
                for k in 0..3 {
                    min_p[k] = min_p[k].min(p[k]);
                    max_p[k] = max_p[k].max(p[k]);
                }
            }

            // POSITION
            let (off, len) = push_f32_slice(bin, &prim.positions);
            let bv_pos = buffer_views.len();
            buffer_views.push(GltfBufferView {
                buffer: 0,
                byte_offset: off,
                byte_length: len,
                target: Some(34962),
            });
            let acc_pos = accessors.len();
            accessors.push(GltfAccessor {
                buffer_view: bv_pos,
                component_type: 5126,
                count,
                accessor_type: "VEC3",
                min: Some(min_p.to_vec()),
                max: Some(max_p.to_vec()),
            });

            // NORMAL
            let (off, len) = push_f32_slice(bin, &prim.normals);
            let bv_norm = buffer_views.len();
            buffer_views.push(GltfBufferView {
                buffer: 0,
                byte_offset: off,
                byte_length: len,
                target: Some(34962),
            });
            let acc_norm = accessors.len();
            accessors.push(GltfAccessor {
                buffer_view: bv_norm,
                component_type: 5126,
                count,
                accessor_type: "VEC3",
                min: None,
                max: None,
            });

            // TEXCOORD_0
            let (off, len) = push_f32_slice(bin, &prim.uvs);
            let bv_uv = buffer_views.len();
            buffer_views.push(GltfBufferView {
                buffer: 0,
                byte_offset: off,
                byte_length: len,
                target: Some(34962),
            });
            let acc_uv = accessors.len();
            accessors.push(GltfAccessor {
                buffer_view: bv_uv,
                component_type: 5126,
                count,
                accessor_type: "VEC2",
                min: None,
                max: None,
            });

            // COLOR_0
            let (off, len) = push_f32_slice(bin, &prim.colors);
            let bv_col = buffer_views.len();
            buffer_views.push(GltfBufferView {
                buffer: 0,
                byte_offset: off,
                byte_length: len,
                target: Some(34962),
            });
            let acc_col = accessors.len();
            accessors.push(GltfAccessor {
                buffer_view: bv_col,
                component_type: 5126,
                count,
                accessor_type: "VEC4",
                min: None,
                max: None,
            });

            // JOINTS_0 & WEIGHTS_0
            let (joints_0, weights_0) = if use_skin {
                let (off, len) = push_u16_slice(bin, &prim.joints);
                let bv_j = buffer_views.len();
                buffer_views.push(GltfBufferView {
                    buffer: 0,
                    byte_offset: off,
                    byte_length: len,
                    target: Some(34962),
                });
                let acc_j = accessors.len();
                accessors.push(GltfAccessor {
                    buffer_view: bv_j,
                    component_type: 5123,
                    count,
                    accessor_type: "VEC4",
                    min: None,
                    max: None,
                });

                let (off, len) = push_f32_slice(bin, &prim.weights);
                let bv_w = buffer_views.len();
                buffer_views.push(GltfBufferView {
                    buffer: 0,
                    byte_offset: off,
                    byte_length: len,
                    target: Some(34962),
                });
                let acc_w = accessors.len();
                accessors.push(GltfAccessor {
                    buffer_view: bv_w,
                    component_type: 5126,
                    count,
                    accessor_type: "VEC4",
                    min: None,
                    max: None,
                });
                (Some(acc_j), Some(acc_w))
            } else {
                (None, None)
            };

            // INDICES
            let (off, len) = push_u32_slice(bin, &prim.indices);
            let bv_idx = buffer_views.len();
            buffer_views.push(GltfBufferView {
                buffer: 0,
                byte_offset: off,
                byte_length: len,
                target: Some(34963),
            });
            let acc_idx = accessors.len();
            accessors.push(GltfAccessor {
                buffer_view: bv_idx,
                component_type: 5125,
                count: prim.indices.len(),
                accessor_type: "SCALAR",
                min: None,
                max: None,
            });

            out.push(GltfPrimitive {
                attributes: GltfAttributes {
                    position: acc_pos,
                    normal: acc_norm,
                    texcoord_0: acc_uv,
                    color_0: acc_col,
                    joints_0,
                    weights_0,
                },
                indices: acc_idx,
                material: mat_index_by_id[&prim.material_id],
            });
        }
        out
    };

    let mut meshes = vec![GltfMesh {
        name: asset.name.clone(),
        primitives: pack_prims(&asset.primitives, &mut bin, &mut buffer_views, &mut accessors),
    }];
    let has_armour = !asset.armour_primitives.is_empty();
    let mut armour_groups: BTreeMap<Option<String>, Vec<forge_geom::MeshPrimitive>> = BTreeMap::new();
    for p in &asset.armour_primitives {
        armour_groups
            .entry(p.layer_tag.clone())
            .or_default()
            .push(p.clone());
    }
    let mut armour_mesh_entries: Vec<(Option<String>, String, usize)> = Vec::new();
    for (tag, grp_prims) in armour_groups {
        let node_name = match &tag {
            Some(t) => format!("armour_{t}"),
            None => "armour".to_string(),
        };
        let mesh_idx = meshes.len();
        meshes.push(GltfMesh {
            name: node_name.clone(),
            primitives: pack_prims(&grp_prims, &mut bin, &mut buffer_views, &mut accessors),
        });
        armour_mesh_entries.push((tag, node_name, mesh_idx));
    }

    let strike_targets: Vec<[f32; 3]> = clips
        .iter()
        .find(|c| !c.strike_targets.is_empty())
        .map(|c| c.strike_targets.clone())
        .unwrap_or_default();

    // 4. Hierarchical Nodes: root body mesh + optional armour mesh + hierarchical bones + parented sockets
    let mut nodes = vec![GltfNode {
        name: asset.name.clone(),
        mesh: Some(0),
        skin: if use_skin { Some(0) } else { None },
        children: None,
        translation: None,
        rotation: None,
        extras: Some(serde_json::json!({
            "kind": "root",
            "tri_count": asset.tri_count,
            "base_tri_count": asset.base_tri_count,
            "armour_tri_count": asset.armour_tri_count,
            "has_armour": has_armour,
            "height": asset.height(),
            "strike_targets": strike_targets,
        })),
    }];

    let mut root_children = Vec::new();
    for (tag, node_name, mesh_idx) in armour_mesh_entries {
        let armour_node_idx = nodes.len();
        root_children.push(armour_node_idx);
        let extras = match tag {
            Some(t) => serde_json::json!({ "kind": "armour", "layer_tag": t }),
            None => serde_json::json!({ "kind": "armour" }),
        };
        nodes.push(GltfNode {
            name: node_name,
            mesh: Some(mesh_idx),
            skin: if use_skin { Some(0) } else { None },
            children: None,
            translation: None,
            rotation: None,
            extras: Some(extras),
        });
    }
    let mut joint_node_indices = Vec::with_capacity(asset.bones.len());

    for bone in &asset.bones {
        let idx = nodes.len();
        joint_node_indices.push(idx);
        nodes.push(GltfNode {
            name: bone.name.clone(),
            mesh: None,
            skin: None,
            children: None,
            translation: Some(bone.local_translation.to_array()),
            rotation: Some(bone.local_rotation.to_array()),
            extras: Some(serde_json::json!({
                "kind": "bone",
                "chain": bone.chain_id,
                "segment": bone.segment_index,
                "length": bone.length,
            })),
        });
    }

    let mut children_by_node: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (j, bone) in asset.bones.iter().enumerate() {
        let node_idx = joint_node_indices[j];
        if let Some(pj) = bone.parent_joint {
            children_by_node
                .entry(joint_node_indices[pj])
                .or_default()
                .push(node_idx);
        } else {
            root_children.push(node_idx);
        }
    }

    for sock in &asset.sockets {
        let idx = nodes.len();
        let (t, r) = if sock.parent_joint.is_some() {
            (sock.local_translation.to_array(), sock.local_rotation.to_array())
        } else {
            (sock.translation.to_array(), sock.rotation.to_array())
        };
        nodes.push(GltfNode {
            name: sock.id.clone(),
            mesh: None,
            skin: None,
            children: None,
            translation: Some(t),
            rotation: Some(r),
            extras: Some(serde_json::json!({ "kind": "socket" })),
        });
        if let Some(pj) = sock.parent_joint {
            children_by_node
                .entry(joint_node_indices[pj])
                .or_default()
                .push(idx);
        } else {
            root_children.push(idx);
        }
    }

    for (node_idx, kids) in children_by_node {
        nodes[node_idx].children = Some(kids);
    }
    if !root_children.is_empty() {
        nodes[0].children = Some(root_children);
    }

    // 5. Skins (column-major inverseBindMatrices)
    let skins = if use_skin {
        let ibms: Vec<[f32; 16]> = asset
            .bones
            .iter()
            .map(|b| b.inverse_bind_matrix.to_cols_array())
            .collect();
        let (off, len) = push_f32_slice(&mut bin, &ibms);
        let bv_ibm = buffer_views.len();
        buffer_views.push(GltfBufferView {
            buffer: 0,
            byte_offset: off,
            byte_length: len,
            target: None,
        });
        let acc_ibm = accessors.len();
        accessors.push(GltfAccessor {
            buffer_view: bv_ibm,
            component_type: 5126,
            count: ibms.len(),
            accessor_type: "MAT4",
            min: None,
            max: None,
        });
        Some(vec![GltfSkin {
            inverse_bind_matrices: acc_ibm,
            joints: joint_node_indices.clone(),
            skeleton: Some(0),
        }])
    } else {
        None
    };

    // 6. Animations (LINEAR TRS samplers)
    let animations = if use_skin && !clips.is_empty() {
        let mut gltf_anims = Vec::with_capacity(clips.len());
        for clip in clips {
            let times: Vec<f32> = (0..clip.frame_count)
                .map(|f| f as f32 / clip.fps)
                .collect();
            let (off, len) = push_f32_scalars(&mut bin, &times);
            let bv_time = buffer_views.len();
            buffer_views.push(GltfBufferView {
                buffer: 0,
                byte_offset: off,
                byte_length: len,
                target: None,
            });
            let max_t = *times.last().unwrap_or(&0.0);
            let acc_time = accessors.len();
            accessors.push(GltfAccessor {
                buffer_view: bv_time,
                component_type: 5126,
                count: times.len(),
                accessor_type: "SCALAR",
                min: Some(vec![0.0]),
                max: Some(vec![max_t]),
            });

            let mut samplers = Vec::new();
            let mut channels = Vec::new();

            for track in &clip.tracks {
                let target_node = joint_node_indices[track.joint_index];

                // Translation
                let (off, len) = push_f32_slice(&mut bin, &track.translations);
                let bv_t = buffer_views.len();
                buffer_views.push(GltfBufferView {
                    buffer: 0,
                    byte_offset: off,
                    byte_length: len,
                    target: None,
                });
                let acc_t = accessors.len();
                accessors.push(GltfAccessor {
                    buffer_view: bv_t,
                    component_type: 5126,
                    count: track.translations.len(),
                    accessor_type: "VEC3",
                    min: None,
                    max: None,
                });
                let s_t = samplers.len();
                samplers.push(GltfAnimSampler {
                    input: acc_time,
                    output: acc_t,
                    interpolation: "LINEAR",
                });
                channels.push(GltfAnimChannel {
                    sampler: s_t,
                    target: GltfAnimTarget {
                        node: target_node,
                        path: "translation",
                    },
                });

                // Rotation
                let (off, len) = push_f32_slice(&mut bin, &track.rotations);
                let bv_r = buffer_views.len();
                buffer_views.push(GltfBufferView {
                    buffer: 0,
                    byte_offset: off,
                    byte_length: len,
                    target: None,
                });
                let acc_r = accessors.len();
                accessors.push(GltfAccessor {
                    buffer_view: bv_r,
                    component_type: 5126,
                    count: track.rotations.len(),
                    accessor_type: "VEC4",
                    min: None,
                    max: None,
                });
                let s_r = samplers.len();
                samplers.push(GltfAnimSampler {
                    input: acc_time,
                    output: acc_r,
                    interpolation: "LINEAR",
                });
                channels.push(GltfAnimChannel {
                    sampler: s_r,
                    target: GltfAnimTarget {
                        node: target_node,
                        path: "rotation",
                    },
                });
            }

            gltf_anims.push(GltfAnimation {
                name: clip.name.clone(),
                samplers,
                channels,
            });
        }
        Some(gltf_anims)
    } else {
        None
    };

    let gltf = GltfRoot {
        asset: GltfAssetInfo {
            version: "2.0",
            generator: "asset-forge",
        },
        scene: 0,
        scenes: vec![GltfScene { nodes: vec![0] }],
        nodes,
        meshes,
        skins,
        animations,
        materials,
        textures,
        images,
        samplers: vec![GltfSampler {
            mag_filter: 9728, // NEAREST
            min_filter: 9728, // NEAREST
            wrap_s: 10497,    // REPEAT
            wrap_t: 10497,    // REPEAT
        }],
        buffers: vec![GltfBuffer {
            byte_length: bin.len(),
        }],
        buffer_views,
        accessors,
    };

    let mut json_bytes = serde_json::to_vec(&gltf).map_err(|e| e.to_string())?;
    align4(&mut json_bytes, b' ');
    align4(&mut bin, 0x00);

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);

    // GLB Header
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes()); // "glTF"
    glb.extend_from_slice(&2u32.to_le_bytes()); // version 2
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());

    // JSON Chunk
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes()); // "JSON"
    glb.extend_from_slice(&json_bytes);

    // BIN Chunk
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes()); // "BIN\0"
    glb.extend_from_slice(&bin);

    Ok(glb)
}

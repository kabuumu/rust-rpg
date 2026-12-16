use crate::skeleton::GeomError;
use forge_schema::{MaterialSpec, TextureDef, TexturePattern};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct GeneratedTexture {
    pub id: String,
    pub png_bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ResolvedMaterial {
    pub id: String,
    pub texture_id: String,
    pub base_color: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
}

/// Deterministic tileable 2D hash in `[-1.0, 1.0]` wrapping at `period`.
fn tile_noise(x: u32, y: u32, period: u32, seed: u32) -> f32 {
    let p = period.max(1);
    let mut h = (x % p)
        .wrapping_mul(374761393)
        .wrapping_add((y % p).wrapping_mul(668265263))
        .wrapping_add(seed.wrapping_mul(2147483647));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^= h >> 16;
    ((h & 0xFFFF) as f32 / 32767.5) - 1.0
}

pub fn generate_texture_png_from_def(
    texture_id: &str,
    def: &TextureDef,
) -> Result<GeneratedTexture, GeomError> {
    let size = def.size.max(8);
    let sx = def.pattern_scale[0].max(1);
    let sy = def.pattern_scale[1].max(1);
    let blend = def.pattern_blend.clamp(0.0, 1.0);

    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let seed = texture_id
        .bytes()
        .fold(0x811c_9dc5u32, |acc, b| acc.wrapping_mul(16777619) ^ b as u32);

    for y in 0..size {
        for x in 0..size {
            let n = tile_noise(x, y, size, seed);
            let pat_val = match def.pattern {
                TexturePattern::Noise => n,
                TexturePattern::Mottled | TexturePattern::Cells => {
                    tile_noise(x / sx, y / sy, (size / sx).max(1), seed.wrapping_add(13))
                }
                TexturePattern::Weave => {
                    if ((x / sx) + (y / sy)) % 2 == 0 {
                        0.45
                    } else {
                        -0.45
                    }
                }
                TexturePattern::Links => {
                    if ((x % sx == 0) || (y % sy == 0)) && ((x + y) % 2 == 0) {
                        0.65
                    } else {
                        -0.45
                    }
                }
                TexturePattern::Streaks => {
                    tile_noise(x / sx, y / sy, size, seed.wrapping_add(29))
                }
                TexturePattern::Bands => {
                    if y % sy == 0 {
                        -0.60
                    } else {
                        0.25
                    }
                }
                TexturePattern::Scales => {
                    let row_shift = (y / sy) * (sx / 2).max(1);
                    let dx = (x + row_shift) % sx;
                    let dy = y % sy;
                    if dx == 0 || dy == 0 {
                        -0.55
                    } else {
                        0.35
                    }
                }
            };

            let pat = (1.0 - blend) * n + blend * pat_val;
            let mul = 1.0 + pat * def.grain_amp;
            let r = (def.base_rgb[0] as f32 * mul).clamp(0.0, 255.0) as u8;
            let g = (def.base_rgb[1] as f32 * mul).clamp(0.0, 255.0) as u8;
            let b = (def.base_rgb[2] as f32 * mul).clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }

    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| GeomError::ValidationFailed(format!("png header: {e}")))?;
        writer
            .write_image_data(&rgba)
            .map_err(|e| GeomError::ValidationFailed(format!("png data: {e}")))?;
    }

    Ok(GeneratedTexture {
        id: texture_id.to_string(),
        png_bytes,
    })
}

pub fn resolve_materials(
    used_material_ids: &[String],
    overrides: &BTreeMap<String, MaterialSpec>,
    catalog: &BTreeMap<String, TextureDef>,
) -> Result<(Vec<ResolvedMaterial>, Vec<GeneratedTexture>), GeomError> {
    let mut materials = Vec::new();
    let mut textures: BTreeMap<String, GeneratedTexture> = BTreeMap::new();

    for mat_id in used_material_ids {
        let ov = overrides.get(mat_id);
        let tex_lookup_id = ov
            .and_then(|m| m.texture.clone())
            .unwrap_or_else(|| mat_id.clone());

        // Resolve TextureDef either from inline MaterialSpec fields, catalog, or both merged
        let base_def = catalog.get(&tex_lookup_id);
        let def = if let Some(ov_spec) = ov {
            if ov_spec.base_rgb.is_some()
                || ov_spec.pattern.is_some()
                || ov_spec.grain_amp.is_some()
            {
                let fallback = base_def.cloned().unwrap_or(TextureDef {
                    base_rgb: [140, 140, 140],
                    grain_amp: 0.08,
                    default_roughness: 0.75,
                    default_metallic: 0.0,
                    pattern: TexturePattern::Noise,
                    pattern_scale: [2, 2],
                    pattern_blend: 0.50,
                    size: 32,
                });
                TextureDef {
                    base_rgb: ov_spec.base_rgb.unwrap_or(fallback.base_rgb),
                    grain_amp: ov_spec.grain_amp.unwrap_or(fallback.grain_amp),
                    default_roughness: ov_spec.roughness.unwrap_or(fallback.default_roughness),
                    default_metallic: ov_spec.metallic.unwrap_or(fallback.default_metallic),
                    pattern: ov_spec.pattern.unwrap_or(fallback.pattern),
                    pattern_scale: ov_spec.pattern_scale.unwrap_or(fallback.pattern_scale),
                    pattern_blend: ov_spec.pattern_blend.unwrap_or(fallback.pattern_blend),
                    size: ov_spec.size.unwrap_or(fallback.size),
                }
            } else if let Some(cat) = base_def {
                cat.clone()
            } else {
                return Err(GeomError::UnknownMaterial(format!(
                    "{mat_id} (texture '{tex_lookup_id}' not in config catalog and no inline base_rgb)"
                )));
            }
        } else if let Some(cat) = base_def {
            cat.clone()
        } else {
            return Err(GeomError::UnknownMaterial(format!(
                "{mat_id} (texture '{tex_lookup_id}' not in config catalog)"
            )));
        };

        // Use mat_id as texture key if inline-customized so two materials don't collide
        let tex_key = if ov.is_some_and(|m| m.base_rgb.is_some() || m.pattern.is_some()) {
            mat_id.clone()
        } else {
            tex_lookup_id
        };

        if !textures.contains_key(&tex_key) {
            textures.insert(tex_key.clone(), generate_texture_png_from_def(&tex_key, &def)?);
        }

        let base_color = ov
            .and_then(|m| m.base_color)
            .unwrap_or([1.0, 1.0, 1.0, 1.0]);
        let roughness = ov
            .and_then(|m| m.roughness)
            .unwrap_or(def.default_roughness);
        let metallic = ov
            .and_then(|m| m.metallic)
            .unwrap_or(def.default_metallic);

        materials.push(ResolvedMaterial {
            id: mat_id.clone(),
            texture_id: tex_key,
            base_color,
            roughness,
            metallic,
        });
    }

    Ok((materials, textures.into_values().collect()))
}

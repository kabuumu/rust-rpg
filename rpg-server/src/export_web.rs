use std::fs;
use std::path::Path;

use rpg_core::ContentRegistry;

use crate::forge_bridge::ForgeRuntime;
use crate::models;

pub fn export_static_web_data(data_dir: &Path, registry: &ContentRegistry, out_dir: &Path) -> Result<(), String> {
    let api_dir = out_dir.join("api");
    let forge_dir = out_dir.join("forge");
    let creature_dir = forge_dir.join("creature");
    let item_dir = forge_dir.join("item");
    fs::create_dir_all(&api_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&creature_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&item_dir).map_err(|e| e.to_string())?;

    // 1. Export static model/item/tile JSON payloads matching /api/* endpoints
    let models_resp = models::build_models_response(data_dir)?;
    fs::write(
        api_dir.join("models.json"),
        serde_json::to_vec(&models_resp).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let item_models_resp = models::build_item_models_response(data_dir)?;
    fs::write(
        api_dir.join("item_models.json"),
        serde_json::to_vec(&item_models_resp).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let tile_models_resp = models::build_tile_models_response(data_dir, registry)?;
    fs::write(
        api_dir.join("tile_models.json"),
        serde_json::to_vec(&tile_models_resp).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    // 2. Pre-bake all asset-forge creature & item GLB recipes
    let mut forge = ForgeRuntime::from_data_dir(data_dir);
    let recipes_dir = data_dir
        .parent()
        .map(|p| p.join("asset-forge/recipes"))
        .unwrap_or_else(|| Path::new("asset-forge/recipes").to_path_buf());

    let mut creature_count = 0usize;
    let creatures_src = recipes_dir.join("creatures");
    let mut creature_entries: Vec<_> = fs::read_dir(&creatures_src)
        .map_err(|e| format!("read {}: {e}", creatures_src.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("toml"))
        .collect();
    creature_entries.sort();
    for path in creature_entries {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let glb = forge.compile_creature_recipe(stem)?;
        fs::write(creature_dir.join(format!("{stem}.glb")), &glb).map_err(|e| e.to_string())?;
        creature_count += 1;
    }

    let mut item_count = 0usize;
    let items_src = recipes_dir.join("items");
    let mut item_entries: Vec<_> = fs::read_dir(&items_src)
        .map_err(|e| format!("read {}: {e}", items_src.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("toml"))
        .collect();
    item_entries.sort();
    for path in item_entries {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let glb = forge.compile_item_recipe(stem)?;
        fs::write(item_dir.join(format!("{stem}.glb")), &glb).map_err(|e| e.to_string())?;
        item_count += 1;
    }

    // 3. Emit a Quaternius-free forge manifest with relative URLs
    let data_manifest = data_dir.join("asset_manifest.json");
    let manifest_src = if data_manifest.is_file() {
        data_manifest
    } else {
        data_dir
            .parent()
            .map(|p| p.join("assets/quaternius/quaternius_manifest.json"))
            .unwrap_or_else(|| Path::new("assets/quaternius/quaternius_manifest.json").to_path_buf())
    };
    let manifest_text = fs::read_to_string(&manifest_src)
        .map_err(|e| format!("read {}: {e}", manifest_src.display()))?;
    let mut manifest: serde_json::Value =
        serde_json::from_str(&manifest_text).map_err(|e| e.to_string())?;
    if let Some(obj) = manifest.as_object_mut() {
        obj.remove("animations");
    }
    rewrite_forge_urls(&mut manifest);
    fs::write(
        forge_dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    println!(
        "Exported web data to {}: {} creatures, {} items, 3 API JSONs, forge/manifest.json",
        out_dir.display(),
        creature_count,
        item_count
    );
    Ok(())
}

fn rewrite_forge_urls(val: &mut serde_json::Value) {
    match val {
        serde_json::Value::String(s) => {
            if let Some(rest) = s.strip_prefix("/api/forge/") {
                *s = format!("./forge/{rest}");
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                rewrite_forge_urls(item);
            }
        }
        serde_json::Value::Object(map) => {
            for v in map.values_mut() {
                rewrite_forge_urls(v);
            }
        }
        _ => {}
    }
}

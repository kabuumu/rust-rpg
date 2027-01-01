use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use forge_anim::generate_clips_with_config;
use forge_export::export_glb;
use forge_geom::{build_creature_with_config, build_item_with_config};
use forge_schema::{
    load_forge_config, parse_creature_toml, parse_item_toml, resolve_creature, ForgeConfig,
};

pub struct ForgeRuntime {
    recipes_dir: PathBuf,
    config: ForgeConfig,
    cache: BTreeMap<String, Vec<u8>>,
}

impl ForgeRuntime {
    pub fn from_data_dir(data_dir: &Path) -> Self {
        let recipes_dir = resolve_recipes_dir(data_dir);
        let config = load_forge_config(&recipes_dir).unwrap_or_else(|err| {
            eprintln!(
                "Warning: failed to load ForgeConfig from {}: {err}; using defaults",
                recipes_dir.display()
            );
            ForgeConfig::default()
        });
        Self {
            recipes_dir,
            config,
            cache: BTreeMap::new(),
        }
    }

    pub fn compile_creature_recipe(&mut self, recipe_id: &str) -> Result<Vec<u8>, String> {
        if !is_safe_id(recipe_id) {
            return Err(format!("invalid creature recipe id '{recipe_id}'"));
        }
        let cache_key = format!("creature:{recipe_id}");
        if let Some(cached) = self.cache.get(&cache_key) {
            return Ok(cached.clone());
        }
        let path = self
            .recipes_dir
            .join("creatures")
            .join(format!("{recipe_id}.toml"));
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("failed reading {}: {e}", path.display()))?;
        let spec =
            parse_creature_toml(&text).map_err(|e| format!("parse {}: {e}", path.display()))?;
        let resolved = resolve_creature(&spec)
            .map_err(|e| format!("resolve {}: {e}", path.display()))?;
        let compiled = build_creature_with_config(&spec, &self.config)
            .map_err(|e| format!("build {}: {e}", path.display()))?;
        let clips = generate_clips_with_config(&resolved, &compiled, &self.config);
        let glb = export_glb(&compiled, &clips)
            .map_err(|e| format!("export {}: {e}", path.display()))?;
        self.cache.insert(cache_key, glb.clone());
        Ok(glb)
    }

    pub fn compile_item_recipe(&mut self, recipe_id: &str) -> Result<Vec<u8>, String> {
        if !is_safe_id(recipe_id) {
            return Err(format!("invalid item recipe id '{recipe_id}'"));
        }
        let cache_key = format!("item:{recipe_id}");
        if let Some(cached) = self.cache.get(&cache_key) {
            return Ok(cached.clone());
        }
        let path = self
            .recipes_dir
            .join("items")
            .join(format!("{recipe_id}.toml"));
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("failed reading {}: {e}", path.display()))?;
        let spec = parse_item_toml(&text).map_err(|e| format!("parse {}: {e}", path.display()))?;
        let compiled = build_item_with_config(&spec, &self.config)
            .map_err(|e| format!("build {}: {e}", path.display()))?;
        let glb = export_glb(&compiled, &[])
            .map_err(|e| format!("export {}: {e}", path.display()))?;
        self.cache.insert(cache_key, glb.clone());
        Ok(glb)
    }
}

fn resolve_recipes_dir(data_dir: &Path) -> PathBuf {
    if let Some(parent) = data_dir.parent() {
        let candidate = parent.join("asset-forge").join("recipes");
        if candidate.is_dir() {
            return candidate;
        }
    }
    let local = PathBuf::from("asset-forge/recipes");
    if local.is_dir() {
        return local;
    }
    let up = PathBuf::from("../asset-forge/recipes");
    if up.is_dir() {
        return up;
    }
    local
}

fn is_safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_forge_compiles_starter_recipes() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("data");
        let mut rt = ForgeRuntime::from_data_dir(&data_dir);

        let human = rt
            .compile_creature_recipe("human_fighter")
            .expect("compile human_fighter");
        assert_eq!(&human[0..4], b"glTF");
        assert!(human.len() > 1000);
        // Second call hits in-memory cache cleanly
        let human2 = rt
            .compile_creature_recipe("human_fighter")
            .expect("cached human_fighter");
        assert_eq!(human, human2);

        let sword = rt
            .compile_item_recipe("arming_sword")
            .expect("compile arming_sword");
        assert_eq!(&sword[0..4], b"glTF");
    }
}

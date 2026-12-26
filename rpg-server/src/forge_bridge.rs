use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use forge_anim::generate_clips_with_config;
use forge_export::export_glb;
use forge_geom::{build_creature_with_config, build_item_with_config};
use forge_schema::{
    load_forge_config, parse_creature_toml, parse_item_toml, resolve_creature, CreatureSpec,
    ForgeConfig,
};

const MAX_DYNAMIC_CACHE_ENTRIES: usize = 64;

pub struct ForgeRuntime {
    recipes_dir: PathBuf,
    config: ForgeConfig,
    cache: BTreeMap<String, Vec<u8>>,
    dynamic_clips: BTreeMap<String, Vec<String>>,
    dynamic_order: VecDeque<String>,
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
            dynamic_clips: BTreeMap::new(),
            dynamic_order: VecDeque::new(),
        }
    }

    pub fn config(&self) -> &ForgeConfig {
        &self.config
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

    /// Compile an arbitrary procedural `CreatureSpec` at runtime, returning
    /// `(deterministic_hash, glb_bytes, clip_names)` and caching the result in memory.
    pub fn compile_dynamic_creature(
        &mut self,
        spec: &CreatureSpec,
    ) -> Result<(String, Vec<u8>, Vec<String>), String> {
        let canonical = serde_json::to_vec(spec).map_err(|e| e.to_string())?;
        let hash = fnv1a_hex64(&canonical);
        let cache_key = format!("gen:{hash}");
        if let (Some(cached), Some(clips)) = (
            self.cache.get(&cache_key),
            self.dynamic_clips.get(&cache_key),
        ) {
            return Ok((hash, cached.clone(), clips.clone()));
        }
        let resolved = resolve_creature(spec).map_err(|e| format!("resolve: {e}"))?;
        let compiled = build_creature_with_config(spec, &self.config)
            .map_err(|e| format!("build: {e}"))?;
        let clips = generate_clips_with_config(&resolved, &compiled, &self.config);
        let clip_names: Vec<String> = clips.iter().map(|c| c.name.clone()).collect();
        let glb = export_glb(&compiled, &clips).map_err(|e| format!("export: {e}"))?;
        while self.dynamic_order.len() >= MAX_DYNAMIC_CACHE_ENTRIES {
            if let Some(evicted) = self.dynamic_order.pop_front() {
                self.cache.remove(&evicted);
                self.dynamic_clips.remove(&evicted);
            }
        }
        self.cache.insert(cache_key.clone(), glb.clone());
        self.dynamic_clips
            .insert(cache_key.clone(), clip_names.clone());
        self.dynamic_order.push_back(cache_key);
        Ok((hash, glb, clip_names))
    }

    pub fn get_dynamic_glb(&self, hash: &str) -> Option<Vec<u8>> {
        if !is_safe_id(hash) {
            return None;
        }
        self.cache.get(&format!("gen:{hash}")).cloned()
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

fn fnv1a_hex64(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_forge_compiles_starter_recipes_and_dynamic_creature() {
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

        // Compile a modified spec dynamically at runtime
        let mut spec: CreatureSpec = parse_creature_toml(
            &fs::read_to_string(rt.recipes_dir.join("creatures/rat.toml")).unwrap(),
        )
        .unwrap();
        spec.name = "runtime_mutant_rat".to_string();
        let (hash, glb, clips) = rt
            .compile_dynamic_creature(&spec)
            .expect("dynamic compile");
        assert_eq!(&glb[0..4], b"glTF");
        assert!(clips.iter().any(|c| c == "Idle"));
        assert!(clips.iter().any(|c| c == "Attack"));
        assert!(clips.iter().any(|c| c == "Hit"));
        assert!(clips.iter().any(|c| c == "Death"));
        assert_eq!(rt.get_dynamic_glb(&hash).as_deref(), Some(glb.as_slice()));
    }
}

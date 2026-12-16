pub mod config;
pub mod mirror;
pub mod types;

pub use config::*;
pub use mirror::{resolve_creature, SchemaError};
pub use types::*;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub fn parse_creature_toml(input: &str) -> Result<CreatureSpec, SchemaError> {
    toml::from_str(input).map_err(|e| SchemaError::TomlError(e.to_string()))
}

pub fn parse_item_toml(input: &str) -> Result<ItemSpec, SchemaError> {
    toml::from_str(input).map_err(|e| SchemaError::TomlError(e.to_string()))
}

pub fn parse_forge_config_toml(input: &str) -> Result<ForgeConfig, SchemaError> {
    toml::from_str(input).map_err(|e| SchemaError::TomlError(e.to_string()))
}

#[derive(serde::Deserialize)]
struct MaterialsFile {
    #[serde(default)]
    textures: BTreeMap<String, TextureDef>,
}

/// Load `ForgeConfig` from a recipes directory (`<dir>/config/forge.toml` and optional `<dir>/config/materials.toml`).
pub fn load_forge_config(recipes_dir: &Path) -> Result<ForgeConfig, SchemaError> {
    let config_dir = recipes_dir.join("config");
    let forge_path = config_dir.join("forge.toml");
    let mut cfg = if forge_path.exists() {
        let text = fs::read_to_string(&forge_path)
            .map_err(|e| SchemaError::TomlError(format!("{}: {e}", forge_path.display())))?;
        parse_forge_config_toml(&text)?
    } else {
        ForgeConfig::default()
    };

    let mats_path = config_dir.join("materials.toml");
    if mats_path.exists() {
        let text = fs::read_to_string(&mats_path)
            .map_err(|e| SchemaError::TomlError(format!("{}: {e}", mats_path.display())))?;
        let mats: MaterialsFile = toml::from_str(&text)
            .map_err(|e| SchemaError::TomlError(format!("{}: {e}", mats_path.display())))?;
        for (k, v) in mats.textures {
            cfg.textures.insert(k, v);
        }
    }

    Ok(cfg)
}

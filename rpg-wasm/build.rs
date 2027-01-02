use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let data_dir = Path::new(&manifest_dir).join("../data");
    println!("cargo:rerun-if-changed={}", data_dir.display());

    let toml_files = [
        ("materials", "materials.toml"),
        ("armour", "armour.toml"),
        ("accessories", "accessories.toml"),
        ("weapons", "weapons.toml"),
        ("consumables", "consumables.toml"),
        ("ammo", "ammo.toml"),
        ("stances", "stances.toml"),
        ("creatures", "creatures.toml"),
        ("tiles", "tiles.toml"),
        ("quests", "quests.toml"),
        ("dialogues", "dialogues.toml"),
        ("combat", "combat.toml"),
        ("overworld", "overworld.toml"),
        ("dungeon", "dungeon.toml"),
        ("village_gen", "village_gen.toml"),
        ("progression", "progression.toml"),
        ("magic", "magic.toml"),
        ("blessings", "blessings.toml"),
        ("shrine", "shrine.toml"),
    ];

    let out_dir = env::var("OUT_DIR").unwrap();
    let out_dir_path = Path::new(&out_dir);

    let mut out = String::new();
    out.push_str("pub fn embedded_sources() -> rpg_core::ContentSources<'static> {\n");
    out.push_str("    rpg_core::ContentSources {\n");
    for (field, file) in toml_files {
        let abs = data_dir.join(file).canonicalize().unwrap();
        println!("cargo:rerun-if-changed={}", abs.display());
        if field == "dialogues" {
            // Strip authoring-only `intent` / `subtext` metadata before embedding into WASM.
            let raw = fs::read_to_string(&abs).unwrap();
            let stripped: String = raw
                .lines()
                .filter(|line| {
                    let trimmed = line.trim_start();
                    !trimmed.starts_with("intent =")
                        && !trimmed.starts_with("subtext =")
                        && !trimmed.starts_with("intent=")
                        && !trimmed.starts_with("subtext=")
                })
                .map(|line| format!("{line}\n"))
                .collect();
            let runtime_path = out_dir_path.join("dialogues.runtime.toml");
            fs::write(&runtime_path, stripped).unwrap();
            out.push_str(&format!(
                "        {field}: include_str!({:?}),\n",
                runtime_path.to_string_lossy()
            ));
        } else {
            out.push_str(&format!(
                "        {field}: include_str!({:?}),\n",
                abs.to_string_lossy()
            ));
        }
    }

    let models_dir = data_dir.join("models");
    println!("cargo:rerun-if-changed={}", models_dir.display());
    let mut model_paths: Vec<_> = fs::read_dir(&models_dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    model_paths.sort();

    out.push_str("        models: &[\n");
    for p in model_paths {
        let abs = p.canonicalize().unwrap();
        println!("cargo:rerun-if-changed={}", abs.display());
        let name = p.file_name().unwrap().to_string_lossy();
        out.push_str(&format!(
            "            ({:?}, include_str!({:?})),\n",
            name,
            abs.to_string_lossy()
        ));
    }
    out.push_str("        ],\n");
    out.push_str("    }\n}\n");

    fs::write(out_dir_path.join("embedded_data.rs"), out).unwrap();
}

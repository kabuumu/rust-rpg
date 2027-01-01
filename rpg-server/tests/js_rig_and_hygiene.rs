use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use forge_anim::generate_clips_with_config;
use forge_export::export_glb;
use forge_geom::build_creature_with_config;
use forge_schema::{load_forge_config, parse_creature_toml, resolve_creature};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn compile_test_glbs(root: &Path) -> PathBuf {
    let recipes_dir = root.join("asset-forge/recipes");
    let cfg = load_forge_config(&recipes_dir).unwrap_or_default();
    let out_dir = std::env::temp_dir().join("openrpg_js_rig_test_glbs");
    fs::create_dir_all(&out_dir).expect("create temp glb dir");
    for name in ["human_fighter", "goblin", "rat", "asymmetric_brute"] {
        let path = recipes_dir.join("creatures").join(format!("{name}.toml"));
        let text = fs::read_to_string(&path).expect("read creature recipe");
        let spec = parse_creature_toml(&text).expect("parse creature recipe");
        let resolved = resolve_creature(&spec).expect("resolve creature");
        let compiled = build_creature_with_config(&spec, &cfg).expect("build creature");
        let clips = generate_clips_with_config(&resolved, &compiled, &cfg);
        let glb = export_glb(&compiled, &clips).expect("export glb");
        fs::write(out_dir.join(format!("{name}.glb")), glb).expect("write test glb");
    }
    out_dir
}

#[test]
fn js_rig_math_suite_passes() {
    let root = workspace_root();
    let glb_dir = compile_test_glbs(&root);
    for script in [
        "rpg-server/tests/ik_pipeline.test.cjs",
        "rpg-server/tests/ragdoll_physics.test.cjs",
        "rpg-server/tests/swordplay_solver.test.cjs",
    ] {
        let output = Command::new("node")
            .arg("--test")
            .arg(root.join(script))
            .env("FORGE_GLB_DIR", &glb_dir)
            .current_dir(&root)
            .output()
            .expect("node must be installed to run the rig & physics suites");
        assert!(
            output.status.success(),
            "node --test {script} failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn quoted_ids_in_json_dir(dir: &Path, key: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for entry in fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("read json")).expect("json");
        if let Some(id) = value.get("id").and_then(|v| v.as_str()) {
            ids.insert(id.to_string());
        }
        if let Some(bones) = value.get(key).and_then(|v| v.as_array()) {
            for bone in bones {
                if let Some(id) = bone.get("id").and_then(|v| v.as_str()) {
                    ids.insert(id.to_string());
                    if let Some(prefix) = id.strip_suffix("_l") {
                        ids.insert(format!("{prefix}_r"));
                    }
                }
            }
        }
    }
    ids
}

#[test]
fn sprite_baker_has_no_hardcoded_content_ids() {
    let root = workspace_root();
    let data = root.join("data");
    let mut forbidden = BTreeSet::new();
    forbidden.extend(quoted_ids_in_json_dir(&data.join("models"), "bones"));
    forbidden.extend(quoted_ids_in_json_dir(&data.join("item_models"), "bones"));
    forbidden.extend(quoted_ids_in_json_dir(&data.join("tile_models"), "bones"));
    for file in [
        "weapons.toml",
        "creatures.toml",
        "armour.toml",
        "accessories.toml",
    ] {
        let text = fs::read_to_string(data.join(file)).expect("read toml");
        for line in text.lines() {
            if let Some(rest) = line.trim().strip_prefix("id = \"") {
                forbidden.insert(rest.trim_end_matches('"').to_string());
            }
        }
    }
    for js_rel in [
        "rpg-server/src/sprite_baker.js",
        "rpg-server/src/ragdoll_physics.js",
        "rpg-server/src/swordplay_solver.js",
    ] {
        let js = fs::read_to_string(root.join(js_rel)).expect("read js");
        let hits: Vec<_> = forbidden
            .iter()
            .filter(|id| js.contains(&format!("\"{id}\"")) || js.contains(&format!("'{id}'")))
            .collect();
        assert!(
            hits.is_empty(),
            "{js_rel} hardcodes content ids: {hits:?}"
        );
    }
}

#[test]
fn rpg_core_source_hygiene() {
    let root = workspace_root();
    let mut stack = vec![root.join("rpg-core/src")];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("read dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let text = fs::read_to_string(&path).expect("read source");
            for banned in [
                "todo!",
                "unimplemented!",
                "HashMap",
                "HashSet",
                "thread_rng",
            ] {
                assert!(
                    !text.contains(banned),
                    "{} contains banned `{banned}`",
                    path.display()
                );
            }
        }
    }
}

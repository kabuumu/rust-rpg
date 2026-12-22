use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

#[test]
fn js_rig_math_suite_passes() {
    let root = workspace_root();
    let has_quaternius = root
        .join("assets/quaternius/quaternius_manifest.json")
        .is_file()
        && root.join("assets/quaternius/monsters/Puglin.glb").is_file();
    let has_dist = root
        .join("asset-forge/dist/creatures/human_fighter.glb")
        .is_file()
        && root.join("asset-forge/dist/creatures/goblin.glb").is_file();
    for (script, ready, reason) in [
        (
            "rpg-server/tests/ik_pipeline.test.cjs",
            has_quaternius,
            "assets/quaternius not present",
        ),
        (
            "rpg-server/tests/ragdoll_physics.test.cjs",
            has_quaternius,
            "assets/quaternius not present",
        ),
        (
            "rpg-server/tests/swordplay_solver.test.cjs",
            has_dist,
            "asset-forge/dist not generated",
        ),
    ] {
        if !ready {
            eprintln!("skipping {script}: {reason}");
            continue;
        }
        let output = Command::new("node")
            .arg("--test")
            .arg(root.join(script))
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

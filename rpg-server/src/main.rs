mod export_web;
mod forge_bridge;
mod models;
mod server;
mod session_log;

use std::path::PathBuf;
use std::process;

use rpg_core::{ContentRegistry, GameState};

fn resolve_data_dir(explicit: Option<String>) -> PathBuf {
    if let Some(p) = explicit {
        return PathBuf::from(p);
    }
    let local = PathBuf::from("data");
    if local.is_dir() {
        return local;
    }
    let parent = PathBuf::from("../data");
    if parent.is_dir() {
        return parent;
    }
    local
}

fn main() {
    let mut seed: u64 = 42;
    let mut port: u16 = 8765;
    let mut data_arg: Option<String> = None;
    let mut zone_arg: String = "world".to_string();
    let mut archetype_arg: Option<String> = None;
    let mut export_web_dir: Option<PathBuf> = None;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--seed" => {
                if let Some(val) = args.get(i + 1) {
                    seed = val.parse().unwrap_or_else(|_| {
                        eprintln!("Invalid --seed value: {val}");
                        process::exit(1);
                    });
                    i += 1;
                }
            }
            "--port" => {
                if let Some(val) = args.get(i + 1) {
                    port = val.parse().unwrap_or_else(|_| {
                        eprintln!("Invalid --port value: {val}");
                        process::exit(1);
                    });
                    i += 1;
                }
            }
            "--data-dir" => {
                if let Some(val) = args.get(i + 1) {
                    data_arg = Some(val.clone());
                    i += 1;
                }
            }
            "--zone" => {
                if let Some(val) = args.get(i + 1) {
                    zone_arg = val.to_ascii_lowercase();
                    i += 1;
                }
            }
            "--archetype" => {
                if let Some(val) = args.get(i + 1) {
                    archetype_arg = Some(val.clone());
                    i += 1;
                }
            }
            "--export-web" => {
                if let Some(val) = args.get(i + 1) {
                    export_web_dir = Some(PathBuf::from(val));
                    i += 1;
                }
            }
            other => {
                eprintln!("Unknown argument: {other}");
                eprintln!("Usage: rpg-server [--seed <u64>] [--port <u16>] [--data-dir <path>] [--zone <world|frontier|village|keep|dungeon>] [--archetype <id>] [--export-web <dir>]");
                process::exit(1);
            }
        }
        i += 1;
    }

    let data_dir = resolve_data_dir(data_arg);
    let registry = ContentRegistry::load_from_dir(&data_dir).unwrap_or_else(|err| {
        eprintln!(
            "Failed to load TOML data from {}: {err}",
            data_dir.display()
        );
        process::exit(1);
    });

    let loaded_models = models::load_and_validate_models(&data_dir).unwrap_or_else(|err| {
        eprintln!(
            "Failed to validate model blueprints in {}: {err}",
            data_dir.display()
        );
        process::exit(1);
    });
    if let Err(err) = models::validate_creatures_reference_models(&registry, &loaded_models) {
        eprintln!("Creature/model cross-validation failed: {err}");
        process::exit(1);
    }
    let loaded_shapes = models::load_and_validate_armour_shapes(&data_dir).unwrap_or_else(|err| {
        eprintln!(
            "Failed to validate armour shapes in {}: {err}",
            data_dir.display()
        );
        process::exit(1);
    });
    if let Err(err) = models::validate_armour_defs_have_shapes(&registry, &loaded_shapes) {
        eprintln!("Armour/shape cross-validation failed: {err}");
        process::exit(1);
    }
    let loaded_item_models =
        models::load_and_validate_item_models(&data_dir).unwrap_or_else(|err| {
            eprintln!(
                "Failed to validate item models in {}: {err}",
                data_dir.display()
            );
            process::exit(1);
        });
    if let Err(err) = models::validate_items_reference_item_models(&registry, &loaded_item_models) {
        eprintln!("Item/item_model cross-validation failed: {err}");
        process::exit(1);
    }
    let loaded_tile_models =
        models::load_and_validate_tile_models(&data_dir).unwrap_or_else(|err| {
            eprintln!(
                "Failed to validate tile models in {}: {err}",
                data_dir.display()
            );
            process::exit(1);
        });
    if let Err(err) = models::validate_tiles_reference_tile_models(&registry, &loaded_tile_models) {
        eprintln!("Tile/tile_model cross-validation failed: {err}");
        process::exit(1);
    }

    if let Some(out_dir) = export_web_dir {
        if let Err(err) = export_web::export_static_web_data(&data_dir, &registry, &out_dir) {
            eprintln!("Failed to export static web bundle: {err}");
            process::exit(1);
        }
        return;
    }

    let state = match zone_arg.as_str() {
        "keep" => GameState::new_watchtower(seed, &registry),
        "village" => {
            GameState::new_village_with_archetype(seed, archetype_arg.as_deref(), &registry)
        }
        "frontier" => GameState::new_frontier(seed, &registry),
        "dungeon" => GameState::new_dungeon(seed, archetype_arg.as_deref(), &registry),
        _ => GameState::new_world(seed, &registry),
    }
    .unwrap_or_else(|err| {
        eprintln!("Failed to initialize game state: {err}");
        process::exit(1);
    });

    if let Err(err) = server::serve(port, data_dir, registry, state, archetype_arg) {
        eprintln!("Server error: {err}");
        process::exit(1);
    }
}

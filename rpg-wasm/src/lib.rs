use std::alloc::{alloc, dealloc, Layout};
use std::cell::RefCell;
use std::slice;

use rpg_core::{
    preview_action, step_action, AbilityAllocation, ContentRegistry, GameEvent, GameState,
    PlayerAction, ZoneId,
};
use rpg_view::{build_game_view, ActionResponse};
use serde::Deserialize;

include!(concat!(env!("OUT_DIR"), "/embedded_data.rs"));

struct WasmApp {
    registry: ContentRegistry,
    game: GameState,
    initial_zone: ZoneId,
    current_archetype: Option<String>,
    last_output: Vec<u8>,
}

impl WasmApp {
    fn new(seed: u64, zone: ZoneId) -> Result<Self, String> {
        let registry = ContentRegistry::load_from_sources(&embedded_sources())?;
        let game = match zone {
            ZoneId::Keep => GameState::new_watchtower(seed, &registry),
            ZoneId::Village => GameState::new_village(seed, &registry),
            ZoneId::Frontier => GameState::new_frontier(seed, &registry),
            ZoneId::World => GameState::new_world(seed, &registry),
            ZoneId::Dungeon => GameState::new_dungeon(seed, None, &registry),
        }?;
        Ok(Self {
            registry,
            game,
            initial_zone: zone,
            current_archetype: None,
            last_output: Vec::new(),
        })
    }

    fn set_output_bytes(&mut self, bytes: Vec<u8>) -> u64 {
        self.last_output = bytes;
        let ptr = self.last_output.as_ptr() as usize as u64;
        let len = self.last_output.len() as u64;
        (ptr << 32) | len
    }

    fn set_error(&mut self, msg: String) -> u64 {
        let json = serde_json::json!({ "error": msg }).to_string();
        self.set_output_bytes(json.into_bytes())
    }
}

#[derive(Deserialize)]
struct ResetRequest {
    seed: Option<u64>,
    #[serde(default)]
    archetype: Option<String>,
    #[serde(default)]
    ability_allocation: Option<AbilityAllocation>,
    #[serde(default)]
    starting_weapons: Vec<String>,
    #[serde(default)]
    zone: Option<String>,
}

thread_local! {
    static APP: RefCell<Option<WasmApp>> = const { RefCell::new(None) };
}

fn ensure_app<F: FnOnce(&mut WasmApp) -> u64>(f: F) -> u64 {
    APP.with(|cell| {
        let mut opt = cell.borrow_mut();
        if opt.is_none() {
            match WasmApp::new(42, ZoneId::World) {
                Ok(app) => *opt = Some(app),
                Err(err) => {
                    // Fallback buffer leaked only on fatal embedded-data error.
                    let json = serde_json::json!({ "error": err }).to_string().into_bytes();
                    let ptr = json.as_ptr() as usize as u64;
                    let len = json.len() as u64;
                    std::mem::forget(json);
                    return (ptr << 32) | len;
                }
            }
        }
        f(opt.as_mut().unwrap())
    })
}

#[no_mangle]
pub extern "C" fn wasm_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::null_mut();
    }
    let Ok(layout) = Layout::from_size_align(len, 1) else {
        return std::ptr::null_mut();
    };
    // SAFETY: `layout` has non-zero size (`len > 0`) and valid power-of-two alignment 1.
    unsafe { alloc(layout) }
}

#[no_mangle]
pub unsafe extern "C" fn wasm_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len, 1) {
        dealloc(ptr, layout);
    }
}

unsafe fn input_slice<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if ptr.is_null() || len == 0 {
        Some(&[])
    } else if len <= isize::MAX as usize {
        Some(slice::from_raw_parts(ptr, len))
    } else {
        None
    }
}

#[no_mangle]
pub extern "C" fn wasm_get_state() -> u64 {
    ensure_app(|app| {
        let mut view = build_game_view(&app.game, &app.registry, Vec::new());
        view.needs_character_select = app.current_archetype.is_none();
        match serde_json::to_vec(&view) {
            Ok(bytes) => app.set_output_bytes(bytes),
            Err(e) => app.set_error(format!("Failed serializing state: {e}")),
        }
    })
}

#[no_mangle]
pub unsafe extern "C" fn wasm_preview_action(ptr: *const u8, len: usize) -> u64 {
    let Some(input) = input_slice(ptr, len) else {
        return ensure_app(|app| app.set_error("Invalid input slice length".to_string()));
    };
    ensure_app(|app| {
        let action: PlayerAction = match serde_json::from_slice(input) {
            Ok(a) => a,
            Err(e) => return app.set_error(format!("Invalid preview action JSON: {e}")),
        };
        let prev = preview_action(&app.game, &app.registry, &action);
        match serde_json::to_vec(&prev) {
            Ok(bytes) => app.set_output_bytes(bytes),
            Err(e) => app.set_error(format!("Failed serializing preview response: {e}")),
        }
    })
}

#[no_mangle]
pub unsafe extern "C" fn wasm_step_action(ptr: *const u8, len: usize) -> u64 {
    let Some(input) = input_slice(ptr, len) else {
        return ensure_app(|app| app.set_error("Invalid input slice length".to_string()));
    };
    ensure_app(|app| {
        let action: PlayerAction = match serde_json::from_slice(input) {
            Ok(a) => a,
            Err(e) => return app.set_error(format!("Invalid action JSON: {e}")),
        };
        let prev_world_tick = app.game.world_tick;
        let events = step_action(&mut app.game, &app.registry, action);
        let view = build_game_view(&app.game, &app.registry, Vec::new());
        let resp = ActionResponse {
            prev_world_tick,
            state: view,
            events,
        };
        match serde_json::to_vec(&resp) {
            Ok(bytes) => app.set_output_bytes(bytes),
            Err(e) => app.set_error(format!("Failed serializing action response: {e}")),
        }
    })
}

#[no_mangle]
pub unsafe extern "C" fn wasm_reset(ptr: *const u8, len: usize) -> u64 {
    let Some(input) = input_slice(ptr, len) else {
        return ensure_app(|app| app.set_error("Invalid input slice length".to_string()));
    };
    ensure_app(|app| {
        let req: ResetRequest = if input.iter().all(|b| b.is_ascii_whitespace()) {
            ResetRequest {
                seed: None,
                archetype: None,
                ability_allocation: None,
                starting_weapons: Vec::new(),
                zone: None,
            }
        } else {
            match serde_json::from_slice(input) {
                Ok(r) => r,
                Err(e) => return app.set_error(format!("Invalid reset JSON: {e}")),
            }
        };
        let new_seed = req.seed.unwrap_or(app.game.seed);
        let target_zone = match req.zone.as_deref().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("keep") => ZoneId::Keep,
            Some("village") => ZoneId::Village,
            Some("frontier") => ZoneId::Frontier,
            Some("world") => ZoneId::World,
            Some("dungeon") => ZoneId::Dungeon,
            _ => app.initial_zone,
        };
        let alloc_cfg = &app.registry.dungeon.ability_allocation;
        let next_alloc = if let Some(a) = req.ability_allocation {
            if let Err(err) = a.validate(alloc_cfg) {
                return app.set_error(err);
            }
            Some(a)
        } else {
            None
        };
        if req.starting_weapons.len() > 2 {
            return app.set_error(format!(
                "At most 2 starting weapons allowed (got {})",
                req.starting_weapons.len()
            ));
        }
        let next_archetype = next_alloc
            .map(|a| a.key())
            .or_else(|| req.archetype.clone())
            .or_else(|| app.current_archetype.clone());
        let new_game_res = match target_zone {
            ZoneId::Keep => GameState::new_watchtower(new_seed, &app.registry),
            ZoneId::Village => {
                let alloc = next_alloc.unwrap_or_else(|| {
                    let c = &app.registry.dungeon.ability_allocation;
                    AbilityAllocation::new(
                        c.default_strength,
                        c.default_charisma,
                        c.default_stealth,
                    )
                });
                if next_alloc.is_some() || !req.starting_weapons.is_empty() {
                    GameState::new_village_with_loadout(
                        new_seed,
                        alloc,
                        &req.starting_weapons,
                        &app.registry,
                    )
                } else {
                    GameState::new_village_with_archetype(
                        new_seed,
                        next_archetype.as_deref(),
                        &app.registry,
                    )
                }
            }
            ZoneId::Frontier => GameState::new_frontier(new_seed, &app.registry),
            ZoneId::World => GameState::new_world(new_seed, &app.registry),
            ZoneId::Dungeon => {
                let alloc = next_alloc.unwrap_or_else(|| {
                    let c = &app.registry.dungeon.ability_allocation;
                    AbilityAllocation::new(
                        c.default_strength,
                        c.default_charisma,
                        c.default_stealth,
                    )
                });
                if next_alloc.is_some() || !req.starting_weapons.is_empty() {
                    GameState::new_dungeon_with_loadout(
                        new_seed,
                        alloc,
                        &req.starting_weapons,
                        &app.registry,
                    )
                } else {
                    GameState::new_dungeon(new_seed, next_archetype.as_deref(), &app.registry)
                }
            }
        };
        match new_game_res {
            Ok(new_game) => {
                app.initial_zone = target_zone;
                app.current_archetype = next_archetype;
                app.game = new_game;
                let view = build_game_view(&app.game, &app.registry, Vec::new());
                let resp = ActionResponse {
                    prev_world_tick: 0,
                    state: view,
                    events: vec![GameEvent::Info {
                        tick: 0,
                        message: format!("Started new expedition (seed {new_seed})."),
                    }],
                };
                match serde_json::to_vec(&resp) {
                    Ok(bytes) => app.set_output_bytes(bytes),
                    Err(e) => app.set_error(format!("Failed serializing reset response: {e}")),
                }
            }
            Err(e) => app.set_error(e),
        }
    })
}

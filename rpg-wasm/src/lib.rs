use std::cell::RefCell;
use std::slice;

use rpg_core::{step_action, ContentRegistry, GameEvent, GameState, PlayerAction, ZoneId};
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
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

#[no_mangle]
pub unsafe extern "C" fn wasm_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() && len > 0 {
        drop(Vec::from_raw_parts(ptr, 0, len));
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
pub unsafe extern "C" fn wasm_step_action(ptr: *const u8, len: usize) -> u64 {
    let input = if ptr.is_null() || len == 0 {
        &[]
    } else {
        slice::from_raw_parts(ptr, len)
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
    let input = if ptr.is_null() || len == 0 {
        &[]
    } else {
        slice::from_raw_parts(ptr, len)
    };
    ensure_app(|app| {
        let req: ResetRequest = if input.iter().all(|b| b.is_ascii_whitespace()) {
            ResetRequest {
                seed: None,
                archetype: None,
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
        let next_archetype = req.archetype.clone().or_else(|| app.current_archetype.clone());
        let new_game_res = match target_zone {
            ZoneId::Keep => GameState::new_watchtower(new_seed, &app.registry),
            ZoneId::Village => GameState::new_village(new_seed, &app.registry),
            ZoneId::Frontier => GameState::new_frontier(new_seed, &app.registry),
            ZoneId::World => GameState::new_world(new_seed, &app.registry),
            ZoneId::Dungeon => {
                GameState::new_dungeon(new_seed, next_archetype.as_deref(), &app.registry)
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

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rpg_core::{
    preview_action, preview_character_creation, step_action, CharacterCreationSpec,
    ContentRegistry, GameEvent, GameState, PlayerAction, ZoneId,
};
use serde::Deserialize;

use crate::forge_bridge::ForgeRuntime;
use crate::models;
use rpg_server::session_log::SessionLogger;

const CLIENT_HTML: &str = include_str!("client.html");
const MODEL_LAB_HTML: &str = include_str!("model_lab.html");
const SPRITE_BAKER_JS: &str = include_str!("sprite_baker.js");
const QUATERNIUS_LOADER_JS: &str = include_str!("quaternius_loader.js");
const SWORDPLAY_SOLVER_JS: &str = include_str!("swordplay_solver.js");
const CANNON_ES_JS: &str = include_str!("vendor/cannon-es.umd.js");
const RAGDOLL_PHYSICS_JS: &str = include_str!("ragdoll_physics.js");

struct ServerState {
    data_dir: PathBuf,
    registry: ContentRegistry,
    game: GameState,
    initial_zone: ZoneId,
    current_archetype: Option<String>,
    logger: SessionLogger,
}

#[derive(Deserialize)]
struct ResetRequest {
    seed: Option<u64>,
    #[serde(default)]
    character: Option<CharacterCreationSpec>,
    #[serde(default)]
    preset: Option<String>,
    #[serde(default)]
    zone: Option<String>,
}

#[derive(Deserialize)]
struct BugPinRequest {
    #[serde(default)]
    note: String,
    #[serde(default)]
    screenshot_png_base64: Option<String>,
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let trimmed = input
        .strip_prefix("data:image/png;base64,")
        .unwrap_or(input);
    let mut out = Vec::with_capacity((trimmed.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in trimmed.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("Invalid base64 byte in PNG payload".to_string()),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

use rpg_view::{
    build_game_view as build_view_with_meshes, ActionResponse, GameView, StaticMeshPlacement,
};

fn static_mesh(url: &str, x: f32, y: f32, z: f32, rot_y_deg: f32) -> StaticMeshPlacement {
    StaticMeshPlacement {
        url: url.to_string(),
        x,
        y,
        z,
        rot_y_deg,
        scale: [1.0, 1.0, 1.0],
        ground_to_y: None,
        building_id: None,
        cutaway_role: "none".to_string(),
        door_id: None,
        hinge_swing_deg: 0.0,
        surf_class: 0.0,
        light_rgb: None,
        light_radius: None,
        light_offset: None,
    }
}

fn build_village_static_meshes() -> Vec<StaticMeshPlacement> {
    let mut out = Vec::new();
    let v = "/assets/quaternius/village";
    let p = "/assets/quaternius/props";
    let n = "/assets/quaternius/nature";

    // Cottage interior floor (3..9 x 3..9)
    for &fz in &[4.0, 6.0, 8.0] {
        for &fx in &[4.0, 6.0, 8.0] {
            let mut m = static_mesh(&format!("{v}/Floor_WoodDark.gltf"), fx, 0.02, fz, 0.0);
            m.building_id = Some(1);
            out.push(m);
        }
    }

    // Cottage North back wall (z = 3.0, always visible)
    for &(url, wx) in &[
        ("Wall_Plaster_Straight.gltf", 4.0),
        ("Wall_Plaster_Window_Wide_Flat.gltf", 6.0),
        ("Wall_Plaster_Straight.gltf", 8.0),
    ] {
        let mut m = static_mesh(&format!("{v}/{url}"), wx, 0.0, 3.0, 180.0);
        m.building_id = Some(1);
        out.push(m);
    }

    // Cottage West back wall (x = 3.0, always visible)
    for &(url, wz) in &[
        ("Wall_Plaster_Straight.gltf", 4.0),
        ("Wall_Plaster_Window_Wide_Flat.gltf", 6.0),
        ("Wall_Plaster_Straight.gltf", 8.0),
    ] {
        let mut m = static_mesh(&format!("{v}/{url}"), 3.0, 0.0, wz, -90.0);
        m.building_id = Some(1);
        out.push(m);
    }

    // Cottage South front wall (z = 9.0, camera-facing cutaway)
    for &(url, wx) in &[
        ("Wall_Plaster_Window_Wide_Flat.gltf", 4.0),
        ("Wall_Plaster_Door_Flat.gltf", 6.0),
        ("Wall_Plaster_Window_Wide_Flat.gltf", 8.0),
    ] {
        let mut m = static_mesh(&format!("{v}/{url}"), wx, 0.0, 9.0, 0.0);
        m.building_id = Some(1);
        m.cutaway_role = "front_wall".to_string();
        out.push(m);
    }

    // Cottage East front wall (x = 9.0, camera-facing cutaway)
    for &(url, wz) in &[
        ("Wall_Plaster_Straight.gltf", 4.0),
        ("Wall_Plaster_Window_Wide_Flat.gltf", 6.0),
        ("Wall_Plaster_Straight.gltf", 8.0),
    ] {
        let mut m = static_mesh(&format!("{v}/{url}"), 9.0, 0.0, wz, 90.0);
        m.building_id = Some(1);
        m.cutaway_role = "front_wall".to_string();
        out.push(m);
    }

    // Cottage corner trim
    for &(cx, cz, role) in &[
        (3.0, 3.0, "none"),
        (9.0, 3.0, "front_wall"),
        (3.0, 9.0, "front_wall"),
        (9.0, 9.0, "front_wall"),
    ] {
        let mut m = static_mesh(&format!("{v}/Corner_Exterior_Wood.gltf"), cx, 0.0, cz, 0.0);
        m.building_id = Some(1);
        m.cutaway_role = role.to_string();
        out.push(m);
    }

    // Interactive hinged door leaf (Door_1_Flat pivots around local x = 0)
    {
        let mut m = static_mesh(&format!("{v}/Door_1_Flat.gltf"), 5.44, 0.0, 9.0, 0.0);
        m.building_id = Some(1);
        m.cutaway_role = "door_leaf".to_string();
        m.door_id = Some(101);
        m.hinge_swing_deg = -95.0;
        m.surf_class = 1.0;
        out.push(m);
    }

    // Gap-free Cottage Roof + Gables + Chimney
    {
        let mut roof = static_mesh(
            &format!("{v}/Roof_RoundTiles_6x6.gltf"),
            6.0,
            3.12,
            6.0,
            0.0,
        );
        roof.building_id = Some(1);
        roof.cutaway_role = "roof".to_string();
        out.push(roof);

        let mut g_s = static_mesh(&format!("{v}/Roof_Front_Brick6.gltf"), 6.0, 3.12, 9.0, 0.0);
        g_s.building_id = Some(1);
        g_s.cutaway_role = "roof".to_string();
        out.push(g_s);

        let mut g_n = static_mesh(
            &format!("{v}/Roof_Front_Brick6.gltf"),
            6.0,
            3.12,
            3.0,
            180.0,
        );
        g_n.building_id = Some(1);
        g_n.cutaway_role = "roof".to_string();
        out.push(g_n);

        let mut ch = static_mesh(&format!("{v}/Prop_Chimney.gltf"), 4.2, 3.12, 4.2, 0.0);
        ch.building_id = Some(1);
        ch.cutaway_role = "roof".to_string();
        out.push(ch);
    }

    // Wall-mounted lanterns (never placed on ground)
    for &(lx, ly, lz, rot, b_id, role, rgb, rad) in &[
        (
            7.15,
            1.65,
            9.02,
            0.0,
            Some(1),
            "front_wall",
            [255, 198, 118],
            8.5,
        ),
        (6.0, 1.65, 3.05, 0.0, Some(1), "none", [255, 204, 130], 7.5),
        (13.2, 1.75, 3.02, 0.0, None, "none", [255, 188, 108], 8.0),
    ] {
        let mut l = static_mesh(&format!("{p}/Lantern_Wall.gltf"), lx, ly, lz, rot);
        l.scale = [0.55, 0.55, 0.55];
        l.building_id = b_id;
        l.cutaway_role = role.to_string();
        l.surf_class = 1.0;
        l.light_rgb = Some(rgb);
        l.light_radius = Some(rad);
        l.light_offset = Some([0.0, 0.4, 0.55]);
        out.push(l);
    }

    // Cottage interior props (grounded flush on wood floor y = 0.02)
    for &(url, px, pz, rot, scale) in &[
        ("Bed_Twin1.gltf", 4.0, 4.1, 0.0, [0.95, 0.95, 0.95]),
        ("Table_Large.gltf", 7.0, 3.55, 0.0, [0.70, 0.85, 0.85]),
        ("Chair_1.gltf", 6.5, 4.5, 180.0, [0.90, 0.90, 0.90]),
        ("Chest_Wood.gltf", 8.45, 4.5, -90.0, [0.85, 0.85, 0.85]),
    ] {
        let mut m = static_mesh(&format!("{p}/{url}"), px, 0.02, pz, rot);
        m.scale = scale;
        m.ground_to_y = Some(0.02);
        m.building_id = Some(1);
        m.surf_class = 1.0;
        out.push(m);
    }

    // Stone Keep Gate (archway + flanking brick walls + stone floor apron)
    {
        out.push(static_mesh(
            &format!("{v}/Wall_UnevenBrick_Door_Round.gltf"),
            15.0,
            0.0,
            3.0,
            0.0,
        ));
        out.push(static_mesh(
            &format!("{v}/Wall_UnevenBrick_Straight.gltf"),
            13.0,
            0.0,
            3.0,
            0.0,
        ));
        out.push(static_mesh(
            &format!("{v}/Wall_UnevenBrick_Straight.gltf"),
            17.0,
            0.0,
            3.0,
            0.0,
        ));
        out.push(static_mesh(
            &format!("{v}/Floor_UnevenBrick.gltf"),
            15.0,
            0.02,
            3.0,
            0.0,
        ));
        out.push(static_mesh(
            &format!("{v}/Floor_UnevenBrick.gltf"),
            15.0,
            0.02,
            5.0,
            0.0,
        ));
    }

    // Village framing props (fences, wagon, barrels, crates)
    for &(fx, fz, rot) in &[
        (3.0, 17.5, 0.0),
        (5.0, 17.5, 0.0),
        (7.0, 17.5, 0.0),
        (18.5, 11.0, 90.0),
        (18.5, 13.0, 90.0),
        (18.5, 15.0, 90.0),
    ] {
        let mut m = static_mesh(
            &format!("{v}/Prop_WoodenFence_Single.gltf"),
            fx,
            0.0,
            fz,
            rot,
        );
        m.ground_to_y = Some(0.0);
        m.surf_class = 1.0;
        out.push(m);
    }

    {
        let mut wagon = static_mesh(&format!("{v}/Prop_Wagon.gltf"), 16.5, 0.0, 16.0, 90.0);
        wagon.scale = [0.75, 0.75, 0.75];
        wagon.ground_to_y = Some(0.0);
        wagon.surf_class = 1.0;
        out.push(wagon);
    }

    for &(url, px, pz, rot) in &[
        ("Barrel.gltf", 10.5, 7.5, 15.0),
        ("Crate_Wooden.gltf", 10.5, 8.5, 0.0),
        ("Barrel.gltf", 14.5, 17.5, 45.0),
        ("Crate_Wooden.gltf", 17.5, 14.5, 20.0),
    ] {
        let mut m = static_mesh(&format!("{p}/{url}"), px, 0.0, pz, rot);
        m.scale = [0.8, 0.8, 0.8];
        m.ground_to_y = Some(0.0);
        m.surf_class = 1.0;
        out.push(m);
    }

    // Perimeter Nature (trees, pines, bushes, rocks)
    for &(url, nx, nz, rot, s) in &[
        ("CommonTree_1.gltf", 1.5, 5.5, 20.0, 0.85),
        ("Pine_3.gltf", 1.5, 13.5, 45.0, 0.90),
        ("CommonTree_1.gltf", 1.5, 18.5, 110.0, 0.85),
        ("Bush_Common.gltf", 2.5, 11.5, 10.0, 0.75),
        ("Rock_Medium_1.gltf", 2.5, 19.5, 30.0, 0.55),
        ("CommonTree_1.gltf", 5.5, 19.5, 70.0, 0.90),
        ("Bush_Common.gltf", 9.5, 19.5, 140.0, 0.80),
        ("Pine_3.gltf", 10.5, 3.5, 15.0, 0.85),
        ("Rock_Medium_1.gltf", 11.5, 2.5, 95.0, 0.50),
        ("Pine_3.gltf", 11.5, 19.5, 200.0, 0.90),
        ("Bush_Common.gltf", 13.5, 19.5, 50.0, 0.75),
        ("CommonTree_1.gltf", 17.5, 19.5, 160.0, 0.85),
        ("Pine_3.gltf", 18.5, 2.5, 35.0, 0.90),
        ("CommonTree_1.gltf", 18.5, 4.5, 120.0, 0.85),
        ("Bush_Common.gltf", 18.5, 7.5, 80.0, 0.75),
        ("Rock_Medium_1.gltf", 18.5, 18.5, 210.0, 0.55),
        ("CommonTree_1.gltf", 19.5, 8.5, 250.0, 0.85),
        ("Pine_3.gltf", 19.5, 13.5, 15.0, 0.90),
        ("CommonTree_1.gltf", 19.5, 17.5, 90.0, 0.85),
        ("Grass_Common_Short.gltf", 3.5, 18.5, 25.0, 0.85),
        ("Grass_Common_Short.gltf", 8.5, 18.5, 75.0, 0.85),
        ("Grass_Common_Short.gltf", 12.2, 6.5, 125.0, 0.85),
    ] {
        let mut m = static_mesh(&format!("{n}/{url}"), nx, 0.0, nz, rot);
        m.scale = [s, s, s];
        m.ground_to_y = Some(0.0);
        m.surf_class = 1.0;
        out.push(m);
    }

    out
}

fn build_game_view(state: &GameState, reg: &ContentRegistry) -> GameView {
    let static_meshes = match state.zone_id {
        ZoneId::Village => build_village_static_meshes(),
        ZoneId::Keep | ZoneId::Frontier | ZoneId::World | ZoneId::Dungeon | ZoneId::Shrine => {
            Vec::new()
        }
    };
    build_view_with_meshes(state, reg, static_meshes)
}

/// Strips off-screen AI/movement events from the HTTP response while leaving `SessionLogger`
/// telemetry completely unfiltered.
fn filter_events_for_client(events: Vec<GameEvent>, game: &GameState) -> Vec<GameEvent> {
    let active_dlg_npc = game.active_dialogue.as_ref().map(|d| d.npc_id);
    let visible_actor_ids: std::collections::BTreeSet<u64> = game
        .actors
        .iter()
        .filter(|a| {
            a.is_player
                || Some(a.id) == active_dlg_npc
                || game.is_footprint_visible(a.footprint)
        })
        .map(|a| a.id)
        .collect();
    let tile_visible = |x: i32, y: i32| -> bool {
        game.grid
            .idx(x, y)
            .is_some_and(|i| game.visible.get(i).copied().unwrap_or(false))
    };

    events
        .into_iter()
        .filter_map(|ev| match ev {
            GameEvent::EnemyPerceptionEvaluated { actor_id, .. }
            | GameEvent::EnemyDecisionMade { actor_id, .. } => {
                visible_actor_ids.contains(&actor_id).then_some(ev)
            }
            GameEvent::Moved {
                actor_id,
                from_x,
                from_y,
                x,
                y,
                ..
            } => (visible_actor_ids.contains(&actor_id)
                || tile_visible(from_x, from_y)
                || tile_visible(x, y))
            .then_some(ev),
            GameEvent::TelegraphStarted { actor_id, .. } => {
                let any_tile_vis = game
                    .actors
                    .iter()
                    .find(|a| a.id == actor_id)
                    .and_then(|a| a.telegraph.as_ref())
                    .is_some_and(|t| t.target_tiles.iter().any(|&(tx, ty)| tile_visible(tx, ty)));
                (visible_actor_ids.contains(&actor_id) || any_tile_vis).then_some(ev)
            }
            GameEvent::NoiseEmitted {
                tick,
                origin_x,
                origin_y,
                radius,
                volume,
                tiles,
                heard_by,
                reactions,
                is_distraction,
            } => {
                let filtered_heard: Vec<u64> = heard_by
                    .into_iter()
                    .filter(|id| visible_actor_ids.contains(id))
                    .collect();
                let filtered_reactions = reactions
                    .into_iter()
                    .filter(|r| visible_actor_ids.contains(&r.actor_id))
                    .collect();
                let filtered_tiles: Vec<(i32, i32)> = tiles
                    .into_iter()
                    .filter(|&(tx, ty)| tile_visible(tx, ty))
                    .collect();
                Some(GameEvent::NoiseEmitted {
                    tick,
                    origin_x,
                    origin_y,
                    radius,
                    volume,
                    tiles: filtered_tiles,
                    heard_by: filtered_heard,
                    reactions: filtered_reactions,
                    is_distraction,
                })
            }
            other => Some(other),
        })
        .collect()
}

pub fn serve(
    port: u16,
    data_dir: PathBuf,
    registry: ContentRegistry,
    initial_state: GameState,
    current_archetype: Option<String>,
) -> io::Result<()> {
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr)?;
    println!("Listening on http://{addr}");
    let _ = io::stdout().flush();

    let initial_zone = initial_state.zone_id;
    let log_dir = SessionLogger::resolve_log_dir(&data_dir);
    let logger = SessionLogger::new(log_dir, &initial_state, &registry);
    let forge = Arc::new(Mutex::new(ForgeRuntime::from_data_dir(&data_dir)));
    let shared = Arc::new(Mutex::new(ServerState {
        data_dir,
        registry,
        game: initial_state,
        initial_zone,
        current_archetype,
        logger,
    }));

    let active_conns = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                if active_conns.fetch_add(1, Ordering::AcqRel) >= MAX_CONCURRENT_CONNECTIONS {
                    active_conns.fetch_sub(1, Ordering::AcqRel);
                    let _ = write_response(
                        &mut stream,
                        503,
                        "application/json",
                        br#"{"error":"Too many concurrent connections"}"#,
                    );
                    continue;
                }
                let st = Arc::clone(&shared);
                let fg = Arc::clone(&forge);
                let conns = Arc::clone(&active_conns);
                if thread::Builder::new()
                    .name("http-worker".into())
                    .spawn(move || {
                        struct ConnGuard(Arc<AtomicUsize>);
                        impl Drop for ConnGuard {
                            fn drop(&mut self) {
                                self.0.fetch_sub(1, Ordering::AcqRel);
                            }
                        }
                        let _guard = ConnGuard(conns);
                        let _ = handle_client(stream, st, fg);
                    })
                    .is_err()
                {
                    active_conns.fetch_sub(1, Ordering::AcqRel);
                }
            }
            Err(err) => eprintln!("Accept error: {err}"),
        }
    }
    Ok(())
}

const MAX_CONCURRENT_CONNECTIONS: usize = 64;
const MAX_REQUEST_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_HEADER_LINE_BYTES: usize = 8192;
const MAX_HEADERS: usize = 64;
const SOCKET_READ_TIMEOUT: Duration = Duration::from_secs(5);
const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

fn read_bounded_line<R: BufRead>(reader: &mut R, max_bytes: usize) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut limited = reader.take((max_bytes + 1) as u64);
    let n = limited.read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "HTTP header line exceeds limit",
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid UTF-8 in HTTP header"))
}

fn is_local_host_or_origin(val: &str) -> bool {
    let trimmed = val.trim();
    let host_port = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed)
        .split('/')
        .next()
        .unwrap_or("");
    let host = if host_port.starts_with('[') {
        host_port
            .split(']')
            .next()
            .map(|h| format!("{h}]"))
            .unwrap_or_default()
    } else {
        host_port.split(':').next().unwrap_or("").to_string()
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]"
}

fn handle_client(
    mut stream: TcpStream,
    shared: Arc<Mutex<ServerState>>,
    forge: Arc<Mutex<ForgeRuntime>>,
) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(SOCKET_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_WRITE_TIMEOUT));
    let cloned = stream.try_clone()?;
    let mut reader = BufReader::new(cloned);

    let Some(request_line) = (match read_bounded_line(&mut reader, MAX_HEADER_LINE_BYTES) {
        Ok(line) => line,
        Err(_) => {
            return write_response(&mut stream, 431, "text/plain", b"Request Header Too Large");
        }
    }) else {
        return Ok(());
    };
    let parts: Vec<&str> = request_line.trim_end().split_whitespace().collect();
    if parts.len() < 2 {
        return write_response(&mut stream, 400, "text/plain", b"Bad Request");
    }
    let method = parts[0];
    let path = parts[1].split('?').next().unwrap_or("/");

    let mut content_length: Option<usize> = None;
    let mut host_header: Option<String> = None;
    let mut origin_header: Option<String> = None;
    let mut content_type: Option<String> = None;
    let mut header_count = 0usize;
    loop {
        let line = match read_bounded_line(&mut reader, MAX_HEADER_LINE_BYTES) {
            Ok(Some(l)) => l,
            Ok(None) => break,
            Err(_) => {
                return write_response(
                    &mut stream,
                    431,
                    "text/plain",
                    b"Request Header Fields Too Large",
                );
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        header_count += 1;
        if header_count > MAX_HEADERS {
            return write_response(
                &mut stream,
                431,
                "text/plain",
                b"Too Many Request Headers",
            );
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let val = v.trim();
            if k.eq_ignore_ascii_case("content-length") {
                if content_length.is_some() {
                    let msg = serde_json::json!({ "error": "Duplicate Content-Length header" })
                        .to_string();
                    return write_response(&mut stream, 400, "application/json", msg.as_bytes());
                }
                match val.parse::<usize>() {
                    Ok(n) if n <= MAX_REQUEST_BODY_BYTES => content_length = Some(n),
                    Ok(_) => {
                        let msg = serde_json::json!({ "error": "Request body exceeds 1 MB limit" })
                            .to_string();
                        return write_response(&mut stream, 413, "application/json", msg.as_bytes());
                    }
                    Err(_) => {
                        let msg = serde_json::json!({ "error": "Invalid Content-Length header" })
                            .to_string();
                        return write_response(&mut stream, 400, "application/json", msg.as_bytes());
                    }
                }
            } else if k.eq_ignore_ascii_case("transfer-encoding") {
                let msg = serde_json::json!({ "error": "Transfer-Encoding is not supported" })
                    .to_string();
                return write_response(&mut stream, 400, "application/json", msg.as_bytes());
            } else if k.eq_ignore_ascii_case("host") {
                host_header = Some(val.to_string());
            } else if k.eq_ignore_ascii_case("origin") {
                origin_header = Some(val.to_string());
            } else if k.eq_ignore_ascii_case("content-type") {
                content_type = Some(val.to_string());
            }
        }
    }

    if let Some(ref host) = host_header {
        if !is_local_host_or_origin(host) {
            let msg = serde_json::json!({ "error": "Forbidden Host header" }).to_string();
            return write_response(&mut stream, 403, "application/json", msg.as_bytes());
        }
    }
    if method == "POST" {
        if let Some(ref origin) = origin_header {
            if !is_local_host_or_origin(origin) {
                let msg = serde_json::json!({ "error": "Forbidden cross-origin POST" }).to_string();
                return write_response(&mut stream, 403, "application/json", msg.as_bytes());
            }
        }
        if content_length.unwrap_or(0) > 0 {
            let is_json = content_type
                .as_deref()
                .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("application/json"));
            if !is_json {
                let msg =
                    serde_json::json!({ "error": "Content-Type must be application/json" })
                        .to_string();
                return write_response(&mut stream, 415, "application/json", msg.as_bytes());
            }
        }
    }

    let content_length = content_length.unwrap_or(0);
    let mut body = Vec::with_capacity(content_length.min(4096));
    if content_length > 0 {
        (&mut reader)
            .take(content_length as u64)
            .read_to_end(&mut body)?;
        if body.len() != content_length {
            let msg = serde_json::json!({ "error": "Incomplete request body" }).to_string();
            return write_response(&mut stream, 400, "application/json", msg.as_bytes());
        }
    }

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => write_response(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            CLIENT_HTML.as_bytes(),
        ),
        ("GET", "/model-lab") | ("GET", "/model-lab/") => write_response(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            MODEL_LAB_HTML.as_bytes(),
        ),
        ("GET", "/sprite_baker.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            SPRITE_BAKER_JS.as_bytes(),
        ),
        ("GET", "/quaternius_loader.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            QUATERNIUS_LOADER_JS.as_bytes(),
        ),
        ("GET", "/swordplay_solver.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            SWORDPLAY_SOLVER_JS.as_bytes(),
        ),
        ("GET", "/cannon-es.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            CANNON_ES_JS.as_bytes(),
        ),
        ("GET", "/ragdoll_physics.js") => write_response(
            &mut stream,
            200,
            "application/javascript; charset=utf-8",
            RAGDOLL_PHYSICS_JS.as_bytes(),
        ),
        ("GET", "/api/forge/config") => {
            let json = {
                let guard = forge.lock().unwrap_or_else(|e| e.into_inner());
                serde_json::to_vec(guard.config()).unwrap()
            };
            write_response(&mut stream, 200, "application/json", &json)
        }
        ("POST", "/api/forge/compile") => {
            let parsed: Result<forge_schema::CreatureSpec, _> = serde_json::from_slice(&body);
            match parsed {
                Ok(spec) => {
                    let res = {
                        let mut guard = forge.lock().unwrap_or_else(|e| e.into_inner());
                        guard.compile_dynamic_creature(&spec)
                    };
                    match res {
                        Ok((hash, glb, clips)) => {
                            let resp = serde_json::json!({
                                "id": format!("gen_{hash}"),
                                "url": format!("/api/forge/gen/{hash}.glb"),
                                "bytes": glb.len(),
                                "clips": clips,
                            });
                            let bytes = serde_json::to_vec(&resp).unwrap();
                            write_response(&mut stream, 200, "application/json", &bytes)
                        }
                        Err(err) => {
                            let msg = serde_json::json!({ "error": err }).to_string();
                            write_response(&mut stream, 400, "application/json", msg.as_bytes())
                        }
                    }
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err.to_string() }).to_string();
                    write_response(&mut stream, 400, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", p) if p.starts_with("/api/forge/creature/") && p.ends_with(".glb") => {
            let id = &p["/api/forge/creature/".len()..p.len() - 4];
            let res = {
                let mut guard = forge.lock().unwrap_or_else(|e| e.into_inner());
                guard.compile_creature_recipe(id)
            };
            match res {
                Ok(bytes) => write_response(&mut stream, 200, "model/gltf-binary", &bytes),
                Err(err) => write_response(&mut stream, 404, "text/plain", err.as_bytes()),
            }
        }
        ("GET", p) if p.starts_with("/api/forge/item/") && p.ends_with(".glb") => {
            let id = &p["/api/forge/item/".len()..p.len() - 4];
            let res = {
                let mut guard = forge.lock().unwrap_or_else(|e| e.into_inner());
                guard.compile_item_recipe(id)
            };
            match res {
                Ok(bytes) => write_response(&mut stream, 200, "model/gltf-binary", &bytes),
                Err(err) => write_response(&mut stream, 404, "text/plain", err.as_bytes()),
            }
        }
        ("GET", p) if p.starts_with("/api/forge/gen/") && p.ends_with(".glb") => {
            let hash = &p["/api/forge/gen/".len()..p.len() - 4];
            let bytes_opt = {
                let guard = forge.lock().unwrap_or_else(|e| e.into_inner());
                guard.get_dynamic_glb(hash)
            };
            match bytes_opt {
                Some(bytes) => write_response(&mut stream, 200, "model/gltf-binary", &bytes),
                None => write_response(&mut stream, 404, "text/plain", b"Not Found"),
            }
        }
        ("GET", p) if p.starts_with("/assets/quaternius/") || p.starts_with("/assets/overworld/") => {
            let (subdir, rel_raw) = if let Some(rest) = p.strip_prefix("/assets/quaternius/") {
                ("quaternius", rest)
            } else {
                ("overworld", &p["/assets/overworld/".len()..])
            };
            let rel = rel_raw.replace("%20", " ");
            if rel.is_empty() || rel.starts_with('/') || rel.contains("..") || rel.contains('\\') {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            }
            let data_dir = {
                let guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                guard.data_dir.clone()
            };
            let candidate_root = data_dir
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("assets")
                .join(subdir);
            let assets_root = if candidate_root.is_dir() {
                candidate_root
            } else {
                PathBuf::from("assets").join(subdir)
            };
            let Ok(canon_root) = std::fs::canonicalize(&assets_root) else {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            };
            let Ok(canon_target) = std::fs::canonicalize(canon_root.join(&rel)) else {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            };
            if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            }
            let Ok(bytes) = std::fs::read(&canon_target) else {
                return write_response(&mut stream, 404, "text/plain", b"Not Found");
            };
            let ext = canon_target
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let mime = match ext.as_str() {
                "gltf" => "model/gltf+json",
                "glb" => "model/gltf-binary",
                "bin" => "application/octet-stream",
                "png" => "image/png",
                "webp" => "image/webp",
                "jpg" | "jpeg" => "image/jpeg",
                "json" => "application/json",
                _ => "application/octet-stream",
            };
            write_response(&mut stream, 200, mime, &bytes)
        }
        ("GET", "/api/models") => {
            let data_dir = {
                let guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                guard.data_dir.clone()
            };
            match models::build_models_response(&data_dir) {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", "/api/item_models") => {
            let data_dir = {
                let guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                guard.data_dir.clone()
            };
            match models::build_item_models_response(&data_dir) {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", "/api/tile_models") => {
            let (data_dir, registry) = {
                let guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                (guard.data_dir.clone(), guard.registry.clone())
            };
            match models::build_tile_models_response(&data_dir, &registry) {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", "/api/lab_gear") => {
            let (data_dir, registry) = {
                let guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                (guard.data_dir.clone(), guard.registry.clone())
            };
            match models::build_lab_gear_response(&data_dir, &registry) {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    write_response(&mut stream, 500, "application/json", msg.as_bytes())
                }
            }
        }
        ("GET", "/favicon.ico") => write_response(&mut stream, 204, "image/x-icon", b""),
        ("GET", "/api/health") => {
            write_response(&mut stream, 200, "application/json", br#"{"ok":true}"#)
        }
        ("GET", "/api/state") => {
            let guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            let mut view = build_game_view(&guard.game, &guard.registry);
            view.needs_character_select = guard.current_archetype.is_none();
            let json = serde_json::to_vec(&view).unwrap();
            write_response(&mut stream, 200, "application/json", &json)
        }
        ("POST", "/api/preview") => {
            let action: PlayerAction = match serde_json::from_slice(&body) {
                Ok(a) => a,
                Err(e) => {
                    let msg =
                        serde_json::json!({ "error": format!("Invalid preview action JSON: {e}") })
                            .to_string();
                    return write_response(&mut stream, 400, "application/json", msg.as_bytes());
                }
            };
            let guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            let prev = preview_action(&guard.game, &guard.registry, &action);
            let json = serde_json::to_vec(&prev).unwrap();
            write_response(&mut stream, 200, "application/json", &json)
        }
        ("POST", "/api/action") => {
            let action: PlayerAction = match serde_json::from_slice(&body) {
                Ok(a) => a,
                Err(e) => {
                    let msg =
                        serde_json::json!({ "error": format!("Invalid action JSON: {e}") })
                            .to_string();
                    return write_response(&mut stream, 400, "application/json", msg.as_bytes());
                }
            };
            let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            let ServerState {
                registry,
                game,
                logger,
                ..
            } = &mut *guard;
            let prev_world_tick = game.world_tick;
            let events = step_action(game, registry, action.clone());
            logger.log_turn(prev_world_tick, &action, game, registry, &events);
            let client_events = filter_events_for_client(events, game);
            let view = build_game_view(game, registry);
            let resp = ActionResponse {
                prev_world_tick,
                state: view,
                events: client_events,
            };
            let json = serde_json::to_vec(&resp).unwrap();
            write_response(&mut stream, 200, "application/json", &json)
        }
        ("POST", "/api/preview_character") => {
            let guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            let spec: CharacterCreationSpec = if body.iter().all(|b| b.is_ascii_whitespace()) {
                CharacterCreationSpec::level1_default(&guard.registry)
            } else {
                match serde_json::from_slice(&body) {
                    Ok(s) => s,
                    Err(e) => {
                        let msg = serde_json::json!({
                            "error": format!("Invalid character preview JSON: {e}")
                        })
                        .to_string();
                        return write_response(
                            &mut stream,
                            400,
                            "application/json",
                            msg.as_bytes(),
                        );
                    }
                }
            };
            match preview_character_creation(&spec, &guard.registry) {
                Ok(prev) => {
                    let json = serde_json::to_vec(&prev).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(e) => {
                    let msg = serde_json::json!({ "error": e }).to_string();
                    write_response(&mut stream, 400, "application/json", msg.as_bytes())
                }
            }
        }
        ("POST", "/api/bug_pin") => {
            let req: BugPinRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
                BugPinRequest {
                    note: String::new(),
                    screenshot_png_base64: None,
                }
            } else {
                match serde_json::from_slice(&body) {
                    Ok(r) => r,
                    Err(e) => {
                        let msg = serde_json::json!({
                            "error": format!("Invalid bug_pin JSON: {e}")
                        })
                        .to_string();
                        return write_response(
                            &mut stream,
                            400,
                            "application/json",
                            msg.as_bytes(),
                        );
                    }
                }
            };
            let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            let ServerState { game, logger, .. } = &mut *guard;
            let session_id = logger.session_id().to_string();
            let seq = logger.turn_seq();
            let screenshot_name = if let Some(ref b64) = req.screenshot_png_base64 {
                match decode_base64(b64) {
                    Ok(bytes) if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => {
                        let snap_dir = logger.log_dir().join("snapshots");
                        let _ = std::fs::create_dir_all(&snap_dir);
                        let fname = format!("{session_id}_turn_{seq}.png");
                        let snap_path = snap_dir.join(&fname);
                        if std::fs::write(&snap_path, &bytes).is_ok() {
                            eprintln!(
                                "[bug-pin] saved snapshot {}",
                                snap_path.display()
                            );
                            Some(fname)
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            } else {
                None
            };
            let (logged_session_id, logged_seq) =
                logger.log_bug_pin(game, req.note.trim(), screenshot_name.as_deref());
            let resp = serde_json::json!({
                "ok": true,
                "session_id": logged_session_id,
                "seq": logged_seq,
                "world_tick": game.world_tick,
                "area": game.region.region_name,
                "screenshot_file": screenshot_name,
            });
            let json = serde_json::to_vec(&resp).unwrap();
            write_response(&mut stream, 200, "application/json", &json)
        }
        ("POST", "/api/reset") => {
            let req: ResetRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
                ResetRequest {
                    seed: None,
                    character: None,
                    preset: None,
                    zone: None,
                }
            } else {
                match serde_json::from_slice(&body) {
                    Ok(r) => r,
                    Err(e) => {
                        let msg = serde_json::json!({
                            "error": format!("Invalid reset JSON: {e}")
                        })
                        .to_string();
                        return write_response(
                            &mut stream,
                            400,
                            "application/json",
                            msg.as_bytes(),
                        );
                    }
                }
            };
            let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            let new_seed = req.seed.unwrap_or(guard.game.seed);
            let target_zone = match req.zone.as_deref().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("keep") => ZoneId::Keep,
                Some("village") => ZoneId::Village,
                Some("frontier") => ZoneId::Frontier,
                Some("world") => ZoneId::World,
                Some("dungeon") => ZoneId::Dungeon,
                Some("shrine") => ZoneId::Shrine,
                _ => guard.initial_zone,
            };
            let spec_res = if let Some(spec) = req.character {
                spec.normalized(&guard.registry)
            } else if let Some(pid) = req.preset.as_deref().filter(|s| !s.is_empty()) {
                CharacterCreationSpec::from_preset(pid, &guard.registry)
            } else {
                Ok(CharacterCreationSpec::level1_default(&guard.registry))
            };
            let spec = match spec_res {
                Ok(s) => s,
                Err(err) => {
                    let msg = serde_json::json!({ "error": err }).to_string();
                    return write_response(&mut stream, 400, "application/json", msg.as_bytes());
                }
            };
            let next_archetype = Some(spec.label_id());
            let new_game_res =
                GameState::new_with_character(target_zone, new_seed, &spec, &guard.registry);
            match new_game_res {
                Ok(new_game) => {
                    guard.logger.log_reset(new_seed, target_zone);
                    guard.initial_zone = target_zone;
                    guard.current_archetype = next_archetype;
                    guard.game = new_game;
                    let ServerState {
                        registry,
                        game,
                        logger,
                        ..
                    } = &mut *guard;
                    logger.start_session(game, registry);
                    let view = build_game_view(game, registry);
                    let resp = ActionResponse {
                        prev_world_tick: 0,
                        state: view,
                        events: vec![GameEvent::Info {
                            tick: 0,
                            message: format!("Started new expedition (seed {new_seed})."),
                        }],
                    };
                    let json = serde_json::to_vec(&resp).unwrap();
                    write_response(&mut stream, 200, "application/json", &json)
                }
                Err(e) => {
                    let status = if e.contains("starting weapon")
                        || e.contains("starter_weapons")
                        || e.contains("Unknown weapon")
                        || e.contains("At most 2")
                    {
                        400
                    } else {
                        500
                    };
                    let msg = serde_json::json!({ "error": e.to_string() }).to_string();
                    write_response(&mut stream, status, "application/json", msg.as_bytes())
                }
            }
        }
        _ => write_response(&mut stream, 404, "text/plain", b"Not Found"),
    }
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpg_core::actor::ActorActionKind;
    use rpg_view::weapon_visual_from_inst;
    use std::path::PathBuf;

    fn test_data_dir() -> PathBuf {
        let local = PathBuf::from("data");
        if local.is_dir() {
            return local;
        }
        PathBuf::from("../data")
    }

    #[test]
    fn test_game_view_serializes_and_action_parses() {
        let reg = ContentRegistry::load_from_dir(&test_data_dir()).unwrap();
        let state = GameState::new_watchtower(42, &reg).unwrap();
        let view = build_game_view(&state, &reg);
        let json = serde_json::to_string(&view).unwrap();
        assert!(json.contains("state_hash"));
        assert!(json.contains("zone_summaries"));
        assert!(!json.contains("combat_decision"));
        assert!(json.contains("\"guarding\":false"));

        let act: PlayerAction = serde_json::from_str(r#"{"type":"Move","dx":1,"dy":0}"#).unwrap();
        assert!(matches!(act, PlayerAction::Move { dx: 1, dy: 0 }));
        assert!(serde_json::from_str::<PlayerAction>(r#"{"type":"Guard"}"#).is_err());
        assert!(serde_json::from_str::<PlayerAction>(r#"{"type":"Dodge"}"#).is_err());
        assert!(
            serde_json::from_str::<PlayerAction>(r#"{"type":"SwitchStance","stance_id":"balanced"}"#)
                .is_err()
        );
    }

    #[test]
    fn test_idle_player_guards_visually_during_incoming_windup() {
        let reg = ContentRegistry::load_from_dir(&test_data_dir()).unwrap();
        let mut state = GameState::new_watchtower(42, &reg).unwrap();
        let bandit_id = state
            .actors
            .iter()
            .find(|actor| actor.role == "skirmisher")
            .unwrap()
            .id;
        for actor in &mut state.actors {
            if !actor.is_player && actor.id != bandit_id {
                actor.hp = 0;
            }
        }
        let player_id = state.player().unwrap().id;
        state.actors[0].footprint = rpg_core::grid::Footprint::new(28, 23, 2, 2);
        let bandit = state
            .actors
            .iter_mut()
            .find(|actor| actor.id == bandit_id)
            .unwrap();
        bandit.footprint = rpg_core::grid::Footprint::new(30, 23, 2, 2);
        bandit.facing = (-1, 0);
        bandit.pending_attack = Some(rpg_core::actor::PendingAttack {
            attack_id: 1,
            target_ids: vec![player_id],
            start_tick: state.world_tick,
            impact_tick: state.world_tick + 40,
            end_tick: state.world_tick + 60,
            resolved: false,
            weapon_def_id: "test_weapon".into(),
            stance_id: bandit.stance_id.clone(),
            flanking: false,
            outcome_tag: None,
            ammo_def_id: None,
            is_backstab: false,
            backstab_mult: 0.0,
        });
        state.recompute_fov();

        let view = build_game_view(&state, &reg);
        let player = view.actors.iter().find(|actor| actor.is_player).unwrap();
        assert_eq!(player.anim_state, "guard");
        assert_eq!(player.action_kind, ActorActionKind::Guard);
        assert!(player.guarding);
    }

    #[test]
    fn test_sprite_baker_js_embedded_and_visual_snapshot() {
        assert!(!SPRITE_BAKER_JS.is_empty());
        assert!(SPRITE_BAKER_JS.contains("SpriteBakerEngine"));
        assert!(SPRITE_BAKER_JS.contains("SceneRenderer"));

        let reg = ContentRegistry::load_from_dir(&test_data_dir()).unwrap();
        let state = GameState::new_watchtower(42, &reg).unwrap();
        let view = build_game_view(&state, &reg);
        let player = view.actors.iter().find(|a| a.is_player).unwrap();
        assert!(!player.visual_armour.is_empty());
        assert!(player.visual_main_hand.is_some());
        assert_eq!(player.anim_state, "idle");
        assert!((player.light_level - 1.0).abs() < 0.001);
        assert!(!view.ground_items.is_empty());
        assert!(!view.ground_items[0].item.silhouette.is_empty());
        assert_eq!(player.model_id, "human");
    }

    #[test]
    fn test_lab_gear_presets_cover_every_attack_style() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let resp = models::build_lab_gear_response(&dir, &reg).unwrap();
        let mut droppable_styles = std::collections::BTreeSet::new();
        for w in reg.weapons.values() {
            if w.droppable && w.hand_slot != rpg_core::items::HandSlot::OffHand {
                droppable_styles.insert(w.attack_style.as_str());
            }
        }
        for style in droppable_styles {
            assert!(
                resp.presets
                    .iter()
                    .any(|p| p.attack_style.as_deref() == Some(style)),
                "no lab preset for {style}"
            );
        }
        assert!(
            resp.presets.iter().any(|p| p.mh.is_none()),
            "unarmed preset"
        );
        let json = serde_json::to_value(&resp).unwrap();
        assert!(json["presets"][0]["mh"]["attack_style"].is_string());
    }

    #[test]
    fn test_lab_gear_catalog_and_preset_slots() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let resp = models::build_lab_gear_response(&dir, &reg).unwrap();
        assert_eq!(resp.catalog.weapons.len(), reg.weapons.len());
        assert_eq!(resp.catalog.armour.len(), reg.armour.len());
        assert_eq!(resp.catalog.accessories.len(), reg.accessories.len());
        assert_eq!(resp.catalog.materials.len(), reg.materials.len());

        for acc in &resp.catalog.accessories {
            if acc.slot_kind == "Cloak" {
                assert!(acc.visual.is_some(), "cloak '{}' missing visual", acc.id);
            } else {
                assert!(
                    acc.visual.is_none(),
                    "non-cloak '{}' should not have cloak visual",
                    acc.id
                );
            }
        }

        let sword_shield = resp
            .presets
            .iter()
            .find(|p| p.id == "sword_shield")
            .expect("sword_shield preset");
        assert_eq!(
            sword_shield.slots.main_hand.as_deref(),
            Some("arming_sword")
        );
        assert_eq!(
            sword_shield.slots.off_hand.as_deref(),
            Some("heater_shield")
        );
        assert!(sword_shield.slots.head.is_some());
        assert!(sword_shield.slots.torso.is_some());
        assert!(sword_shield.slots.hands.is_some());
        assert!(sword_shield.slots.legs.is_some());
        assert!(sword_shield.slots.feet.is_some());

        let unarmed = resp
            .presets
            .iter()
            .find(|p| p.id == "unarmed")
            .expect("unarmed preset");
        assert!(unarmed.slots.main_hand.is_none());
        assert!(unarmed.slots.off_hand.is_none());
        assert!(unarmed.slots.head.is_none());
        assert!(unarmed.slots.torso.is_none());

        let axe = resp
            .catalog
            .weapons
            .iter()
            .find(|w| w.id == "battle_axe")
            .expect("battle_axe in catalog");
        assert_eq!(axe.visual_1h.attack_style, "slash_1h");
        assert!(axe.droppable);
    }

    #[test]
    fn test_attack_style_resolves_for_occupied_off_hand() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let club = reg.instantiate_weapon(1, "ogre_greatclub", None).unwrap();
        let two = weapon_visual_from_inst(&club, &reg, false).unwrap();
        let one = weapon_visual_from_inst(&club, &reg, true).unwrap();
        assert_eq!(two.attack_style(), "bludgeon_2h");
        assert_eq!(one.attack_style(), "bludgeon_1h");
        let mut state = GameState::new_watchtower(42, &reg).unwrap();
        state.visible.fill(true);
        let view = serde_json::to_value(build_game_view(&state, &reg)).unwrap();
        let spider = view["actors"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["role"] == "spider_knight")
            .unwrap();
        assert_eq!(spider["attack_style"], "slash_1h");
        assert_eq!(spider["visual_main_hand"]["attack_style"], "slash_1h");
    }

    #[test]
    fn test_all_model_blueprints_load_and_cross_validate() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let loaded = models::load_and_validate_models(&dir).unwrap();
        for id in [
            "human",
            "goblin",
            "rat",
            "dog",
            "bear",
            "ogre",
            "spider_centaur",
            "serpent_kin",
            "winged_gargoyle",
        ] {
            assert!(loaded.contains_key(id), "missing model blueprint '{id}'");
        }
        models::validate_creatures_reference_models(&reg, &loaded).unwrap();
        let shapes = models::load_and_validate_armour_shapes(&dir).unwrap();
        assert!(shapes.len() >= 16);
        assert!(
            shapes.values().any(|s| s.accessory.is_some()),
            "cloak shape required"
        );
        models::validate_armour_defs_have_shapes(&reg, &shapes).unwrap();
        let item_models = models::load_and_validate_item_models(&dir).unwrap();
        assert!(item_models.len() >= 25);
        assert!(
            item_models.contains_key("belt"),
            "2x1 belt item model required"
        );
        assert!(item_models.contains_key("lantern_charm"));
        models::validate_items_reference_item_models(&reg, &item_models).unwrap();
        let tile_models = models::load_and_validate_tile_models(&dir).unwrap();
        assert!(tile_models.len() >= 12);
        models::validate_tiles_reference_tile_models(&reg, &tile_models).unwrap();
    }

    #[test]
    fn test_generic_interpreter_and_model_lab_embedded() {
        assert!(!MODEL_LAB_HTML.is_empty());
        assert!(MODEL_LAB_HTML.contains("__MODEL_LAB_STATUS"));
        assert!(MODEL_LAB_HTML.contains("lineup_abominations"));
        assert!(MODEL_LAB_HTML.contains("activeGear"));
        assert!(MODEL_LAB_HTML.contains("env_props"));
        assert!(MODEL_LAB_HTML.contains("Env & Props"));
        assert!(MODEL_LAB_HTML.contains("/api/tile_models"));
        assert!(SPRITE_BAKER_JS.contains("ModelEngine"));
        assert!(SPRITE_BAKER_JS.contains("TileModelEngine"));
        assert!(SPRITE_BAKER_JS.contains("ModelLabRenderer"));
        assert!(SPRITE_BAKER_JS.contains("resolveArmourShape"));
        assert!(SPRITE_BAKER_JS.contains("appendTileBlueprintMesh"));
        assert!(SPRITE_BAKER_JS.contains("appendItemBlueprintMesh"));
        assert!(SPRITE_BAKER_JS.contains("uLightPosRad"));
        assert!(SPRITE_BAKER_JS.contains("uLightColor"));
        assert!(SPRITE_BAKER_JS.contains("analyzeRig"));
        assert!(SPRITE_BAKER_JS.contains("evaluateProceduralPose"));
        assert!(SPRITE_BAKER_JS.contains("clampJointRotation"));
        assert!(SPRITE_BAKER_JS.contains("solveTwoBoneChain"));
        assert!(SPRITE_BAKER_JS.contains("offhand_grip_anchor"));
        assert!(SPRITE_BAKER_JS.contains("grip_anchor"));
        assert!(SPRITE_BAKER_JS.contains("getMountMatrix"));
        assert!(MODEL_LAB_HTML.contains("Idle Guard"));
        assert!(MODEL_LAB_HTML.contains("/api/lab_gear"));
        assert!(SPRITE_BAKER_JS.contains("ATTACK_STYLE_PROFILES"));
        assert!(SPRITE_BAKER_JS.contains("tip_anchor"));
        assert!(SPRITE_BAKER_JS.contains("mount_socket"));
        assert!(MODEL_LAB_HTML.contains("Joints / Sockets"));
        assert!(MODEL_LAB_HTML.contains("phaseInput"));
        assert!(
            !SPRITE_BAKER_JS.contains("bone.id === \"knee\"")
                && !SPRITE_BAKER_JS.contains("bone.id === \"elbow\"")
                && !SPRITE_BAKER_JS.contains("bone.id.toLowerCase()"),
            "rig motion must be declared by IK chains, not bone names"
        );
        assert!(SPRITE_BAKER_JS.contains("appendCombatVfx"));
        assert!(SPRITE_BAKER_JS.contains("worldToVirtual"));
        assert!(SPRITE_BAKER_JS.contains("pickWorldVirtual"));
        assert!(MODEL_LAB_HTML.contains("activeAnimMode"));
        assert!(MODEL_LAB_HTML.contains("FRAME_PROGRESS"));
        assert!(MODEL_LAB_HTML.contains("equipBar"));
        assert!(MODEL_LAB_HTML.contains("equippedSlots"));
        assert!(MODEL_LAB_HTML.contains("slotMainHand"));
        assert!(MODEL_LAB_HTML.contains("slotOffHand"));
        assert!(MODEL_LAB_HTML.contains("slotHead"));
        assert!(MODEL_LAB_HTML.contains("slotTorso"));
        assert!(MODEL_LAB_HTML.contains("slotHands"));
        assert!(MODEL_LAB_HTML.contains("slotLegs"));
        assert!(MODEL_LAB_HTML.contains("slotFeet"));
        assert!(MODEL_LAB_HTML.contains("slotCloak"));
        assert!(MODEL_LAB_HTML.contains("slotMaterial"));
        assert!(CLIENT_HTML.contains("playbackTimeline"));
        assert!(CLIENT_HTML.contains("prev_world_tick"));
        assert!(CLIENT_HTML.contains("__ANIM_STATUS"));
        assert!(CLIENT_HTML.contains("resolveMouseIntent"));
        assert!(CLIENT_HTML.contains("drawPixelCursor"));
        assert!(CLIENT_HTML.contains("data-cursor-kind"));
        assert!(CLIENT_HTML.contains("CELL_PX = 20"));
        assert!(CLIENT_HTML.contains("scaleMode"));
        assert!(CLIENT_HTML.contains("drawFloatingTooltip"));
        assert!(SPRITE_BAKER_JS.contains("inventoryCellPx"));
        assert!(SPRITE_BAKER_JS.contains("uIsIcon"));
        assert!(
            !SPRITE_BAKER_JS.contains("addWeaponMesh")
                && !SPRITE_BAKER_JS.contains("sil === \"sword\"")
                && !SPRITE_BAKER_JS.contains("sil === \"spear\"")
                && !SPRITE_BAKER_JS.contains("sil === \"heater_shield\""),
            "sprite_baker.js must not contain legacy hardcoded weapon/shield geometry builders"
        );
        assert!(
            !SPRITE_BAKER_JS.contains("body_plan") && !SPRITE_BAKER_JS.contains("posture"),
            "sprite_baker.js must not reference legacy body_plan or posture"
        );
        assert!(
            !SPRITE_BAKER_JS.contains("if (zone === \"Head\")")
                && !SPRITE_BAKER_JS.contains("else if (zone === \"Torso\")"),
            "sprite_baker.js must not contain hardcoded zone armour geometry branches"
        );
        assert!(!CANNON_ES_JS.is_empty());
        assert!(!RAGDOLL_PHYSICS_JS.is_empty());
        assert!(!SWORDPLAY_SOLVER_JS.is_empty());
        assert!(SPRITE_BAKER_JS.contains("resolveActorSwordplaySpec"));
        assert!(CLIENT_HTML.contains("/cannon-es.js"));
        assert!(CLIENT_HTML.contains("/ragdoll_physics.js"));
        assert!(CLIENT_HTML.contains("/swordplay_solver.js"));
        assert!(CLIENT_HTML.contains("getOrRollStrikeZone"));
    }

    #[test]
    fn test_game_view_keeps_persistent_corpses_with_death_info() {
        let reg = ContentRegistry::load_from_dir(&test_data_dir()).unwrap();
        let mut state = GameState::new_watchtower(42, &reg).unwrap();
        let cap_id = state
            .actors
            .iter()
            .find(|a| a.role == "captain")
            .unwrap()
            .id;
        state.actors[0].footprint = rpg_core::grid::Footprint::new(28, 23, 2, 2);
        if let Some(cap) = state.actors.iter_mut().find(|a| a.id == cap_id) {
            cap.hp = 1;
            cap.facing = (1, 0);
        }
        step_action(&mut state, &reg, PlayerAction::Attack { target_id: cap_id });
        let view = build_game_view(&state, &reg);
        let corpse = view
            .actors
            .iter()
            .find(|a| a.id == cap_id)
            .expect("slain enemy must remain in GameView as a persistent corpse");
        assert!(!corpse.alive);
        assert_eq!(corpse.anim_state, "dead");
        assert!(corpse.mass_kg > 0.0);
        assert!(corpse.death_info.is_some());
        assert!(corpse.visual_main_hand.is_none());
        assert!(
            !corpse.visual_armour.is_empty(),
            "corpse view retains visual armour snapshot while loot is on the floor"
        );
    }

    #[test]
    fn test_village_static_meshes_exist_with_valid_uris() {
        let dir = test_data_dir();
        let workspace = dir.parent().expect("workspace root");
        if !workspace.join("assets/quaternius").is_dir() {
            eprintln!("skipping test_village_static_meshes_exist_with_valid_uris: assets/quaternius not present");
            return;
        }
        let placements = build_village_static_meshes();
        assert!(!placements.is_empty());
        let mut checked = std::collections::BTreeSet::new();
        for m in &placements {
            let rel = m
                .url
                .strip_prefix("/assets/quaternius/")
                .expect("static mesh url must be under /assets/quaternius/");
            if !checked.insert(rel.to_string()) {
                continue;
            }
            let gltf_path = workspace.join("assets/quaternius").join(rel);
            assert!(gltf_path.is_file(), "missing gltf {}", gltf_path.display());
            let gltf: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&gltf_path).unwrap()).unwrap();
            let parent = gltf_path.parent().unwrap();
            for buf in gltf["buffers"].as_array().into_iter().flatten() {
                if let Some(uri) = buf["uri"].as_str() {
                    if !uri.starts_with("data:") {
                        let decoded = uri.replace("%20", " ");
                        assert!(
                            parent.join(&decoded).is_file(),
                            "missing buffer {decoded} for {}",
                            gltf_path.display()
                        );
                    }
                }
            }
            for img in gltf["images"].as_array().into_iter().flatten() {
                if let Some(uri) = img["uri"].as_str() {
                    if !uri.starts_with("data:") {
                        let decoded = uri.replace("%20", " ");
                        assert!(
                            parent.join(&decoded).is_file(),
                            "missing image {decoded} for {}",
                            gltf_path.display()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_filter_events_for_client_strips_offscreen_ai_leaks() {
        let dir = test_data_dir();
        let reg = ContentRegistry::load_from_dir(&dir).unwrap();
        let mut state = GameState::new_dungeon(42, Some("thief"), &reg).unwrap();
        let varek_id = state
            .actors
            .iter()
            .find(|a| a.role == "dungeon_warlord")
            .unwrap()
            .id;
        let raw_events = step_action(&mut state, &reg, PlayerAction::Wait);
        assert!(
            raw_events.iter().any(|e| matches!(
                e,
                GameEvent::EnemyPerceptionEvaluated { actor_id, .. } if *actor_id == varek_id
            )),
            "unfiltered core events should still carry full telemetry for session logging"
        );
        let filtered = filter_events_for_client(raw_events, &state);
        for ev in &filtered {
            match ev {
                GameEvent::EnemyPerceptionEvaluated { actor_id, .. }
                | GameEvent::EnemyDecisionMade { actor_id, .. } => {
                    let a = state.actors.iter().find(|a| a.id == *actor_id).unwrap();
                    assert!(
                        state.is_footprint_visible(a.footprint),
                        "off-screen AI event for actor {actor_id} leaked past filter_events_for_client"
                    );
                }
                _ => {}
            }
        }
    }
}

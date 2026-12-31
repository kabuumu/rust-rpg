use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use rpg_core::{
    is_footprint_in_shadow_with_props, state_hash, step_action, AlertState, CharacterCreationSpec,
    ContentRegistry, Disposition, GameEvent, GameState, PlayerAction, ZoneId,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct PlayerSnapshot {
    pos: (i32, i32),
    facing: (i32, i32),
    hp: i32,
    max_hp: i32,
    stamina: i32,
    max_stamina: i32,
    stealth_active: bool,
    in_shadow: bool,
    room: String,
    main_hand: Option<String>,
    off_hand: Option<String>,
}

#[derive(Serialize)]
struct EnemySnapshot {
    id: u64,
    name: String,
    role: String,
    faction: String,
    pos: (i32, i32),
    facing: (i32, i32),
    hp: i32,
    max_hp: i32,
    alert_state: AlertState,
    disposition: Disposition,
    action_kind: String,
}

#[derive(Serialize)]
struct BugPinRecord<'a> {
    record_type: &'static str,
    session_id: &'a str,
    seq: u64,
    world_tick: u64,
    timestamp_unix_secs: u64,
    zone: &'static str,
    area: &'a str,
    player_pos: (i32, i32),
    note: &'a str,
    screenshot_file: Option<&'a str>,
}

#[derive(Serialize)]
struct SessionStartRecord<'a> {
    record_type: &'static str,
    session_id: &'a str,
    timestamp_unix_secs: u64,
    git_hash: Option<&'a str>,
    git_dirty: Option<bool>,
    seed: u64,
    zone: &'static str,
    character_spec: Option<&'a CharacterCreationSpec>,
    starting_weapons: &'a [String],
    player_spawn: (i32, i32),
    goal_pos: [i32; 2],
    log_path: String,
}

#[derive(Serialize)]
struct SessionResetRecord<'a> {
    record_type: &'static str,
    session_id: &'a str,
    timestamp_unix_secs: u64,
    next_seed: u64,
    next_zone: &'static str,
}

#[derive(Serialize)]
struct TurnRecord<'a> {
    record_type: &'static str,
    session_id: &'a str,
    seq: u64,
    world_tick_before: u64,
    world_tick_after: u64,
    state_hash_after: String,
    action: &'a PlayerAction,
    player: Option<PlayerSnapshot>,
    events: &'a [GameEvent],
    enemies: Vec<EnemySnapshot>,
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_git_version(repo_dir: &Path) -> (Option<String>, Option<bool>) {
    let hash = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let dirty = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| !s.trim().is_empty());

    (hash, dirty)
}

fn zone_str(z: ZoneId) -> &'static str {
    match z {
        ZoneId::Keep => "keep",
        ZoneId::Village => "village",
        ZoneId::Frontier => "frontier",
        ZoneId::World => "world",
        ZoneId::Dungeon => "dungeon",
        ZoneId::Shrine => "shrine",
    }
}

fn player_snapshot(state: &GameState, reg: &ContentRegistry) -> Option<PlayerSnapshot> {
    let p = state.player()?;
    let in_shadow = is_footprint_in_shadow_with_props(&state.grid, &state.props, p.footprint);
    Some(PlayerSnapshot {
        pos: (p.footprint.x, p.footprint.y),
        facing: p.facing,
        hp: p.hp,
        max_hp: p.max_hp,
        stamina: p.stamina,
        max_stamina: p.max_stamina,
        stealth_active: p.stealth_active,
        in_shadow,
        room: state.region.region_name.clone(),
        main_hand: p.equipment.main_hand.as_ref().map(|i| i.display_name(reg)),
        off_hand: p.equipment.off_hand.as_ref().map(|i| i.display_name(reg)),
    })
}

fn enemy_snapshots(state: &GameState) -> Vec<EnemySnapshot> {
    state
        .actors
        .iter()
        .filter(|a| !a.is_player && a.is_alive())
        .map(|a| EnemySnapshot {
            id: a.id,
            name: a.name.clone(),
            role: a.role.clone(),
            faction: a.faction.clone(),
            pos: (a.footprint.x, a.footprint.y),
            facing: a.facing,
            hp: a.hp,
            max_hp: a.max_hp,
            alert_state: a.alert_state,
            disposition: a.disposition,
            action_kind: format!("{:?}", a.action_kind),
        })
        .collect()
}

pub struct SessionLogger {
    log_dir: PathBuf,
    latest_path: PathBuf,
    current_path: PathBuf,
    session_id: String,
    session_counter: u64,
    turn_seq: u64,
    git_hash: Option<String>,
    git_dirty: Option<bool>,
    session_file: Option<File>,
    latest_file: Option<File>,
}

impl SessionLogger {
    pub fn resolve_log_dir(data_dir: &Path) -> PathBuf {
        let root = data_dir.parent().unwrap_or_else(|| Path::new("."));
        root.join("logs").join("playtests")
    }

    pub fn new(log_dir: PathBuf, state: &GameState, reg: &ContentRegistry) -> Self {
        let repo_dir = log_dir
            .parent()
            .and_then(|p| p.parent())
            .filter(|p| p.exists())
            .unwrap_or_else(|| Path::new("."));
        let (git_hash, git_dirty) = read_git_version(repo_dir);
        let mut logger = Self {
            latest_path: log_dir.join("latest.jsonl"),
            current_path: PathBuf::new(),
            log_dir,
            session_id: String::new(),
            session_counter: 0,
            turn_seq: 0,
            git_hash,
            git_dirty,
            session_file: None,
            latest_file: None,
        };
        logger.start_session(state, reg);
        logger
    }

    pub fn start_session(&mut self, state: &GameState, reg: &ContentRegistry) {
        let _ = fs::create_dir_all(&self.log_dir);
        self.session_counter += 1;
        self.turn_seq = 0;
        let ts = unix_secs();
        let z = zone_str(state.zone_id);
        let file_name = format!(
            "session_{ts}_{}_seed{}_{z}.jsonl",
            self.session_counter, state.seed
        );
        self.session_id = format!("session_{ts}_{}", self.session_counter);
        self.current_path = self.log_dir.join(&file_name);

        self.session_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.current_path)
            .ok();
        self.latest_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.latest_path)
            .ok();

        let spawn = state
            .player()
            .map(|p| (p.footprint.x, p.footprint.y))
            .unwrap_or((0, 0));
        let rec = SessionStartRecord {
            record_type: "session_start",
            session_id: &self.session_id,
            timestamp_unix_secs: ts,
            git_hash: self.git_hash.as_deref(),
            git_dirty: self.git_dirty,
            seed: state.seed,
            zone: z,
            character_spec: state.character_spec.as_ref(),
            starting_weapons: &state.starting_weapons,
            player_spawn: spawn,
            goal_pos: reg.dungeon.goal_pos,
            log_path: self.current_path.display().to_string(),
        };
        let _ = write_json_line(&mut self.session_file, &mut self.latest_file, &rec);
        let ver = match (&self.git_hash, self.git_dirty) {
            (Some(h), Some(true)) => format!("{h}-dirty"),
            (Some(h), _) => h.clone(),
            _ => "unknown".to_string(),
        };
        eprintln!(
            "[playtest-log] {} (git {ver}, mirrored to {})",
            self.current_path.display(),
            self.latest_path.display()
        );
    }

    pub fn log_reset(&mut self, next_seed: u64, next_zone: ZoneId) {
        let rec = SessionResetRecord {
            record_type: "session_reset",
            session_id: &self.session_id,
            timestamp_unix_secs: unix_secs(),
            next_seed,
            next_zone: zone_str(next_zone),
        };
        let _ = write_json_line(&mut self.session_file, &mut self.latest_file, &rec);
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn turn_seq(&self) -> u64 {
        self.turn_seq
    }

    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    pub fn log_bug_pin(
        &mut self,
        state: &GameState,
        note: &str,
        screenshot_file: Option<&str>,
    ) -> (String, u64) {
        let player_pos = state
            .player()
            .map(|p| (p.footprint.x, p.footprint.y))
            .unwrap_or((0, 0));
        let rec = BugPinRecord {
            record_type: "bug_pin",
            session_id: &self.session_id,
            seq: self.turn_seq,
            world_tick: state.world_tick,
            timestamp_unix_secs: unix_secs(),
            zone: zone_str(state.zone_id),
            area: &state.region.region_name,
            player_pos,
            note,
            screenshot_file,
        };
        let _ = write_json_line(&mut self.session_file, &mut self.latest_file, &rec);
        (self.session_id.clone(), self.turn_seq)
    }

    pub fn log_turn(
        &mut self,
        world_tick_before: u64,
        action: &PlayerAction,
        state: &GameState,
        reg: &ContentRegistry,
        events: &[GameEvent],
    ) {
        self.turn_seq += 1;
        let rec = TurnRecord {
            record_type: "turn",
            session_id: &self.session_id,
            seq: self.turn_seq,
            world_tick_before,
            world_tick_after: state.world_tick,
            state_hash_after: format!("{:016x}", state_hash(state)),
            action,
            player: player_snapshot(state, reg),
            events,
            enemies: enemy_snapshots(state),
        };
        let _ = write_json_line(&mut self.session_file, &mut self.latest_file, &rec);
    }
}

fn write_json_line<T: Serialize>(
    session_file: &mut Option<File>,
    latest_file: &mut Option<File>,
    value: &T,
) -> io::Result<()> {
    let mut line = serde_json::to_vec(value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    line.push(b'\n');
    if let Some(ref mut f) = session_file {
        f.write_all(&line)?;
        let _ = f.flush();
    }
    if let Some(ref mut f) = latest_file {
        f.write_all(&line)?;
        let _ = f.flush();
    }
    Ok(())
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayReport {
    pub turns_replayed: usize,
    pub final_tick: u64,
    pub final_hash: String,
    pub zones_visited: Vec<ZoneId>,
}

#[derive(Deserialize)]
struct ReplaySessionStart {
    seed: u64,
    zone: String,
    #[serde(default)]
    character_spec: Option<CharacterCreationSpec>,
    #[serde(default)]
    starting_weapons: Vec<String>,
}

#[derive(Deserialize)]
struct ReplayTurn {
    seq: u64,
    world_tick_before: u64,
    world_tick_after: u64,
    state_hash_after: String,
    action: PlayerAction,
}

fn parse_zone_str(z: &str) -> Result<ZoneId, String> {
    match z {
        "keep" => Ok(ZoneId::Keep),
        "village" => Ok(ZoneId::Village),
        "frontier" => Ok(ZoneId::Frontier),
        "world" => Ok(ZoneId::World),
        "dungeon" => Ok(ZoneId::Dungeon),
        "shrine" => Ok(ZoneId::Shrine),
        other => Err(format!("Unknown zone '{other}' in session_start record")),
    }
}

fn build_state_from_start(
    start: &ReplaySessionStart,
    reg: &ContentRegistry,
) -> Result<GameState, String> {
    let zone = parse_zone_str(&start.zone)?;
    if let Some(ref spec) = start.character_spec {
        return GameState::new_with_character(zone, start.seed, spec, reg);
    }
    if !start.starting_weapons.is_empty() {
        let mut spec = CharacterCreationSpec::level1_default(reg);
        spec.starting_weapons = start.starting_weapons.clone();
        return GameState::new_with_character(zone, start.seed, &spec, reg);
    }
    match zone {
        ZoneId::Village => GameState::new_village(start.seed, reg),
        ZoneId::Dungeon => GameState::new_dungeon(start.seed, None, reg),
        ZoneId::Shrine => GameState::new_shrine(start.seed, None, reg),
        ZoneId::Keep => GameState::new_watchtower(start.seed, reg),
        ZoneId::Frontier => GameState::new_frontier(start.seed, reg),
        ZoneId::World => GameState::new_world(start.seed, reg),
    }
}

/// Parses a `session_log` JSONL buffer from scratch, replays every `PlayerAction` against a
/// fresh `GameState`, and verifies bit-for-bit identical `world_tick` and `state_hash_after`
/// on every single turn.
#[allow(dead_code)]
pub fn replay_session_jsonl(jsonl: &str, reg: &ContentRegistry) -> Result<ReplayReport, String> {
    let mut state: Option<GameState> = None;
    let mut turns_replayed = 0usize;
    let mut zones_visited: Vec<ZoneId> = Vec::new();

    for (line_idx, raw) in jsonl.lines().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|e| format!("Line {}: invalid JSON: {e}", line_idx + 1))?;
        let rec_type = val
            .get("record_type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("Line {}: missing record_type", line_idx + 1))?;

        match rec_type {
            "session_start" => {
                let start: ReplaySessionStart = serde_json::from_value(val)
                    .map_err(|e| format!("Line {}: invalid session_start: {e}", line_idx + 1))?;
                let fresh = build_state_from_start(&start, reg)?;
                if zones_visited.last() != Some(&fresh.zone_id) {
                    zones_visited.push(fresh.zone_id);
                }
                state = Some(fresh);
            }
            "session_reset" => {
                state = None;
            }
            "bug_pin" => {
                // Non-sim bookmark record; skip during deterministic state replay.
            }
            "turn" => {
                let st = state.as_mut().ok_or_else(|| {
                    format!(
                        "Line {}: turn encountered before session_start",
                        line_idx + 1
                    )
                })?;
                let turn: ReplayTurn = serde_json::from_value(val)
                    .map_err(|e| format!("Line {}: invalid turn record: {e}", line_idx + 1))?;
                if st.world_tick != turn.world_tick_before {
                    return Err(format!(
                        "Turn seq={} world_tick_before mismatch: replay={} vs logged={}",
                        turn.seq, st.world_tick, turn.world_tick_before
                    ));
                }
                let _events = step_action(st, reg, turn.action);
                if st.world_tick != turn.world_tick_after {
                    return Err(format!(
                        "Turn seq={} world_tick_after mismatch: replay={} vs logged={}",
                        turn.seq, st.world_tick, turn.world_tick_after
                    ));
                }
                let actual_hash = format!("{:016x}", state_hash(st));
                if actual_hash != turn.state_hash_after {
                    return Err(format!(
                        "Turn seq={} state_hash_after mismatch: replay={} vs logged={}",
                        turn.seq, actual_hash, turn.state_hash_after
                    ));
                }
                if zones_visited.last() != Some(&st.zone_id) {
                    zones_visited.push(st.zone_id);
                }
                turns_replayed += 1;
            }
            other => {
                return Err(format!(
                    "Line {}: unknown record_type '{other}'",
                    line_idx + 1
                ));
            }
        }
    }

    let final_state = state.ok_or_else(|| "Session log contained no active session".to_string())?;
    Ok(ReplayReport {
        turns_replayed,
        final_tick: final_state.world_tick,
        final_hash: format!("{:016x}", state_hash(&final_state)),
        zones_visited,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpg_core::grid::{Footprint, TileKind};
    use rpg_core::{
        assert_dungeon_invariants, assert_dungeon_invariants_with_registry, compute_buy_price,
        merchant_catalog_items, SkillKind,
    };
    use std::collections::{BTreeMap, VecDeque};

    fn load_test_reg() -> ContentRegistry {
        let data_dir = if Path::new("data").is_dir() {
            PathBuf::from("data")
        } else {
            PathBuf::from("../data")
        };
        ContentRegistry::load_from_dir(&data_dir).expect("load registry")
    }

    fn step_and_log(
        logger: &mut SessionLogger,
        state: &mut GameState,
        reg: &ContentRegistry,
        action: PlayerAction,
    ) -> Vec<GameEvent> {
        let prev = state.world_tick;
        let events = step_action(state, reg, action.clone());
        logger.log_turn(prev, &action, state, reg, &events);
        events
    }

    /// Shortest cardinal 2x2 path avoiding walls, locked doors, and optionally living NPCs.
    fn find_walk_steps_with_opts<F>(
        state: &GameState,
        ignore_patrollers: bool,
        goal: &F,
    ) -> Vec<(i32, i32)>
    where
        F: Fn(&GameState, Footprint) -> bool,
    {
        let p = state.player().expect("player");
        let start = p.footprint;
        if goal(state, start) {
            return Vec::new();
        }
        let mut parent: BTreeMap<(i32, i32), ((i32, i32), (i32, i32))> = BTreeMap::new();
        let mut queue = VecDeque::new();
        parent.insert((start.x, start.y), ((start.x, start.y), (0, 0)));
        queue.push_back((start.x, start.y));

        let can_step = |fp: Footprint| -> bool {
            let tiles_ok = fp.tiles().into_iter().all(|(tx, ty)| match state.grid.get(tx, ty) {
                Some(TileKind::LinkedDoor { door_id, .. }) => {
                    !state.doors.get(&door_id).is_some_and(|d| d.locked && !d.broken)
                }
                Some(tile) => tile.is_passable_for(fp.w, fp.h),
                None => false,
            });
            if !tiles_ok {
                return false;
            }
            !state.actors.iter().any(|a| {
                !a.is_player
                    && a.is_alive()
                    && !(ignore_patrollers
                        && a.disposition != Disposition::Hostile
                        && a.patrol_waypoints.len() >= 2)
                    && a.footprint.overlaps(fp)
            })
        };

        let mut target_pos = None;
        while let Some((cx, cy)) = queue.pop_front() {
            for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
                let nx = cx + dx;
                let ny = cy + dy;
                if parent.contains_key(&(nx, ny)) {
                    continue;
                }
                let cand = Footprint::new(nx, ny, start.w, start.h);
                if !can_step(cand) {
                    continue;
                }
                parent.insert((nx, ny), ((cx, cy), (dx, dy)));
                if goal(state, cand) {
                    target_pos = Some((nx, ny));
                    break;
                }
                queue.push_back((nx, ny));
            }
            if target_pos.is_some() {
                break;
            }
        }

        let Some(mut cur) = target_pos else {
            return Vec::new();
        };
        let mut steps = Vec::new();
        while cur != (start.x, start.y) {
            let (prev, dir) = parent[&cur];
            steps.push(dir);
            cur = prev;
        }
        steps.reverse();
        steps
    }

    fn walk_until<F>(
        logger: &mut SessionLogger,
        state: &mut GameState,
        reg: &ContentRegistry,
        goal: F,
    ) where
        F: Fn(&GameState, Footprint) -> bool,
    {
        for _ in 0..160 {
            let p_fp = state.player().expect("player").footprint;
            if goal(state, p_fp) {
                return;
            }
            let steps = find_walk_steps_with_opts(state, false, &goal);
            let Some(&(dx, dy)) = steps.first() else {
                // If a patrolling neutral NPC transiently blocks a choke point, wait a turn
                // rather than failing immediately.
                let static_steps = find_walk_steps_with_opts(state, true, &goal);
                if !static_steps.is_empty() {
                    step_and_log(logger, state, reg, PlayerAction::Wait);
                    continue;
                }
                panic!("No walkable 2x2 path found from {:?}", p_fp);
            };
            let next_fp = p_fp.shifted(dx, dy);
            // If stepping onto a closed unlocked door, open it explicitly first
            let closed_door = next_fp.tiles().into_iter().find_map(|(tx, ty)| {
                if let Some(TileKind::LinkedDoor { door_id, open: false }) = state.grid.get(tx, ty) {
                    Some(door_id)
                } else {
                    None
                }
            });
            if let Some(did) = closed_door {
                step_and_log(logger, state, reg, PlayerAction::ToggleDoor { door_id: Some(did) });
            }
            let zone_before = state.zone_id;
            let ow_before = state.overworld_active;
            step_and_log(logger, state, reg, PlayerAction::Move { dx, dy });
            if state.zone_id != zone_before || (state.overworld_active && !ow_before) {
                return;
            }
            if state.active_dialogue.is_some() {
                step_and_log(
                    logger,
                    state,
                    reg,
                    PlayerAction::DialogueReply {
                        choice_id: "toll_pay".to_string(),
                    },
                );
                step_and_log(logger, state, reg, PlayerAction::CloseDialogue);
            }
        }
        panic!("walk_until exceeded step budget");
    }

    #[test]
    fn test_session_logger_writes_valid_jsonl_with_ai_events() {
        let reg = load_test_reg();
        let mut state = GameState::new_dungeon(42, None, &reg).expect("create dungeon");

        let tmp_dir = std::env::temp_dir().join(format!(
            "openrpg_session_log_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);

        let mut logger = SessionLogger::new(tmp_dir.clone(), &state, &reg);
        step_and_log(&mut logger, &mut state, &reg, PlayerAction::Wait);

        let latest = tmp_dir.join("latest.jsonl");
        let contents = fs::read_to_string(&latest).expect("read latest.jsonl");
        let lines: Vec<serde_json::Value> = contents
            .lines()
            .map(|l| serde_json::from_str(l).expect("valid JSON line"))
            .collect();
        assert_eq!(lines.len(), 2, "expected session_start + 1 turn line");
        assert_eq!(lines[0]["record_type"], "session_start");
        assert!(lines[0].get("git_hash").is_some(), "expected git_hash field");
        assert!(lines[0].get("git_dirty").is_some(), "expected git_dirty field");
        assert_eq!(lines[1]["record_type"], "turn");
        assert_eq!(lines[1]["action"]["type"], "Wait");

        let ev_arr = lines[1]["events"].as_array().expect("events array");
        assert!(
            ev_arr.iter().any(|e| e["type"] == "EnemyPerceptionEvaluated"),
            "expected EnemyPerceptionEvaluated in turn events"
        );
        assert!(
            ev_arr.iter().any(|e| e["type"] == "EnemyDecisionMade"),
            "expected EnemyDecisionMade in turn events"
        );

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_session_log_replay_village_dungeon_round_trip() {
        let reg = load_test_reg();
        let mut spec = CharacterCreationSpec::level1_default(&reg);
        spec.starting_weapons = vec!["arming_sword".to_string(), "hunting_bow".to_string()];

        let mut state = GameState::new_village_with_character(42, &spec, &reg)
            .expect("create village with custom loadout");

        let tmp_dir = std::env::temp_dir().join(format!(
            "openrpg_session_replay_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        let mut logger = SessionLogger::new(tmp_dir.clone(), &state, &reg);

        // 1. Movement + Dialogue with Village Quest-Giver (Reeve Aldric)
        let (quest_npc_id, quest_npc_fp) = state
            .actors
            .iter()
            .find(|a| !a.is_player && a.is_alive() && a.role == "npc_quest_giver")
            .map(|a| (a.id, a.footprint))
            .expect("village quest giver");
        walk_until(&mut logger, &mut state, &reg, |st, fp| {
            fp.edge_distance(quest_npc_fp) <= 2
                && rpg_core::fov::has_line_of_sight(&st.grid, fp, quest_npc_fp)
        });
        step_and_log(
            &mut logger,
            &mut state,
            &reg,
            PlayerAction::TalkTo {
                target_id: quest_npc_id,
            },
        );
        let active = state
            .active_dialogue
            .clone()
            .expect("dialogue with quest giver must open");
        let node = state
            .get_dialogue_def(&active.dialogue_id, &reg)
            .and_then(|d| d.find_node(&active.node_id))
            .expect("active dialogue node");
        // Choose an available choice (preferring one that closes or advances cleanly)
        let choice_id = node
            .choices
            .iter()
            .find(|c| c.condition.is_none())
            .map(|c| c.id.clone())
            .expect("unconditional dialogue choice");
        step_and_log(&mut logger, &mut state, &reg, PlayerAction::DialogueReply { choice_id });
        // Close dialogue if it transitioned to a follow-up node
        if let Some(follow) = state.active_dialogue.clone() {
            if let Some(close_id) = state
                .get_dialogue_def(&follow.dialogue_id, &reg)
                .and_then(|d| d.find_node(&follow.node_id))
                .and_then(|n| n.choices.iter().find(|c| c.next_node.is_none()).or_else(|| n.choices.last()))
                .map(|c| c.id.clone())
            {
                step_and_log(
                    &mut logger,
                    &mut state,
                    &reg,
                    PlayerAction::DialogueReply {
                        choice_id: close_id,
                    },
                );
            }
        }
        assert!(
            state.active_dialogue.is_none(),
            "dialogue should be closed before moving on"
        );

        // 2. Movement + Trade with Village Shopkeeper (Greta)
        let (shop_id, shop_fp) = state
            .actors
            .iter()
            .find(|a| !a.is_player && a.is_alive() && a.is_merchant)
            .map(|a| (a.id, a.footprint))
            .expect("village shopkeeper");
        walk_until(&mut logger, &mut state, &reg, |st, fp| {
            fp.edge_distance(shop_fp) <= 2
                && rpg_core::fov::has_line_of_sight(&st.grid, fp, shop_fp)
        });
        let player = state.player().expect("player");
        let persuasion = player.skill_value(SkillKind::Persuasion, &reg);
        let gold_before = player.gold;
        let buy_item_id = merchant_catalog_items(&state, shop_id)
            .into_iter()
            .find(|(item, _)| {
                let base = item.base_value(&reg);
                base > 0 && compute_buy_price(base, persuasion) <= gold_before
            })
            .map(|(item, _)| item.instance_id)
            .expect("at least one affordable shop item");
        step_and_log(
            &mut logger,
            &mut state,
            &reg,
            PlayerAction::BuyItem {
                merchant_id: shop_id,
                item_id: buy_item_id,
            },
        );
        assert!(
            state.player().unwrap().gold < gold_before,
            "BuyItem must spend player gold"
        );

        // 3. Stealth toggle + Overworld travel: Village -> Ashwater Bridge -> Overworld -> Ironcrown Keep
        step_and_log(&mut logger, &mut state, &reg, PlayerAction::ToggleStealth);
        assert!(state.player().unwrap().stealth_active);
        let dungeon_portal = state
            .portals
            .iter()
            .find(|p| p.target_zone == ZoneId::Dungeon)
            .expect("Keep Road Gate portal")
            .footprint();
        walk_until(&mut logger, &mut state, &reg, |st, fp| {
            st.overworld_active || fp.overlaps(dungeon_portal)
        });
        assert!(
            state.overworld_active,
            "crossing Ashwater Bridge must open Overworld Map"
        );
        step_and_log(
            &mut logger,
            &mut state,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "ironcrown_keep".to_string(),
            },
        );
        assert_eq!(
            state.zone_id,
            ZoneId::Dungeon,
            "travelling via Overworld must transition into Ironcrown Keep"
        );
        assert_dungeon_invariants(&state);
        assert_dungeon_invariants_with_registry(&state, &reg);

        // 4. Stealth movement & wait in Ironcrown Keep, then return via Overworld to Village
        step_and_log(&mut logger, &mut state, &reg, PlayerAction::Move { dx: 0, dy: -1 });
        step_and_log(&mut logger, &mut state, &reg, PlayerAction::Wait);
        step_and_log(&mut logger, &mut state, &reg, PlayerAction::ToggleStealth);
        let return_portal = state
            .portals
            .iter()
            .find(|p| p.target_zone == ZoneId::Village)
            .expect("Oakhaven Village Gate return portal")
            .footprint();
        walk_until(&mut logger, &mut state, &reg, |st, fp| {
            st.overworld_active || fp.overlaps(return_portal)
        });
        assert!(
            state.overworld_active,
            "stepping onto exterior return road must open Overworld Map"
        );
        step_and_log(
            &mut logger,
            &mut state,
            &reg,
            PlayerAction::TravelOverworld {
                destination_id: "oakhaven".to_string(),
            },
        );
        assert_eq!(
            state.zone_id,
            ZoneId::Village,
            "travelling via Overworld must transition back to Oakhaven Village"
        );

        // 5. Parse JSONL log from scratch and replay against a fresh GameState
        let latest = tmp_dir.join("latest.jsonl");
        let jsonl = fs::read_to_string(&latest).expect("read recorded JSONL");
        let _ = fs::remove_dir_all(&tmp_dir);

        let report = replay_session_jsonl(&jsonl, &reg).expect("deterministic replay must match");
        assert!(
            report.turns_replayed >= 10,
            "expected multi-turn round-trip replay, got {}",
            report.turns_replayed
        );
        assert_eq!(report.final_tick, state.world_tick);
        assert_eq!(report.final_hash, format!("{:016x}", state_hash(&state)));
        assert_eq!(
            report.zones_visited,
            vec![ZoneId::Village, ZoneId::Dungeon, ZoneId::Village]
        );

        // 6. Negative check: tampering with any logged state_hash_after must fail replay
        let tampered = jsonl.replacen(
            &format!("\"state_hash_after\":\"{}\"", report.final_hash),
            "\"state_hash_after\":\"0000000000000000\"",
            1,
        );
        assert_ne!(tampered, jsonl);
        let err = replay_session_jsonl(&tampered, &reg)
            .expect_err("tampered state_hash_after must fail replay verification");
        assert!(
            err.contains("state_hash_after mismatch"),
            "expected hash mismatch diagnostic, got: {err}"
        );
    }
}

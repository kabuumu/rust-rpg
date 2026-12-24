use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use rpg_core::{
    is_footprint_in_shadow_with_props, state_hash, AbilityAllocation, AlertState, ContentRegistry,
    DerivedAbilityStats, Disposition, GameEvent, GameState, PlayerAction, ZoneId,
};
use serde::Serialize;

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
    pos: (i32, i32),
    facing: (i32, i32),
    hp: i32,
    max_hp: i32,
    alert_state: AlertState,
    disposition: Disposition,
    action_kind: String,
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
    ability_allocation: Option<AbilityAllocation>,
    derived_stats: Option<DerivedAbilityStats>,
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
            ability_allocation: state.ability_allocation,
            derived_stats: state.ability_allocation.map(|a| a.derived_stats()),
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

#[cfg(test)]
mod tests {
    use super::*;
    use rpg_core::{step_action, AbilityAllocation};

    #[test]
    fn test_session_logger_writes_valid_jsonl_with_ai_events() {
        let data_dir = if Path::new("data").is_dir() {
            PathBuf::from("data")
        } else {
            PathBuf::from("../data")
        };
        let reg = ContentRegistry::load_from_dir(&data_dir).expect("load registry");
        let mut state = GameState::new_dungeon_with_allocation(
            42,
            AbilityAllocation::new(4, 3, 3),
            &reg,
        )
        .expect("create dungeon");

        let tmp_dir = std::env::temp_dir().join(format!(
            "openrpg_session_log_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);

        let mut logger = SessionLogger::new(tmp_dir.clone(), &state, &reg);
        let prev = state.world_tick;
        let action = PlayerAction::Wait;
        let events = step_action(&mut state, &reg, action.clone());
        logger.log_turn(prev, &action, &state, &reg, &events);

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
}

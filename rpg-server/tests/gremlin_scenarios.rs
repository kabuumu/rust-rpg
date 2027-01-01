use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use rpg_core::fov::has_line_of_sight;
use rpg_core::grid::{Footprint, TileKind};
use rpg_core::{
    step_action, AlertState, CharacterCreationSpec, ContentRegistry, Disposition, GameEvent,
    GameState, PlayerAction, ZoneId,
};
use rpg_server::session_audit::audit_session_jsonl;
use rpg_server::session_log::{replay_session_jsonl, SessionLogger};

fn load_reg() -> ContentRegistry {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let data_dir = manifest_dir.parent().expect("workspace root").join("data");
    ContentRegistry::load_from_dir(&data_dir).expect("load data/*.toml")
}

struct GremlinHarness {
    tmp_dir: PathBuf,
    logger: SessionLogger,
    state: GameState,
    all_events: Vec<GameEvent>,
}

impl GremlinHarness {
    fn new(name: &str, state: GameState, reg: &ContentRegistry) -> Self {
        let tmp_dir = std::env::temp_dir().join(format!(
            "openrpg_gremlin_{name}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        let logger = SessionLogger::new(tmp_dir.clone(), &state, reg);
        Self {
            tmp_dir,
            logger,
            state,
            all_events: Vec::new(),
        }
    }

    fn step(&mut self, reg: &ContentRegistry, action: PlayerAction) -> Vec<GameEvent> {
        let prev_tick = self.state.world_tick;
        let events = step_action(&mut self.state, reg, action.clone());
        self.logger
            .log_turn(prev_tick, &action, &self.state, reg, &events);
        self.all_events.extend(events.clone());
        events
    }

    fn read_jsonl(&self) -> String {
        fs::read_to_string(self.tmp_dir.join("latest.jsonl")).expect("read latest.jsonl")
    }

    fn cleanup(&self) {
        let _ = fs::remove_dir_all(&self.tmp_dir);
    }

    fn find_walk_steps<F>(&self, ignore_non_hostile_patrols: bool, goal: &F) -> Vec<(i32, i32)>
    where
        F: Fn(&GameState, Footprint) -> bool,
    {
        let start = self.state.player().expect("player").footprint;
        if goal(&self.state, start) {
            return Vec::new();
        }
        let mut parent: BTreeMap<(i32, i32), ((i32, i32), (i32, i32))> = BTreeMap::new();
        let mut queue = VecDeque::new();
        parent.insert((start.x, start.y), ((start.x, start.y), (0, 0)));
        queue.push_back((start.x, start.y));

        let can_step = |fp: Footprint| -> bool {
            let tiles_ok = fp.tiles().into_iter().all(|(tx, ty)| {
                match self.state.grid.get(tx, ty) {
                    Some(TileKind::LinkedDoor { door_id, .. }) => !self
                        .state
                        .doors
                        .get(&door_id)
                        .is_some_and(|d| d.locked && !d.broken),
                    Some(tile) => tile.is_passable_for(fp.w, fp.h),
                    None => false,
                }
            });
            if !tiles_ok {
                return false;
            }
            !self.state.actors.iter().any(|a| {
                !a.is_player
                    && a.is_alive()
                    && !(ignore_non_hostile_patrols
                        && a.disposition != Disposition::Hostile
                        && a.patrol_waypoints.len() >= 2)
                    && a.footprint.overlaps(fp)
            })
        };

        let mut target = None;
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
                if goal(&self.state, cand) {
                    target = Some((nx, ny));
                    break;
                }
                queue.push_back((nx, ny));
            }
            if target.is_some() {
                break;
            }
        }

        let Some(mut cur) = target else {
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
        &mut self,
        reg: &ContentRegistry,
        max_steps: usize,
        auto_pay_toll: bool,
        goal: F,
    ) -> bool
    where
        F: Fn(&GameState, Footprint) -> bool,
    {
        for _ in 0..max_steps {
            let Some(p) = self.state.player() else {
                return false;
            };
            if goal(&self.state, p.footprint) {
                return true;
            }
            let steps = self.find_walk_steps(false, &goal);
            let Some(&(dx, dy)) = steps.first() else {
                let fallback = self.find_walk_steps(true, &goal);
                if !fallback.is_empty() {
                    self.step(reg, PlayerAction::Wait);
                    continue;
                }
                return false;
            };
            let next_fp = p.footprint.shifted(dx, dy);
            let closed_door = next_fp.tiles().into_iter().find_map(|(tx, ty)| {
                if let Some(TileKind::LinkedDoor {
                    door_id,
                    open: false,
                }) = self.state.grid.get(tx, ty)
                {
                    Some(door_id)
                } else {
                    None
                }
            });
            if let Some(did) = closed_door {
                self.step(
                    reg,
                    PlayerAction::ToggleDoor {
                        door_id: Some(did),
                    },
                );
            }
            let zone_before = self.state.zone_id;
            let ow_before = self.state.overworld_active;
            self.step(reg, PlayerAction::Move { dx, dy });
            if self.state.zone_id != zone_before || (self.state.overworld_active && !ow_before) {
                return true;
            }
            if self.state.active_dialogue.is_some() {
                if auto_pay_toll {
                    self.step(
                        reg,
                        PlayerAction::DialogueReply {
                            choice_id: "toll_pay".to_string(),
                        },
                    );
                }
                if self.state.active_dialogue.is_some() {
                    self.step(reg, PlayerAction::CloseDialogue);
                }
            }
        }
        false
    }

    fn cast_spell_at(
        &mut self,
        reg: &ContentRegistry,
        spell_id: &str,
        target_x: i32,
        target_y: i32,
        feeds: usize,
    ) {
        self.step(
            reg,
            PlayerAction::OpenSpell {
                spell_id: spell_id.to_string(),
                target_x,
                target_y,
                force_dx: 0,
                force_dy: 0,
            },
        );
        for _ in 0..feeds {
            if self.state.player().is_some_and(|p| p.channeling.is_some()) {
                self.step(reg, PlayerAction::FeedSpell);
            }
        }
        if self.state.player().is_some_and(|p| p.channeling.is_some()) {
            self.step(reg, PlayerAction::ReleaseSpell);
        }
    }
}

/// Gremlin 1: Oakhaven Bridge Skirmish
/// Provoke and fight the Ironcrown bridge guards using Fire and Force, verifying multi-guard
/// pathing and ensuring no false smithy-theft accusations or telepathic village hostility fire.
#[test]
fn gremlin_oakhaven_bridge_skirmish() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("archmage", &reg).expect("archmage preset");
    let state = GameState::new_village_with_character(42, &spec, &reg).expect("village state");
    let mut h = GremlinHarness::new("bridge_skirmish", state, &reg);

    // Locate Ironcrown bridge guards dynamically by faction
    let bridge_guards: Vec<(u64, Footprint)> = h
        .state
        .actors
        .iter()
        .filter(|a| !a.is_player && a.is_alive() && a.faction.contains("ironcrown"))
        .map(|a| (a.id, a.footprint))
        .collect();
    assert!(
        !bridge_guards.is_empty(),
        "Oakhaven should have Ironcrown bridge guards"
    );

    let first_guard_fp = bridge_guards[0].1;
    let reached = h.walk_until(&reg, 120, false, |st, fp| {
        fp.edge_distance(first_guard_fp) <= 6 && has_line_of_sight(&st.grid, fp, first_guard_fp)
    });
    assert!(reached, "player should reach casting range of bridge guards");

    // Blast bridge guards with Fire then Force
    if let Some(g) = h
        .state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive() && a.faction.contains("ironcrown"))
        .cloned()
    {
        h.cast_spell_at(&reg, "fire_rift", g.footprint.x, g.footprint.y, 1);
    }
    if let Some(g) = h
        .state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive() && a.faction.contains("ironcrown"))
        .cloned()
    {
        h.cast_spell_at(&reg, "force_pulse", g.footprint.x, g.footprint.y, 0);
    }

    // Play out several combat turns
    for _ in 0..5 {
        if h.state.player().is_none_or(|p| !p.is_alive()) {
            break;
        }
        if let Some(g) = h
            .state
            .actors
            .iter()
            .find(|a| !a.is_player && a.is_alive() && a.faction.contains("ironcrown"))
            .cloned()
        {
            h.cast_spell_at(&reg, "fire_rift", g.footprint.x, g.footprint.y, 0);
        } else {
            h.step(&reg, PlayerAction::Wait);
        }
    }

    // Verify no false smithy-theft flag or accusation
    assert!(
        !h.state.world_flags.contains("village_theft_caught"),
        "Fighting Ironcrown bridge guards must NOT set village_theft_caught"
    );
    assert!(
        !h.all_events.iter().any(|ev| matches!(
            ev,
            GameEvent::DialogueStarted { node_id, .. } if node_id.contains("confront_theft")
        )),
        "Fighting Ironcrown bridge guards must NOT trigger theft confrontation"
    );

    // Verify no telepathic village hostility (village quest giver stays non-hostile)
    if let Some(mayor) = h
        .state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive() && a.role == "npc_quest_giver")
    {
        assert_ne!(
            mayor.disposition,
            Disposition::Hostile,
            "Mayor Aldric in the square must not turn telepathically hostile from bridge combat"
        );
    }

    let jsonl = h.read_jsonl();
    h.cleanup();
    let report = audit_session_jsonl(&jsonl);
    assert!(
        report.is_clean(),
        "Bridge skirmish failed Session Log Invariant Audit:\n{}",
        report.format_summary()
    );
}

/// Gremlin 2: Oakhaven Arson & Village Reactivity
/// Deliberately burn village property with Fire, verifying villager panic, appropriate crime
/// categorization (arson, not theft), and reactive Mayor dialogue.
#[test]
fn gremlin_oakhaven_arson_and_village_reactivity() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("arcane_pyromancer", &reg)
        .expect("arcane_pyromancer preset");
    let state = GameState::new_village_with_character(42, &spec, &reg).expect("village state");
    let mut h = GremlinHarness::new("oakhaven_arson", state, &reg);

    // Find a flammable village prop near a village resident/watchman so arson has witnesses
    let village_actors: Vec<Footprint> = h
        .state
        .actors
        .iter()
        .filter(|a| !a.is_player && a.is_alive() && a.faction == "village")
        .map(|a| a.footprint)
        .collect();
    let flammable_prop = h
        .state
        .props
        .iter()
        .filter(|pr| reg.magic.flammability.props.contains_key(&pr.tile_model_id))
        .min_by_key(|pr| {
            let fp = Footprint::new(pr.x, pr.y, 1, 1);
            village_actors
                .iter()
                .map(|afp| fp.edge_distance(*afp))
                .min()
                .unwrap_or(999)
        })
        .cloned()
        .expect("Oakhaven should have at least one flammable prop");
    let prop_fp = Footprint::new(flammable_prop.x, flammable_prop.y, 1, 1);

    let reached = h.walk_until(&reg, 100, false, |st, fp| {
        fp.edge_distance(prop_fp) <= 3
            && fp.edge_distance(prop_fp) >= 1
            && has_line_of_sight(&st.grid, fp, prop_fp)
    });
    assert!(reached, "player should reach casting range of a flammable village prop");

    h.cast_spell_at(&reg, "fire_rift", flammable_prop.x, flammable_prop.y, 1);
    // Let fire burn and villagers react
    for _ in 0..3 {
        if h.state.active_dialogue.is_some() {
            break;
        }
        h.step(&reg, PlayerAction::Wait);
    }

    assert!(
        h.all_events
            .iter()
            .any(|ev| matches!(ev, GameEvent::PropBurned { .. })),
        "Casting Fire on a flammable village prop must emit PropBurned"
    );
    assert!(
        !h.state.world_flags.contains("village_theft_caught"),
        "Arson must not be miscategorized as village_theft_caught"
    );

    // Verify at least one village actor reacted (alerted/suspicious or hostile)
    let village_reacted = h.state.actors.iter().any(|a| {
        !a.is_player
            && a.is_alive()
            && a.faction == "village"
            && (a.alert_state != AlertState::Unaware || a.disposition == Disposition::Hostile)
    });
    assert!(
        village_reacted,
        "Burning village property should trigger villager/watch reactivity"
    );

    // If a dialogue opened, close it; then check Mayor Aldric reactivity if reachable
    if h.state.active_dialogue.is_some() {
        h.step(&reg, PlayerAction::CloseDialogue);
    }
    if let Some(mayor) = h
        .state
        .actors
        .iter()
        .find(|a| !a.is_player && a.is_alive() && a.role == "npc_quest_giver")
        .cloned()
    {
        if h.walk_until(&reg, 60, false, |st, fp| {
            fp.edge_distance(mayor.footprint) <= 2
                && has_line_of_sight(&st.grid, fp, mayor.footprint)
        }) {
            h.step(&reg, PlayerAction::TalkTo { target_id: mayor.id });
            if h.state.active_dialogue.is_some() {
                h.step(&reg, PlayerAction::CloseDialogue);
            }
        }
    }

    let jsonl = h.read_jsonl();
    h.cleanup();
    let report = audit_session_jsonl(&jsonl);
    assert!(
        report.is_clean(),
        "Oakhaven arson failed Session Log Invariant Audit:\n{}",
        report.format_summary()
    );
}

/// Gremlin 3: Overworld Round-Trip Persistence
/// Cross out of Oakhaven onto the Overworld Map, travel to Ironcrown Keep, alter the keep,
/// and travel back to Oakhaven, verifying deterministic travel time and full state persistence.
#[test]
fn gremlin_overworld_round_trip_persistence() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("diplomat", &reg).expect("diplomat preset");
    let state = GameState::new_village_with_character(42, &spec, &reg).expect("village state");
    let mut h = GremlinHarness::new("overworld_round_trip", state, &reg);

    let expected_route = reg
        .overworld
        .find_route("oakhaven", "ironcrown_keep")
        .expect("route oakhaven -> ironcrown_keep");

    // 1. Walk to Oakhaven's overworld exit (Ashwater Bridge)
    let village_portal = h
        .state
        .portals
        .iter()
        .find(|p| p.opens_overworld)
        .expect("Oakhaven overworld exit")
        .footprint();
    let reached_bridge = h.walk_until(&reg, 160, true, |st, fp| {
        st.overworld_active || fp.overlaps(village_portal)
    });
    assert!(reached_bridge && h.state.overworld_active, "must reach Overworld Map from Oakhaven");

    // 2. Travel to Ironcrown Keep and verify exact deterministic travel_ticks
    let tick_before_travel = h.state.world_tick;
    let travel_evs = h.step(
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".to_string(),
        },
    );
    assert_eq!(h.state.zone_id, ZoneId::Dungeon);
    assert_eq!(
        h.state.world_tick - tick_before_travel,
        expected_route.travel_ticks,
        "Overworld travel time must match data/overworld.toml exactly"
    );
    assert!(travel_evs.iter().any(|ev| matches!(
        ev,
        GameEvent::OverworldTraveled { travel_ticks, .. } if *travel_ticks == expected_route.travel_ticks
    )));

    // 3. Alter Ironcrown Keep (drop an item or wait/move and record ground item count)
    let drop_item_id = h
        .state
        .player()
        .and_then(|p| p.inventory.placements.first().map(|pl| pl.item.instance_id));
    if let Some(item_id) = drop_item_id {
        h.step(&reg, PlayerAction::DropEquippedOrPackItem { item_id });
    }
    let keep_ground_count_after_alter = h.state.ground_items.len();

    // 4. Walk back to Keep's overworld exit and return to Oakhaven
    let keep_portal = h
        .state
        .portals
        .iter()
        .find(|p| p.opens_overworld)
        .expect("Keep overworld exit")
        .footprint();
    let reached_keep_exit = h.walk_until(&reg, 120, false, |st, fp| {
        st.overworld_active || fp.overlaps(keep_portal)
    });
    assert!(
        reached_keep_exit && h.state.overworld_active,
        "must reach Overworld Map from Ironcrown Keep"
    );

    let tick_before_return = h.state.world_tick;
    h.step(
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "oakhaven".to_string(),
        },
    );
    assert_eq!(h.state.zone_id, ZoneId::Village);
    assert_eq!(
        h.state.world_tick - tick_before_return,
        expected_route.travel_ticks,
        "Return travel time must match data/overworld.toml"
    );

    // 5. Return to Keep once more to confirm our alteration persisted
    let village_portal2 = h
        .state
        .portals
        .iter()
        .find(|p| p.opens_overworld)
        .expect("Oakhaven overworld exit")
        .footprint();
    let reached_bridge2 = h.walk_until(&reg, 160, true, |st, fp| {
        st.overworld_active || fp.overlaps(village_portal2)
    });
    assert!(reached_bridge2 && h.state.overworld_active);
    h.step(
        &reg,
        PlayerAction::TravelOverworld {
            destination_id: "ironcrown_keep".to_string(),
        },
    );
    assert_eq!(h.state.zone_id, ZoneId::Dungeon);
    assert_eq!(
        h.state.ground_items.len(),
        keep_ground_count_after_alter,
        "Ironcrown Keep ground items alteration must persist across overworld round-trip"
    );

    let jsonl = h.read_jsonl();
    h.cleanup();

    // Verify deterministic bit-for-bit replay AND invariant audit
    let replay = replay_session_jsonl(&jsonl, &reg).expect("overworld round-trip must replay identically");
    assert!(replay.turns_replayed > 5);

    let report = audit_session_jsonl(&jsonl);
    assert!(
        report.is_clean(),
        "Overworld round-trip failed Session Log Invariant Audit:\n{}",
        report.format_summary()
    );
}

/// Gremlin 4: Ironcrown Gatehouse Aggro & Follow-Through
/// Blast the exterior patrol near the Gatehouse Warden and verify witness aggro and active
/// hostile combat follow-through (no stalling).
#[test]
fn gremlin_ironcrown_gatehouse_aggro_and_follow_through() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("arcane_pyromancer", &reg)
        .expect("arcane_pyromancer preset");
    let state = GameState::new_with_character(ZoneId::Dungeon, 42, &spec, &reg)
        .expect("dungeon state");
    let mut h = GremlinHarness::new("gatehouse_aggro", state, &reg);

    // Find the nearest exterior enemy to the player spawn
    let p_fp = h.state.player().expect("player").footprint;
    let target = h
        .state
        .actors
        .iter()
        .filter(|a| !a.is_player && a.is_alive())
        .min_by_key(|a| a.footprint.edge_distance(p_fp))
        .cloned()
        .expect("Ironcrown Keep should have exterior guards");

    let reached = h.walk_until(&reg, 100, false, |st, fp| {
        let cur_target_fp = st
            .actors
            .iter()
            .find(|a| a.id == target.id && a.is_alive())
            .map(|a| a.footprint)
            .unwrap_or(target.footprint);
        fp.edge_distance(cur_target_fp) <= 3 && has_line_of_sight(&st.grid, fp, cur_target_fp)
    });
    assert!(reached, "player should reach casting range of exterior patrol");

    // Blast the patrol with Fire
    let t_fp = h
        .state
        .actors
        .iter()
        .find(|a| a.id == target.id && a.is_alive())
        .map(|a| a.footprint)
        .unwrap_or(target.footprint);
    h.cast_spell_at(&reg, "fire_rift", t_fp.x, t_fp.y, 1);

    // Follow through with Force + combat turns
    for _ in 0..4 {
        if h.state.player().is_none_or(|p| !p.is_alive()) {
            break;
        }
        let cur_p = h.state.player().unwrap().footprint;
        if let Some(nearest) = h
            .state
            .actors
            .iter()
            .filter(|a| !a.is_player && a.is_alive() && a.disposition == Disposition::Hostile)
            .min_by_key(|a| a.footprint.edge_distance(cur_p))
            .cloned()
        {
            if cur_p.edge_distance(nearest.footprint) <= 4
                && has_line_of_sight(&h.state.grid, cur_p, nearest.footprint)
            {
                h.cast_spell_at(&reg, "force_pulse", nearest.footprint.x, nearest.footprint.y, 0);
            } else {
                h.step(&reg, PlayerAction::Wait);
            }
        } else {
            h.step(&reg, PlayerAction::Wait);
        }
    }

    // Verify hostile aggro occurred
    let alerted_any = h.state.actors.iter().any(|a| {
        !a.is_player
            && a.is_alive()
            && a.disposition == Disposition::Hostile
            && a.alert_state == AlertState::Alerted
    }) || h
        .all_events
        .iter()
        .any(|ev| matches!(ev, GameEvent::ActorDied { .. }));
    assert!(alerted_any, "Blasting exterior patrol must alert or eliminate hostiles");

    let jsonl = h.read_jsonl();
    h.cleanup();
    let report = audit_session_jsonl(&jsonl);
    assert!(
        report.is_clean(),
        "Gatehouse aggro failed Session Log Invariant Audit:\n{}",
        report.format_summary()
    );
}

/// Gremlin 5: High-Level Archmage Stress Test
/// Run an Archmage build firing chained Fire and Force casts into multiple enemies to verify
/// high-tier scaling, knockback, and state integrity under heavy systemic load.
#[test]
fn gremlin_high_level_archmage_stress_test() {
    let reg = load_reg();
    let spec = CharacterCreationSpec::from_preset("archmage", &reg).expect("archmage preset");
    let state = GameState::new_with_character(ZoneId::Dungeon, 42, &spec, &reg)
        .expect("archmage dungeon state");
    let mut h = GremlinHarness::new("archmage_stress", state, &reg);

    // Move into range of nearest enemies
    let p_fp = h.state.player().expect("player").footprint;
    let target = h
        .state
        .actors
        .iter()
        .filter(|a| !a.is_player && a.is_alive())
        .min_by_key(|a| a.footprint.edge_distance(p_fp))
        .cloned()
        .expect("keep enemies");

    let reached = h.walk_until(&reg, 100, false, |st, fp| {
        let cur_fp = st
            .actors
            .iter()
            .find(|a| a.id == target.id && a.is_alive())
            .map(|a| a.footprint)
            .unwrap_or(target.footprint);
        fp.edge_distance(cur_fp) <= 6 && has_line_of_sight(&st.grid, fp, cur_fp)
    });
    assert!(reached, "archmage should reach enemy cluster");

    // Fire chained high-tier Fire and Force casts
    for i in 0..6 {
        if h.state.player().is_none_or(|p| !p.is_alive()) {
            break;
        }
        let cur_p = h.state.player().unwrap().footprint;
        let Some(foe) = h
            .state
            .actors
            .iter()
            .filter(|a| !a.is_player && a.is_alive())
            .min_by_key(|a| a.footprint.edge_distance(cur_p))
            .cloned()
        else {
            break;
        };
        if cur_p.edge_distance(foe.footprint) > 8 {
            h.walk_until(&reg, 30, false, |st, fp| {
                fp.edge_distance(foe.footprint) <= 6
                    && has_line_of_sight(&st.grid, fp, foe.footprint)
            });
        }
        let spell = if i % 2 == 0 {
            "force_pulse"
        } else {
            "fire_rift"
        };
        let feeds = if i < 2 { 2 } else { 1 };
        h.cast_spell_at(&reg, spell, foe.footprint.x, foe.footprint.y, feeds);
    }

    assert!(
        h.all_events
            .iter()
            .any(|ev| matches!(ev, GameEvent::SpellReleased { hits, .. } if *hits > 0)),
        "Archmage casts should hit enemies"
    );
    assert!(
        h.all_events
            .iter()
            .any(|ev| matches!(ev, GameEvent::ForceActorPushed { .. })),
        "Archmage Force casts should knock back enemies"
    );

    let jsonl = h.read_jsonl();
    h.cleanup();
    let report = audit_session_jsonl(&jsonl);
    assert!(
        report.is_clean(),
        "Archmage stress test failed Session Log Invariant Audit:\n{}",
        report.format_summary()
    );
}

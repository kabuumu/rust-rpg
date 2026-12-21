# frontier-rpg — Current Functionality & Architecture Overview

`frontier-rpg` is an emergent tactical fantasy RPG built on a unified **0.5m multi-tile grid**, a strictly headless and deterministic Rust core (`rpg-core`), fully data-driven TOML/JSON content, and a zero-dependency HTTP server (`rpg-server`) hosting an embedded HTML5 Canvas + WebGL2 3D-to-pixel-art client.

---

## 1. Project Vision & Design Pillars

- **Emergent overmap exploration** with regional biomes, roads, villages, dungeons, and fixed danger rather than mandatory global level-scaling.
- **Unified multi-tile tactical combat** on a `0.5m × 0.5m` grid where actors occupy explicit `(x, y, w, h)` footprints (`1×1` vermin, `2×2` humanoids, `3×3` beasts/driders, `4×4` brutes).
- **Single-slot composite armour & CRPG accessories:** Kingdom Come: Deliverance–style Slash/Pierce/Blunt/Shock armour math on a clean 5-zone paper doll (`Head`, `Torso`, `Hands`, `Legs`, `Feet`), 2 hand slots, and 6 anatomy-driven accessory slots (`Cloak`, `Neck`, `Belt`, `RingLeft`, `RingRight`, `Focus`).
- **Strict determinism & zero hardcoded content:** `ChaCha8Rng` stored directly in `GameState`, `BTreeMap`/`BTreeSet` iteration only, reproducible FNV-1a `state_hash()`, and all creatures, weapons, armour, accessories, materials, stances, combat rules, dialogues, quests, and 3D blueprints loaded from `data/`.

**Explicit Anti-Goals:** No survival-craft micro-meters (hunger/thirst/sleep), no vehicles or scrap-hoarding crafting loops, no sci-fi mutations, and no mandatory global level-scaling.

---

## 2. Quick Start & Controls

### Running the Game

```bash
# Default: procedural world overmap (seed 42) at http://localhost:8765
cargo run -p rpg-server

# Custom zone, seed, port, or data directory
cargo run -p rpg-server -- --zone world --seed 42 --port 8765 --data-dir data
```

**CLI Flags:**
- `--zone <world|frontier|village|keep>` (default: `world`)
- `--seed <u64>` (default: `42`)
- `--port <u16>` (default: `8765`)
- `--data-dir <path>` (default: auto-resolves `data` or `../data`)

**Key Endpoints:**
| Endpoint | Purpose |
| --- | --- |
| `GET /` | Embedded HTML5 Canvas + WebGL2 game client |
| `GET /model-lab` | Multi-angle WebGL2 creature, item, and tile/prop turntable studio |
| `GET /api/health` | Health check (`{ "ok": true }`) |
| `GET /api/state` | Full `GameView` JSON snapshot |
| `POST /api/action` | Execute a `PlayerAction`, returns `{ state, events }` |
| `POST /api/reset` | Reset the run with an optional `{ seed?: u64 }` |
| `GET /api/models` | Live-reloaded & validated creature models + armour shapes |
| `GET /api/item_models` | Live-reloaded & validated item/weapon blueprints |
| `GET /api/tile_models` | Live-reloaded & validated tile/prop blueprints |
| `GET /api/lab_gear` | Gear presets for `/model-lab` |
| `GET/POST /api/forge/*` | Runtime `asset-forge` config, compile, and GLB serving |
| `GET /sprite_baker.js`, `/swordplay_solver.js`, `/ragdoll_physics.js`, `/cannon-es.js`, `/quaternius_loader.js` | Embedded client rendering, IK, and physics modules |

### Running Tests

```bash
RUSTFLAGS="-D warnings" cargo test --workspace
```

### Controls

| Input | Action |
| --- | --- |
| `WASD` / Arrow keys / Numpad `2,4,6,8` | Move (cardinal) |
| `Q, E, X, C` / Numpad `7, 9` | Move (diagonal) |
| `.` or `Space` | Wait (hold guard / let incoming attacks trigger auto-block/parry) |
| `T` | Talk to nearby friendly NPC (`1–9` select choice, `Enter`/`Space` single choice, `Esc` close) |
| `G` or `,` | Pick up nearby ground item |
| `H` | Quick heal (use consumable from inventory) |
| `R` | Rest (safe out-of-combat recovery) or reset run when dead |
| `I` | Toggle Inventory & Paper Doll modal |
| `J` | Toggle Quest Journal modal |
| `M` | Toggle World Map modal |
| `L` | Toggle Combat Log modal |
| `Esc` | Cancel active drag or close open modal |
| `Z` | Cycle camera zoom preset |
| `V` | Toggle scale mode |
| `F` | Toggle fullscreen |
| Mouse | Click-to-move / attack / interact; drag-and-drop on `10×7` inventory grid & paper doll |

---

## 3. Workspace Architecture

| Component | Path | Responsibility |
| --- | --- | --- |
| **`rpg-core`** | `rpg-core/` | Pure headless Rust library exposing `(GameState, PlayerAction) -> Vec<GameEvent>`. Allowed deps only: `rand`, `rand_chacha`, `serde`, `toml`. Zero UI/HTTP/graphics types. Deterministic `ChaCha8Rng`, `BTreeMap`/`BTreeSet`, FNV-1a `state_hash()`. |
| **`rpg-server`** | `rpg-server/` | Embedded HTTP JSON server + self-contained HTML5 Canvas client (`client.html`), `/model-lab` (`model_lab.html`), WebGL2 pixel-art `sprite_baker.js`, procedural weapon/IK `swordplay_solver.js`, `cannon-es` `ragdoll_physics.js`, `quaternius_loader.js`, and runtime `forge_bridge.rs`. |
| **`creature-studio`** | `creature-studio/` | Standalone Rust + web studio for designing, compiling, grounding, and exporting procedural creature rigs (9 presets). |
| **`asset-forge`** | `asset-forge/` | Independent 5-crate Rust workspace (`forge-schema`, `forge-geom`, `forge-anim`, `forge-export`, `forge-cli`) compiling TOML creature & item recipes into GLB meshes at CLI or runtime. |

---

## 4. Current Gameplay & Engine Functionality

### Procedural World & Scenario Modes
Implemented in `rpg-core/src/world.rs`, `rpg-core/src/world_gen.rs`, `rpg-core/src/dungeon.rs`, and `data/worldgen.toml`:
- **`world` (default):** Deterministic `11×9` macro overmap of `48×48` tile chunks across 4 biomes (`Meadow`, `Forest`, `Hills`, `Marsh`), linked by a road network with reciprocal edge portals (`TravelToMacroCell`). Includes 3 procedural villages (`hamlet_square`, `timber_crossroads`, `frontier_post`) and 3 procedural dungeons (`watchtower_wing`, `sunken_vaults`, `warlord_stronghold`) with generated names, NPCs, loot, and quests.
- **`frontier`:** Seamless village-to-dungeon quest slice.
- **`village`:** Standalone village exploration scene.
- **`keep`:** `56×62` Ruined Watchtower, Cracked Cellar, Courtyard, and Undercroft showcase.

### Unified Multi-Tile Grid & Spatial Rules
Implemented in `rpg-core/src/grid.rs` and `rpg-core/src/fov.rs`:
- Every tile is `0.5m × 0.5m`; every actor uses `Footprint { x, y, w, h }` (`1×1` rats, `2×2` humanoids/goblins/hounds, `3×3` bears/driders, `4×4` hill ogres).
- Edge-to-edge Chebyshev distance and weapon reach.
- `Grate1x1` clearance: passable only by `1×1` actors.
- Off-axis doorway auto-nudge for `2×2` humanoids.
- Atomic `LinkedDoor` toggling with crush prevention (cannot close on overlapping actor footprints).
- Footprint-union shadowcasting FOV.
- Building interior cutaway via `building_id` and Bayer dither occlusion in the client.

### Tick-Timeline & Tactical Combat
Implemented in `rpg-core/src/game.rs`, `rpg-core/src/combat.rs`, `rpg-core/src/ai.rs`, and `data/combat.toml`:
- Continuous monotonic clock (`100 ticks = 1.00s`) with speed, encumbrance, low-stamina, and stagger scaling. Exact ties resolve deterministically via `(next_act_tick, !is_player, actor_id)`.
- **Automatic defense:** Idle, facing defenders automatically roll skill-scaled block and parry (`roll_defense_for_attack`); moving or acting leaves defenders open.
- **Parry & interrupt:** Parried attackers are staggered (`parry_stagger_ticks = 68`) and open for normal counter-attacks. Attacking a defender mid-swing can interrupt/flinch them (`roll_interrupt`, `interrupt_flinch_ticks = 32`) scaled by skill, damage/HP ratio, and weapon stagger power.
- **Ranged combat:** Bow and arrow support (`hunting_bow` + stackable `iron_arrows` in `data/ammo.toml`); ranged attacks can only be blocked with a shield and cannot be parried.
- **Telegraphed sweeps:** Large brutes wind up multi-tile `TelegraphedAttack` zones executed at `executes_at_tick`, hitting overlapping actors or missing completely if the target steps out.
- **Statuses & corpses:** Bleed, stagger decay, and stamina regeneration evaluate per `100` elapsed ticks. Slain actors leave persistent corpses with impact-force-scaled `DeathInfo` driving ragdoll physics.
- **Multi-tile AI:** Grate-flanking vermin, tactical soldiers, telegraphed brutes, and friendly village NPCs.

### Equipment, Composite Armour, Accessories & Inventory
Implemented in `rpg-core/src/equipment.rs` and `rpg-core/src/items.rs`:
- **5 single-slot body zones:** `Head`, `Torso`, `Hands`, `Legs`, `Feet` (no layer stacking; swapping returns displaced gear to inventory).
- **Composite armour math:** Effective resistance combines base stat, material multiplier, durability factor, and global accessory ward. Handles Slash deflection, Pierce gap-finding (`coverage`), and Blunt shock transmission (`blunt_transmission`, rigid plate vs. cushioning padded gear), plus durability wear.
- **2 hand slots:** `MainHand` and `OffHand` (two-handed weapons enforce empty off-hand).
- **6 anatomy-driven accessory slots:** `Cloak`, `Neck`, `Belt`, `RingLeft`, `RingRight`, `Focus`. Availability is validated against creature bone-derived `available_sockets` (for example, the `spider_centaur_knight` omits human `Legs`, `Feet`, and `Belt`).
- **Spatial inventory:** `10×7` Diablo-style grid with drag-and-drop placement, pickup, equip, unequip, and drop with strict item conservation.
- **Consumables & recovery:** `linen_bandage` and `apothecary_tonic` (`UseItem`), plus safe out-of-combat `Rest`.

### Dialogue & Quest System
Implemented in `rpg-core/src/dialogue.rs`, `data/dialogues.toml`, `data/quests.toml`, and `data/worldgen.toml`:
- Branching conditional dialogue trees with conditions and effects (`TalkTo`, `DialogueReply`, `CloseDialogue`).
- Overhead NPC quest markers (`!` available / `?` active or turn-in) and Quest Journal modal.
- Three procedural quest templates: `FetchRelic`, `DeliverParcel`, and `ClearBoss`.

### Procedural Graphics & Physics Pipeline
- Pure-data JSON 3D blueprint schema (`rpg-core/src/model_schema.rs`) validated at server startup and in tests.
- Zero hardcoded creature, weapon, or prop IDs in `sprite_baker.js`.
- Real-time WebGL2 pixel-art sprite baking, procedural weapon/IK alignment (`swordplay_solver.js`), `cannon-es` ragdoll death physics (`ragdoll_physics.js`), Quaternius static glTF village scenery (`quaternius_loader.js`), and the `/model-lab` turntable studio.

---

## 5. Data-Driven Content Inventory

| File / Directory | Count | Details |
| --- | --- | --- |
| `data/creatures.toml` | 14 | Player, enemies, bosses, and 3 village NPCs |
| `data/weapons.toml` | 12 | `slash_1h`, `thrust_1h`, `bludgeon_1h`, `bludgeon_2h`, `bow_2h` |
| `data/ammo.toml` | 1 | `iron_arrows` (Bodkin Arrows) |
| `data/armour.toml` | 15 | Across 5 single-slot body zones |
| `data/accessories.toml` | 12 | Across 6 accessory slots |
| `data/materials.toml` | 9 | `linen`, `wool`, `leather`, `bone_hide`, `oak_wood`, `bronze`, `iron`, `steel`, `silver` |
| `data/consumables.toml` | 2 | `linen_bandage`, `apothecary_tonic` |
| `data/stances.toml` | 5 | `balanced`, `shield_wall`, `overhead_heavy`, `gap_seeker`, `sweeping_arc` |
| `data/combat.toml` | 1 | Block, parry, and interrupt tuning rules |
| `data/dialogues.toml` | 3 | 3 dialogues, 15 nodes, 26 choices |
| `data/quests.toml` | 1 | Static Frontier quest definition |
| `data/worldgen.toml` | 9 | 3 village styles, 3 dungeon styles, 3 quest templates + naming pools |
| `data/models/*.json` | 9 | Creature 3D JSON blueprints |
| `data/armour_shapes/*.json` | 16 | Armour 3D shape blueprints |
| `data/item_models/*.json` | 31 | Weapon, ammo, armour, accessory, and prop item blueprints |
| `data/tile_models/*.json` | 28 | Tile and environment prop blueprints |

---

## 6. Verification & Test Coverage

All **77 tests** pass under `RUSTFLAGS="-D warnings" cargo test --workspace`:

- **`rpg-core` (55 tests):**
  - 12 unit tests (`model_schema`) covering blueprint validation, mirror expansion, IK/joint contracts, and item anchors.
  - 32 `phase1_gate` tests covering TOML loading, deterministic replay, composite armour, gap-seeker, blunt shock, accessories, anatomy enforcement, multi-tile grates, doorway auto-nudge, linked doors, telegraphed sweeps, tick-timeline combat, block/parry/interrupt, ranged bow & arrow combat, spatial inventory, consumables, rest, corpses, and FOV.
  - 4 `world_system` tests covering multi-seed determinism, macro/micro alignment & portal reciprocity, spatial reachability, and procedural quest completion.
  - 4 `village_step_a` tests and 3 `frontier_quest` tests.
- **`rpg-server` (14 tests):**
  - 11 unit tests covering blueprint cross-validation, `GameView` serialization, village meshes, `forge_bridge`, lab gear presets, and visual guard/corpse snapshots.
  - 3 integration tests: `rpg_core_source_hygiene`, `sprite_baker_has_no_hardcoded_content_ids`, and `js_rig_math_suite_passes` (`ik_pipeline.test.cjs`, `ragdoll_physics.test.cjs`, `swordplay_solver.test.cjs`).
- **`creature-studio` (4 tests):** Preset compilation/export, dynamic hybrid creature, bind-pose clearance, and invalid spec rejection.
- **`asset-forge` / `forge-export` (4 tests):** Starter creature & item invariants, procedural zero-hardcoding check, and synthetic multi-chain rig test.

---

## 7. Current Gaps & Roadmap

- **Phase 2 Magic Casting:** Extension hooks (`PowerSource`, `ItemMagicHook`, `ActorMagicState`, `Focus` slot, `arcane_interference`) are typed in `rpg-core`, but active spellcasting actions and effects are not yet implemented.
- **Save/Load Persistence:** Runs are fully deterministic by seed, but disk save/load snapshots are not yet implemented.
- **Deep Faction & Multi-Resolution Quests (Phase 4):** Procedural quests and NPC dialogues are playable; dynamic faction reputation, NPC agendas, and stealth/social quest branches remain future work.
- **Audio:** No sound effects or music yet.
- **Doc Drift Note:** `DESIGN.md` reflects the earlier Phase 1 specification; use this `OVERVIEW.md` for the current state of the repository.

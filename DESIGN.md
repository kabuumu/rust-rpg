# DESIGN.md — `frontier-rpg` Architecture & Phase 1 Specification

## 1. Core Vision & Explicit Anti-Goals

`frontier-rpg` is an emergent fantasy tactical RPG built around:
1. **Cataclysm-style overmap exploration** with fixed regional danger bands (no mandatory global level-scaling).
2. **Tactile turn-based combat** on a unified **0.5m multi-tile grid** (`1×1` vermin, `2×2` humanoids, `3×3`–`6×6` monsters).
3. **Rewarding looting & equipment depth** combining **Kingdom Come: Deliverance–style composite armour mathematics** on a clean **Diablo / Arcanum / Baldur's Gate equipment model** (5 single-slot body zones + 2 hand slots + 6 CRPG accessory slots) with **Morrowind-depth weaponry & combat stances** (Slash/Pierce/Blunt, reach, gap-finding, stagger, sweeping arcs).

**Explicit Anti-Goals:**
- No survival-craft bloat (hunger/thirst/sleep micro-meters or base-building).
- No vehicles or scrap-hoarding crafting loops.
- No sci-fi mutations.
- No mandatory global level-scaling (danger is anchored to regions and factions).

---

## 2. Four-Phase Architecture Roadmap

### Phase 1: Playable Tactical Vertical Slice (Current)
- Pure headless `rpg-core` with `0.5m` `TileGrid`, general `Footprint { x, y, w, h }`, footprint-union shadowcasting FOV, action-energy AP turn loop, KCD-style composite armour on 5 single-slot body zones + 6 data-driven accessory slots, Morrowind-style weapons & stances, multi-tile AI (`VerminFlanker`, `TacticalSoldier`, `TelegraphedBrute`), deterministic `ChaCha8Rng` + canonical FNV-1a `state_hash()`.
- Data-driven `data/*.toml` (`materials`, `armour`, `weapons`, `stances`, `creatures`).
- `rpg-server` HTTP JSON API + self-contained HTML5 Canvas tactical client.
- Scenario: **Ruined Watchtower + Courtyard + Cellar Breach** (`44×30` tiles).

### Phase 2: Procedural Magic via Power-Source Contracts
- Four distinct power sources typed via `PowerSource` in `rpg-core/src/items.rs`:
  - `Divine`: Oaths, vows, and conditional blessings/penances.
  - `Demonic`: Pacts, blood/stamina costs, and escalating corruption.
  - `Arcane`: Resonance casting directly penalized by `Equipment::arcane_interference()` (computed from worn metal/dense armour and accessory modifiers).
  - `Nature`: Terrain-binding spells interacting with `TileKind` (rubble, water, stone, open sky).
- Extension hooks already typed in `rpg-core`: `PowerSource`, `ItemMagicHook`, `ActorMagicState`, and `AccessorySlot::Focus` (accessory `magic_hook`).

### Phase 3: Cataclysm-Style Regional Overmap
- Fixed regional danger bands (`RegionMeta { region_id, danger_band, world_x, world_y }`) stored in `GameState`.
- Seamless drop-in from overmap tiles to `0.5m` local tactical maps with persistent world state and regional encounter tables.

### Phase 4: 90s/2000s CRPG Procedural Quests & Believable NPCs
- Named factions (`FactionStanding`), NPC agendas, secrets, and multi-resolution quests (combat, stealth/noise, social leverage, oath fulfillment) hooked via `Actor::faction` and `RegionMeta`.

---

## 3. Phase 1 Technical Specification

### 3.1 Multi-Tile Footprint & Distance Math
- Every actor occupies `Footprint { x, y, w, h }` covering `[x, x+w) × [y, y+h)`.
- **Edge-to-Edge Chebyshev Distance** between `A` and `B`:
  - `dx = max(0, max(A.x - (B.x + B.w - 1), B.x - (A.x + A.w - 1)))`
  - `dy = max(0, max(A.y - (B.y + B.h - 1), B.y - (A.y + A.h - 1)))`
  - `distance = max(dx, dy)`
  - Adjacent actors have `distance == 1`; overlapping footprints have `distance == 0`.
- **Tile Passability:**
  - `Floor`, `Rubble`: passable for any `(w, h)`.
  - `Wall`, `Pillar`: impassable for all.
  - `Grate1x1`: passable **only** if `w <= 1 && h <= 1`.
  - `LinkedDoor { door_id, open }`: passable iff `open == true`. Toggling a `door_id` opens/closes all tiles sharing that `door_id` atomically; closing fails if any living actor footprint overlaps any tile of that door.

### 3.2 Doorway Auto-Nudge
When a multi-tile actor (`w > 1 || h > 1`) attempts a cardinal move `(dx, dy)` and is blocked by terrain on its direct destination while at least one tile of its leading edge is open:
- Check perpendicular shifts `perp` in `[-1, +1]`:
  - If both the intermediate slide `(x + perp_x, y + perp_y)` AND the diagonal step `(x + dx + perp_x, y + dy + perp_y)` are terrain-passable and free of other actors, smoothly nudge the actor to `(x + dx + perp_x, y + dy + perp_y)`.

### 3.3 Single-Slot Composite Armour & Combat Resolution
**Equipment model (at a glance, Diablo / Arcanum / Baldur's Gate style):**
- **5 body zones — `Head`, `Torso`, `Hands`, `Legs`, `Feet` — each holds at most 1 armour item.** Equipping a new piece swaps directly with the old one (displaced gear returns to the pack). There is no layer stacking and no layer-peeling UI: everything equipped is visible at once.
- `Torso` items are complete composite upper-body pieces: their JSON armour shapes carry `sleeve` parts mounted on the upper-arm bones (bones tagged `armour_zone: "Torso"` + `armour_attach: "sleeve"`), so a `Steel Cuirass` renders with plated pauldrons/arming sleeves. There is no separate `Arms` zone.
- **2 hand slots:** `MainHand` and `OffHand` (two-handers occupy `MainHand` and clear `OffHand`).
- **6 accessory slots:** `Cloak`, `Neck`, `Belt` (`2×1`), `RingLeft`, `RingRight` (a ring fits either), `Focus` (see §3.3.1).
- Every `ArmourDef` keeps the full KCD-inspired composite profile: `base_slash_res`, `base_pierce_res`, `base_blunt_res`, `coverage` (Gap-Seeker), `blunt_transmission`, `speed_penalty`, `base_noise`, `stamina_penalty`, `equip_ticks`, plus `armour_class` (`padded | leather | mail | plate`) for tooltips, combat-log clarity, and armour-shape lookup.

**Combat resolution:**
1. **Hit Zone Selection:** Weighted across `[Head, Torso, Hands, Legs, Feet]`, biased by active stance `preferred_zones` or `target_weakest_zone`.
2. **Shield / Weapon Block:** Off-hand shield (or parrying weapon) + stance `block_bonus` (halved if `stagger_turns > 0`).
3. **Single-Piece Resolution** at the hit zone (Effective resistance = `(base_res * material_mult * durability_factor) + accessory global ward`):
   - **Slash:** Subtracted by `r_slash`.
   - **Pierce:** Rolls against `effective_coverage = (coverage - stance_gap_find - weapon_gap_find).clamp(0.10, 1.0)`. If bypassed, the piece is skipped (`gap_bypassed = true`) and only the accessory ward applies.
   - **Blunt & Shock:** `blunt_transmission == 0` pieces (padding/cushioning) absorb direct blunt up to `r_blunt * 1.4`. Rigid pieces (`blunt_transmission > 0`, e.g. plate) absorb only `r_blunt * 0.45` directly and convert the rest into **blunt shock** (`rem_blunt * blunt_transmission`) that reaches the flesh, so maces and warhammers still punish steel while padded gear cushions.
   - Absorbed damage wears the piece's durability.
   - **Accessory defences:** `bleed_resist_pct` reduces bleed infliction chance/duration and `stagger_resist_pct` reduces stagger chance.
4. **Telegraphed Brute Sweeps:** `4×4` Hill Ogre winds up a visible multi-tile smash zone (`TelegraphedAttack`) scheduled at `executes_at_tick = world_tick + windup_ticks`, hitting every overlapping actor when `world_tick` reaches `executes_at_tick` (or missing completely if the player steps out).

### 3.3.1 Data-Driven CRPG Accessory System (`data/accessories.toml`)
Accessories are `AccessoryDef`s loaded by `ContentRegistry` (`ItemKind::Accessory`). `slot_kind` is one of `Cloak | Neck | Belt | Ring | Focus` and maps onto 6 sockets (`Cloak`, `Neck`, `Belt`, `RingLeft`, `RingRight`, `Focus`); `Ring` items may occupy either ring socket (right-click quick-equip smart-fills the empty one). Sockets are anatomy-driven through `available_sockets` (`Belt` requires a legged torso; e.g. `spider_centaur_knight` exposes `Head`, `Torso`, `Hands`, `MainHand`, `OffHand`, `Cloak`, `Neck`, `RingLeft`, `RingRight`, `Focus` but rejects human `Legs`/`Feet`/`Belt`).
Every modifier defaults to `0` so new trinkets need zero Rust changes:
`max_hp_bonus`, `max_stamina_bonus`, `speed_bonus` (adds to `effective_speed`, offsetting encumbrance), `slash_res`/`pierce_res`/`blunt_res` (global ward across all zones), `bleed_resist_pct`, `stagger_resist_pct`, `consumable_tick_reduction` (shortens `UseItem` ticks), `arcane_interference` (may be negative), `light_radius_bonus` (added to the player's torchlight pool in `ActorView.light_radius`), `noise_delta`, plus `grid_w`, `grid_h`, `weight_kg`, `equip_ticks`, `material_id`, `silhouette`, and an optional Phase 2 `magic_hook`.
Aggregates (`Equipment::accessory_totals`) feed `Actor::effective_speed`, derived `max_hp`/`max_stamina` (`base_max_* + bonus`), combat resolution, consumable use time, noise, arcane interference, and light radius; unequipping reverts them exactly.
Starter roster: Cloak `traveler_cloak`, `heraldic_mantle`; Belt (`2×1`) `apothecary_belt`, `iron_girdle`; Neck `silver_ward_amulet`, `bone_talisman`; Ring `iron_signet_ring`, `quicksilver_band`, `bloodstone_ring`; Focus `oath_reliquary`, `brass_lantern_charm`.

### 3.4 Continuous Tick-Timeline Initiative (`100 ticks = 1.00s`)
- **Global Monotonic Clock:** `GameState::world_tick: u64` advances in exact discrete-event steps (`100 ticks = 1.00s`).
- **Per-Actor Timeline:** Every `Actor` tracks `next_act_tick: u64` and `last_status_tick: u64`. Exact tick ties resolve deterministically via `(next_act_tick, !is_player, actor_id)` so the player wins exact ties.
- **Effective Speed & Action Duration:**
  - `effective_speed = clamp(base_speed - armour_speed_penalty - low_stamina_penalty - stagger_speed_penalty, 25, 250)`
  - `actual_ticks = max(10, round(base_action_ticks * stance_mult * 100.0 / effective_speed))`
- **Continuous Status Effects:** `Bleed`, `Stamina` regeneration, and `Stagger` decay are evaluated strictly per `100` elapsed `world_tick`s since `last_status_tick`, ensuring fast vermin and slow brutes bleed at identical real-time rates.
- **Telemetry:** `GameView` exposes `world_tick`, `world_time_secs`, `last_action_ticks`, and `initiative_queue`; every `ActorView` carries its active deterministic action span (`action_start_tick`, `action_end_tick`, `action_kind`, `action_from`, `action_target`); and `GameEvent::Moved` / `GameEvent::AttackResolved` carry `duration_ticks` and `impact_tick` (`42%` of attack duration).

### 3.5 Ruined Watchtower + Courtyard + Cellar Breach + Undercroft (`56×62`)
- **Guardroom / Entry Hall:** Player `2×2` start at `(6, 22)`, Weapon Rack (`Halberd`, `Longbow`, `Winged Spear`) & Armour Chest.
- **Cracked Cellar:** Separated by wall at `y = 15` with `1`-tile `Grate1x1` openings and 2-tile `LinkedDoor` #1; `1×1` Plague Rats flank through the grates.
- **Watchtower Barracks:** 2-tile `LinkedDoor` #2, `2×2` Bandit Skirmishers & Armoured Bandit Captain.
- **Outer Courtyard / Breach:** 2-tile `LinkedDoor` #3 (impassable to `4×4`), `4×4` Ironclad Hill Ogre boss, and Vaulted Loot Chest.
- **Undercroft Breach / Menagerie Hall:** Connected via 2-tile `LinkedDoor` #4 at `(6..=7, 31)` (south of Guardroom) and `LinkedDoor` #5 at `(24..=25, 43)` (south of Barracks), housing a `2×2` Goblin Skirmisher, `2×2` War Hound, `3×3` Grizzly Bear, and `3×3` Plate-Armoured Spider-Centaur Knight wielding a Spear & Shield.

### 3.6 HTTP JSON API (`rpg-server`)
- `GET /` — Self-contained HTML5 Canvas RPG client.
- `GET /model-lab` — Multi-angle WebGL2 pixel-art creature, item, and environment/prop showcase & turntable studio.
- `GET /sprite_baker.js` — Embedded zero-dependency WebGL2 3D-to-pixel-art sprite baker & generic JSON model interpreter.
- `GET /api/models` — Live-reloaded & schema-validated JSON 3D creature blueprints from `data/models/*.json` and armour shapes from `data/armour_shapes/*.json`, grouped by `showcase_group`.
- `GET /api/item_models` — Live-reloaded & schema-validated single-source JSON item blueprints from `data/item_models/*.json`.
- `GET /api/tile_models` — Live-reloaded & schema-validated JSON tile/prop blueprints from `data/tile_models/*.json` plus `data/tiles.toml` theme mapping.
- `GET /api/state` — Full `GameView` JSON snapshot (including `model_id`, `model_scale`, `palette_overrides`, `light_level`, `anim_state`, equipped visual pieces, and themed prop placements).
- `POST /api/action` — Executes `PlayerAction` JSON, returns `{ state, events }`.
- `POST /api/reset` — Starts a new run with `{ seed?: u64 }`.
- `GET /api/health` — `{ "ok": true }`.

### 3.7 Unified Procedural JSON Graphics Pipeline & Pixel-Art Engine
- **Pure-Data Blueprints Across All 3D Assets (`rpg-core/src/model_schema.rs`):**
  - Every 3D visual asset—creatures (`data/models/*.json`), armour (`data/armour_shapes/*.json`), items/weapons (`data/item_models/*.json`), and dungeon tiles/props (`data/tile_models/*.json`)—uses the same declarative primitive (`frustum`, `ellipsoid`, `cone`, `chain`, `mirror_x`), bone, and pose schema with zero hardcoded JS mesh builders:
    - **Metadata:** `id`, `name`, `footprint: [w, h]`, `scale` (world-unit multiplier on `0.5m` tiles), optional `showcase_group` (`"core" | "abominations" | "tiles" | "weird_props"`) and `showcase_order`.
    - **Semantic Materials (`materials`):** `{ rgb: [r, g, b], metalness, roughness, emissive: 0.0..=1.0, flicker: 0.0..=1.0, pulse_hz: f32 }`. Materials with `emissive >= 0.5` bypass shadow darkening (`SURF_EMISSIVE`) and modulate brightness with `flicker`/`pulse_hz`.
    - **Hierarchical Bones (`bones`):** `id`, `parent` (`null` for root), `offset`, `rot_deg`, optional `mirror_x: true` (expands `_l` into mirrored `_r`), optional `oscillate: { axis, amp, hz, phase }` for cyclic bone motion (`x|y|z|rx|ry|rz|scale_y|scale`), optional `armour_zone` (`Head | Torso | Hands | Legs | Feet`) + optional `armour_attach` (`primary` default, or `sleeve` for upper-arm bones that carry the `Torso` item's sleeve/pauldron parts) + `armour_bounds` + `armour_offset`, optional `socket` (`MainHand | OffHand | Cloak`) + `socket_offset` + `socket_rot_deg` + `mirror_socket`.
    - **Joint constraints (`joint`, optional per bone):** `{ "type": "fixed" }` is the default and locks the local animation delta; `{ "type": "hinge", "axis": [x,y,z], "min_deg": min, "max_deg": max }` projects rotation onto a finite non-zero local unit axis and clamps its angle; `{ "type": "ball", "swing_x": [min,max], "swing_z": [min,max], "twist_y": [min,max] }` clamps each local rotational degree of freedom in degrees. Hinge bounds and each ball interval are finite and ordered. Joint limits describe allowed animation deltas; the authored rest `rot_deg` remains the bind pose.
    - **Declarative 2-bone IK (`ik_chains`, optional blueprint list):** Each `{ "id", "role", "side", "root", "mid", "tip", "pole_hint", "phase", "stride_scale", "lift_scale", "socket_role" }` chain identifies a root/mid/tip path, with `mid.parent == root` and `tip.parent == mid`. `role` is `leg`, `arm`, or `limb`; `side` is an optional `left`, `right`, or `center` gait/guard hint. Root must be rotatable, the mid is expected to carry a hinge, and the non-zero `pole_hint` selects the bend plane. `phase` defaults to `0` and is a finite gait-cycle offset in `[0,1)`; stride/lift scales default to `1`; `socket_role` optionally links an arm chain to `MainHand` or `OffHand`. Chain solving uses segment lengths from the declared pivot-to-child offsets and clamps unreachable targets before solving.
    - **Standard hand socket basis:** Main- and off-hand sockets are authored at the palm centre. Local `+Y` follows the held weapon blade/haft axis out through the thumb side, `+Z` points in the forward reach direction, and `+X` points outward laterally. Mirrored sockets retain this semantic basis; any item-specific alignment belongs in its grip rotation, not in creature-specific solver branches.
    - **Bone-Derived Creature Anatomy:** `ContentRegistry` parses `data/models/*.json` via a deterministic pure-Rust JSON deserializer (`model_schema::from_json_str`) and resolves each creature's default `available_zones` and `available_sockets` directly from its model's bone `armour_zone` / `socket` declarations (retiring legacy `BodyPlanDef` / `BodyPosture`), while still honoring explicit `creatures.toml` overrides when present.
    - **Partial-Zone Armour & Weapons:** Any creature blueprint opts into only the `armour_zone`s its anatomy supports (e.g. Spider-Centaur and Serpent-Kin expose `Head`, `Torso`, `Hands` and omit `Legs`/`Feet` so lower-body armour never floats).
    - **JSON Armour Shape Blueprints (`data/armour_shapes/*.json`):** Each `(zone, armour_class, silhouette)` resolves to a data-driven `ArmourShapeBlueprint` composed of normalized unit-bounds (`[-0.5..+0.5]`) `frustum`, `ellipsoid`, `cone`, and `chain` parts with semantic `material_role` (`primary | trim | accent | highlight`) and `mirror_on_right_bone` symmetry, with an optional per-part `attach` (`primary | sleeve`), scaled by target bone `armour_bounds` + `CLASS_INFLATION` per `armour_class`.
    - **Single-Source Item Blueprints (`data/item_models/*.json`):** Each `ItemModelBlueprint` defines `id`, `name`, `scale`, `rot_deg`, mounting metadata (`grip_anchor` defaulting to `[0,0,0]`, required `tip_anchor`, optional `mount_socket` (default `MainHand`), optional `offhand_grip_anchor` / `secondary_grip_anchor`, optional `bowstring`, `grip_offset`, `grip_rot_deg`, `hand_scale`, `ground_rot_deg`, `ground_scale`), optional `light_emitter`, semantic `materials`, and `parts`. Equipped mounting composes anchor-first: `M_weapon = M_socket_world * T(grip_offset) * R(grip_rot_deg) * S(hand_scale) * T(-grip_anchor)`, so the declared handle/haft fist point stays at the palm while rotating and scaling. An empty off hand (or, for `mount_socket: "OffHand"` items, the main hand) with a suitable arm chain targets the transformed secondary anchor; an occupied off-hand slot keeps its own item/socket mount. Anchors are finite local-space points and affect world/paperdoll mounting only—not fitted `[I]GEAR` icons. `sprite_baker.js` renders **all three contexts**—inventory icons (`ItemIconBaker`), 3D ground loot props, and equipped weapons/shields—from the exact same JSON blueprint tinted by the item's TOML material (`color_rgb`, `trim_rgb`, `metalness`, `roughness`).
    - **Declarative Environment & Prop Blueprints (`data/tile_models/*.json` & `data/tiles.toml`):** `data/tiles.toml` (`TileThemeDef`) maps logical tile & decal archetypes (`Floor`, `Wall`, `Pillar`, `Grate1x1`, `LinkedDoor`, `Brazier`, `Rubble`, `Blood`, `Scorch`) to `tile_model_id`s and optional palette overrides, plus decorative dungeon prop placements (`crystal_obelisk`, `eldritch_spire`, `bone_altar`). `TileModelBlueprint` supports `surface_class` (`"env" | "prop"`), `shade_variation` (per-tile deterministic shade + wall-neighbor AO), `cull_adjacent_same_state` (zero Z-fighting continuous walls + automatic south-wall cutaway), `states` (`"full"`/`"cutaway"`, `"closed"`/`"open"` symmetrical double-door leaf poses rotating `±105°` on explicit vertical `hinge` joints), and `light_emitter`.
    - **Universal Dynamic RGB `light_emitter`:** `{ radius, rgb, offset, flicker, pulse_hz }` declared on any tile, prop, creature, or item blueprint is collected dynamically into the WebGL2 8-slot point-light array (`uLightPosRad[8]`, `uLightColor[8]`) alongside the player's lantern, casting stepped 5-ring Diablo light in each emitter's own `rgb` colour.
    - **Faceted Low-Poly Parts (`parts`):** `frustum` (4/6-sided tapered prism), `ellipsoid` (faceted 4..12-seg sphere/egg), `cone` (4/6-sided tapered pyramid), and `chain` (multi-segment curved tapered strip for tails/spines/spires), with optional `mirror_x: true` and `top_material`.
    - **Declarative Poses (`poses` & `pose_overrides`):** `idle`, `walk_a`, `walk_b`, `windup`, `attack`, `stagger`, `dead`, plus KCD combat stance overrides (`brace_guard`, `overhead`, `thrust`, `sweep`).
  - **Deterministic Validation & Creature Wiring:** `rpg-core` validates acyclic bone graphs, parent/material references, positive dimensions, and required poses with zero extra crate dependencies (`rand`, `rand_chacha`, `serde`, `toml` only). `data/creatures.toml` references `model_id`, `model_scale`, and `palette_overrides`.
- **Generic JS Rig Interpreter (`sprite_baker.js`):**
  - Expands `mirror_x` bones/parts and IK metadata, evaluates topological transforms + `oscillate` cycles, clamps every animated bone through its declarative fixed/hinge/ball constraint, and solves declared two-bone chains analytically with the law of cosines. Procedural idle guard, gait, and attack targets are generated from each chain's role, phase, scales, side, and socket role—not bone names or creature IDs. It tessellates flat-shaded primitives and wraps single-slot armour + matching sockets onto any compatible blueprint.
  - **Tick-Synchronized Procedural Animations & Freeze-on-Player-Turn:** During player actions, the client scrubs `displayTick` proportionally to real elapsed ticks (`prev_world_tick -> world_tick`), using topology-driven procedural kinematics (`analyzeRig` on bone chains, sockets, wings, legs, and tails—zero creature-ID branches) to blend JSON bone poses (`stance_idle -> windup -> contact lunge -> follow-through -> recovery`) and render 3D weapon swing arcs + contact bursts, revealing damage/flinch/death right at `impact_tick` (`42%`). The moment `displayTick` reaches `state.world_tick` (player can act), time freezes: all enemies freeze in their exact mid-animation pose and mid-tile position until the player chooses their next action.
- **2-Pass WebGL2 `RGBA8` MRT Orthographic Texel-Snapped Pipeline (`sprite_baker.js`):**
  - **Pass 1 (Low-Res Orthographic G-Buffer, `NEAREST`):** View-space texel-grid snapping (`texelWorldSize = orthoHeight / internalRes`), flat-shaded per-face normals, Attachment 0 (`albedo.rgb + metalness.a`), Attachment 1 (`packed_view_normal.rgb + linear_ortho_depth.a`).
  - **Pass 2 (Pixel-Art Post-Process):** 4-band posterized toon shading with hue-shifted colour ramps, 4×4 Bayer dither on mid-metallic mail, quantized metallic specular, 1px foreground-only light-aware depth outlines, depth-masked directional convex normal bevel highlights (`normalEdgeBias`), and quantized grounded contact shadows.
  - **Unified Restricted-Resolution 3D Scene Renderer (`SceneRenderer`):** Both the JSON-driven 3D dungeon architecture (flagstones, masonry walls with automatic south-wall cutaway, stone pillars, iron grates, swinging symmetrical hinged double doors (`~0.35s` eased leaf swing between `closed`/`open` poses), torch braziers, rubble, decals, floor loot props, decorative props, and telegraphed danger overlays) AND all JSON-driven 3D characters render together into a single shared fixed-aspect `428×240` (16:9 widescreen SNES) WebGL2 `RGBA8` MRT framebuffer (`430×242` with 1px texel-snap guard band) with true hardware depth occlusion, 5-ring dithered Diablo RGB point lighting, soft-knee actor highlight compression, and `explored` fog-of-war dimming.
  - **`/model-lab` Verification Workflow:** Dedicated WebGL2 studio route rendering **Core Lineup**, **Abominations Lineup**, **Items (Gallery)**, **Env & Props** (standard tiles + `crystal_obelisk`, `eldritch_spire`, `bone_altar` with live animated lighting and `Door: Closed/Open` + `Wall: Full/Cutaway` toggles), and **4-Angle Turntable Sheet** with interactive Pose, frame-by-frame Animation Stepper (`F0..F7` + Play/Pause), and KCD Armour toggles (`window.__MODEL_LAB_STATUS`), paired with an iterative Vision Critic inspection loop.
  - **Fixed `428×240` Full-Screen Integer-Scaled Presentation:** The entire game (3D WebGL2 world, stacked `428×240` 2D pixel-HUD canvas with `4×6` bitmap pixel font, compact top/bottom HUD bars, toggleable `[I]` KCD Paper Doll modal with native `80×80` rotatable portrait, and `[L]` Combat Chronicle modal) renders inside a single centered `.retro-stage` container integer-scaled (`scale = max(1, floor(min(innerWidth / 428, innerHeight / 240)))`) with `image-rendering: pixelated`.
  - **2:1 Pixel-Art Isometric Camera (`30°` pitch, `-45°` yaw) & Texel-Grid Snapping:** `WASD` + `Q/E/X/C` support 8-way movement; rotated view-space translation snaps to `texelWorldSize` during Pass 1/2 while the fractional remainder drives sub-texel pan compensation during display blitting.
  - **Automatic South & East Foreground Wall Cutaway:** Any `Wall` tile with a visible/explored non-wall tile within `1..2` tiles to its North, West, or North-West automatically lowers to cutaway height (`0.36`) with a dark cap so foreground walls never obscure actors or doorways in isometric view.
  - **Exact Isometric Ray-to-Floor-Plane (`y = 0`) Virtual Mouse Picking (`pickTileVirtual`):** Virtual coordinates `(vx, vy)` in `[0..428, 0..240]` map via `u = ndcX * (orthoW * 0.5)`, `v = (ndcY * (orthoH * 0.5)) / sin(30°)` to `worldX = camX + cos(-45°) * u + sin(-45°) * v`, `worldZ = camZ + sin(-45°) * u - cos(-45°) * v`.
  - **Contextual `428×240` Pixel-Art Cursor & 3D Floor Preview:** A unified 8-way intent resolver (`resolveMouseIntent`) drives both the native `428×240` pixel-art cursor (directional Move arrow, directional Attack sword, Door, Pickup, Wait hourglass, Blocked X, and UI pointer) and the WebGL2 3D floor preview (exact destination footprint brackets + leading-edge directional chevron, crimson/gold enemy target reticle + strike chevron, or blocked indicator) with 1:1 click parity.

### 3.7.1 Declarative Weapon `attack_style`, `tip_anchor`, `mount_socket` & Limb Conventions
- **`attack_style` (`data/weapons.toml`, `rpg_core::items::AttackStyle`):** every `WeaponDef` declares one of `slash_1h | thrust_1h | bludgeon_1h | slash_2h | thrust_2h | bludgeon_2h | bow_2h`. `rpg-server` forwards it on `WeaponVisual.attack_style` and `ActorView.attack_style`; when a `*_2h` melee weapon is wielded with an occupied off hand (e.g. a Spider-Centaur knight's spear + shield) `AttackStyle::resolved(off_hand_occupied)` downgrades it to the matching `*_1h` profile. `bow_2h` never downgrades.
- **Per-style procedural profiles (`sprite_baker.js` `ATTACK_STYLE_PROFILES`):** each style is a keyframed curve over attack progress `u` (`F0..F7` = `0, .16, .30, .42, .54, .70, .85, 1`; contact at `F3 = 42%`, matching `impact_tick`) of: the lead-hand IK target offset (in units of the rig's own arm length, mirrored by the main-hand side so it is rig-agnostic), the desired weapon aim direction (grip → `tip_anchor`, model space), spine pitch/yaw twist, root lunge, lead-foot step and bow draw amount. `u = 0` and `u = 1` equal the style's guard key, which also drives `Idle Guard` and `Walk` holds.
  - `slash_1h`: high/back coiled windup → forward-and-across chest-height cut with the wrist yawed outward → follow-through → guard.
  - `thrust_1h`: hilt drawn to the ribs → linear lunge with the point dead ahead (`>= 0.70` forward) → snappy recovery.
  - `bludgeon_1h`: overhead windup with the torso leaning back → heavy downward/forward chop with the head projected in front → grounded follow-through.
  - `slash_2h`: both hands wide to the main side with torso twist → broad two-handed cleave extending the head far forward → wide follow-through.
  - `thrust_2h`: level cross-body guard → rear (main) hand back at the hip while the off hand guides the shaft → straight horizontal chest-height lunge → pullback.
  - `bludgeon_2h`: both hands high overhead → down-and-forward smash with the torso leaning into it.
  - `bow_2h`: the mount (off) hand extends the riser at the target while the main hand draws the nock to the cheek (`F0–F2`), peak draw/release at `F3`, settle (`F5–F7`).
- **Wrist aim solve:** after arm IK, the socket bone's ball joint is searched (within its limits) to align the weapon's grip→tip axis with the profile aim; any remaining residual is applied as a wrist/grip pivot about the palm socket so the blade always leads the strike and never tilts back toward the face.
- **`tip_anchor: [f32; 3]` (`ItemModelBlueprint`, required finite local point):** the striking point (blade tip, spear point, hammer face, halberd axe edge, bow arrow rest). Impact flashes, swing arcs and sparks are anchored at `M_weapon * tip_anchor` on strike frames—never at a fixed offset above the actor.
- **`mount_socket: "MainHand" | "OffHand"` (default `"MainHand"`):** the socket whose hand holds `grip_anchor`. The other hand chain targets the secondary grip anchor (`offhand_grip_anchor`, alias `secondary_grip_anchor`) on the transformed weapon. Bows mount in `OffHand` so the main hand becomes the draw hand; an optional `bowstring { top, bottom, radius, max_draw, material_role }` renders the string as two segments through the live nock (`secondary anchor + pull * max_draw * draw`), so icons show a straight string and attacks show a real draw.
- **Limb `pole_hint` conventions (side profile, creature facing `+Z`):** humanoid knees and plantigrade hind knees (bear) use a forward pole (`[0, y, +1]`, knee `>`), while quadruped front elbows and digitigrade hind hocks (dog) use a backward pole (`[0, y, -1]`, `<`). Hinge limits must allow the matching flex sign (`min_deg <= 0 <= max_deg` picks the larger magnitude side). Arachnid legs use outward/upward poles (`[±sin, 1, cos]` per leg yaw) with knees above the hip and tibia tips planted on `y = 0`; gait groups alternate `phase` `0.0 / 0.5` (tetrapod) and `stride_scale`/`lift_scale` are fractions of total leg length.
- **Door leaves:** prop bones that animate between `states` poses must declare a non-fixed joint (door leaves use `hinge` `axis [0,1,0]`, `[-110, 110]`); `fixed` joints lock the bind pose. The client eases each door leaf between its closed/open poses when a `LinkedDoor` toggles; passability and sightlines follow the core `open` flag immediately.

### 3.8 Graphical Paperdoll, Spatial `InventoryGrid` & Procedural 3D Item Models
- **Pure-Rust Spatial `InventoryGrid` (`rpg-core/src/equipment.rs`, `items.rs`, `actor.rs`, `hash.rs`):**
  - Every `WeaponDef`, `ArmourDef`, `AccessoryDef`, and `ConsumableDef` in `data/*.toml` declares a multi-cell grid footprint (`grid_w`, `grid_h`, e.g., `1×1` rings/amulets/bandages/tonics, `2×1` belts, `1×2` daggers, `2×2` helms/gloves/boots/cloaks, `1×3` swords, `2×3` warhammers/shields/cuirasses/gambesons/cloaks/chausses, `1×4` spears, `2×4` halberds/bows/greatclubs) and an optional `icon_model_id` (defaulting to `silhouette`).
  - Each `Actor` owns a deterministic `InventoryGrid { width: u8, height: u8, placements: Vec<GridItemPlacement> }` (default `10×7` for humanoids) storing `{ item, x, y, w, h }`.
  - Pure grid operations (`can_place`, `find_overlapping_items`, `find_first_fit`, `place_item`, `auto_place_item`, `remove_item`, `move_or_swap_item`) enforce strict bounds, non-overlap, deterministic row-major placement, and atomic 1-item swaps. `state_hash()` hashes `width`, `height`, and sorted placements `(instance_id, x, y, w, h, durability)`.
- **Anatomy-Driven Paperdoll Contract (`PaperdollProfile`):**
  - Each `CreatureDef` / `Actor` exposes `available_zones: Vec<HitZone>` and `available_sockets: Vec<EquipSocket>` (`MainHand`, `OffHand`, `Cloak`, `Neck`, `Belt`, `RingLeft`, `RingRight`, `Focus`), either explicitly in `data/creatures.toml` or derived directly from the `armour_zone` / `socket` bone declarations in `data/models/<model_id>.json`.
  - `Equipment::validate_for_anatomy` enforces in `rpg-core` that actors cannot equip items into unsupported anatomical zones or sockets (e.g., `spider_centaur_knight` and `serpent_guard` expose `Head`/`Torso`/`Hands` + hand/accessory sockets without human `Legs`/`Feet`, while quadrupeds expose no human gear slots).
  - Drag-and-drop `PlayerAction`s (`MoveInventoryItem`, `EquipItemToSlot`, `UnequipSlotToGrid`, `PickupItemToGrid`, `DropEquippedOrPackItem`) maintain strict item conservation across backpack, paperdoll, and dungeon floor.
- **Declarative 3D Item Models (`data/item_models/*.json`) & `ItemIconBaker` (`sprite_baker.js`):**
  - Each item blueprint (`ItemModelBlueprint` in `rpg-core/src/model_schema.rs`) defines `id`, `name`, `scale`, `rot_deg`, semantic `materials`, and `parts` using the existing `ModelPartShape` primitives (`frustum`, `ellipsoid`, `cone`, `chain`, `mirror_x`), validated at startup and served via `GET /api/item_models`.
  - `ItemIconBaker.getIcon(itemView, cellPx)` renders each blueprint through the shared WebGL2 `RGBA8` MRT pixel-art shader with studio lighting, 1px outline, cel-shading, and dynamic material overrides (`color_rgb`, `trim_rgb`, `metalness`, `roughness`) into `(grid_w * cellPx - 2) × (grid_h * cellPx - 2)` offscreen canvases, also inspectable in `/model-lab` (`Items (Gallery)`).
- **Graphical *Arcanum* / *Diablo* `[I]GEAR` Screen (`428×240`, `CELL = 12`):**
  - **Top header (`y = 0..14`):** `EQUIPMENT & PACK`, compact `SPD / ENC / ARC` readout, `[FILL/INT]`, `[F]`, `[X]CLOSE`. No layer tabs or pips.
  - **Left pane:** symmetrical anatomy-filtered paperdoll around a live rotatable 3D character alcove: left column `MAIN HAND` (`36×66`), `HANDS`, `FOCUS` + `RING L`; centre `NECK`, `HEAD`, `CLOAK` / alcove / `LEGS`, `FEET`; right column `OFF HAND`, `TORSO`, `BELT` (`36×18`, `2×1`), `RING R`. Dragging a ring lights both ring slots gold. A footer shows `HP / ST / SPD / RCH / PEN`, stance, torso `S/P/B` protection and active accessory bonuses.
  - Right pane renders the `10×7` spatial backpack grid, nearby ground loot strip, and live hover inspector, supporting full click-drag / click-pick-place, atomic 1-item swaps, drag-to/from-ground, and right-click quick use/equip/unequip.

# GitHub Issues Status & Remediation Plan

Tracking all 5 open issues on `kabuumu/rust-rpg` (`#1`–`#5`), audited against `HEAD` (`0cefbe3`) plus the uncommitted high-priority quick-win fixes completed in this pass.

---

## 1. Completed in This Pass (Quick-Win Fixes)

All changes passed `RUSTFLAGS="-D warnings" cargo test --workspace` with zero warnings (including 9 new regression tests in `rpg-core/tests/playtest_regressions.rs`).

| Issue Ref | Fix | Files |
|---|---|---|
| `#4.H3` | Track `investigated_corpse_ids: BTreeSet<u64>` per actor so guards investigate each corpse only once; included in `state_hash()`. | `rpg-core/src/actor.rs`, `rpg-core/src/game.rs`, `rpg-core/src/hash.rs` |
| `#4.H2` | Record `suspicious_target` when issuing a hail and reset `Suspicious` actors with no target back to patrol/unaware. | `rpg-core/src/game.rs` |
| `#4.L6` | Prevent parleyable `Alerted` guards from demoting to `Suspicious` to issue a hail. | `rpg-core/src/game.rs` |
| `#4.H1` / `#4.S8` | Added 500-wait patrol round-trip regression test confirming ping-pong waypoint patrol completes full loops. | `rpg-core/tests/playtest_regressions.rs` |
| `#4.M6` | Defer `Rest` recovery until after the timeline loop: full heal + bleed cure only when uninterrupted; proportional HP/stamina (and no bleed cure) when interrupted. | `rpg-core/src/game.rs` |
| `#4.M5` | Validate speaker exists, is alive, in talk range, and has LOS (if hostile) in `handle_dialogue_reply`; clear `active_dialogue` on speaker death or player attack. | `rpg-core/src/game.rs` |
| `#4.L1` | Require door adjacency for `PlayerAction::ToggleDoor` (matching `PickLock`/`SmashDoor`). | `rpg-core/src/game.rs` |
| `#4.L5` | Call `state.recompute_fov()` inside `DialogueEffect::UnlockDoor` so newly opened gates update visibility immediately. | `rpg-core/src/game.rs` |
| `#4.M2` / `#4.M8` | Store `doors` and `default_spawn` in `ZoneSnapshot` (and `default_spawn` on `GameState`) so door states do not leak across chunks and fast-travel returns reuse each chunk's entrance instead of `(23, 25)`. | `rpg-core/src/game.rs` |
| `#4.L16` | Reject duplicate IDs in `ContentRegistry` loading (`insert_unique`). | `rpg-core/src/items.rs` |
| `#4.L9` / `#4.L11` / `#4.L13` | Dev server: 5 s read timeout, 1 MB body cap (`413`), malformed `Content-Length` (`400`), `serde_json::json!` error bodies, and `400` / error on malformed reset JSON in both `rpg-server` and `rpg-wasm`. | `rpg-server/src/server.rs`, `rpg-wasm/src/lib.rs` |

*Note:* No changes were made to `rpg-server/src/client.html`, so no browser playtest was required for this pure-core/server batch.

---

## 2. Previously Resolved (from `fb73252`, `70bd474`, `0cefbe3`)

| Issue Ref | Item | Verification Status |
|---|---|---|
| `#1.1` | Mobile invisible characters (`uJointMats[72]` → `uJointRows[216]`) | **Needs real-phone WebGL2 check before closing `#1`.** |
| `#1.2` | Melee hits through walls / closed doors | Verified in `playtest_regressions.rs`. |
| `#1.3` / `#3.5` (partial) | Vault NPCs repeating opening dialogue | Verified for Sentry, Hark, Captain, Varek, and Corvus watchword. |
| `#1.4` | `[T]` ignores pacified NPCs | Fixed in `rpg-server/src/client.html`. |
| `#1.5` | Warlord interrupt-lock | `interrupt_resist_pct = 75` in `data/creatures.toml`. |
| `#1.6` | Alerted guards never lose track | Lost-sight transition to `Suspicious` in `rpg-core/src/game.rs`. |
| `#1.7` | Fresh-clone tests & CI Pages test gate | `.github/workflows/pages.yml` runs `RUSTFLAGS="-D warnings" cargo test --workspace`; asset tests gate on presence. |
| `#1.8` (partial) | Empty journal wrap | Wrapped with `wrapText(..., 58)` in `rpg-server/src/client.html`. |
| `#2` / `#3.1` (partial) | Hidden stamina bar | Compact stamina bar rendered above bottom-left dock. |
| `#2` (partial) | Dialogue text (`Gate #5`, `axe will fall`, `[T]` prompt inside speech) | Updated in `data/dialogues.toml` and `rpg-core/src/game.rs`. |
| `#3.4` (partial) | Hail grace window | `CHALLENGE_GRACE_TICKS` implemented in `rpg-core/src/game.rs`. |
| `#3.6` (partial) | `bloodstained` set when provoking NPCs | Set in `rpg-core/src/game.rs`. |

---

## 3. Remaining Open Issues (Prioritized Backlog)

### A. Core Mechanics & Stealth/Combat Truth (`#3` & `#4`)

1. **Single source of truth for light & shadow (`#3.3`, `#4.M1`)**
   - Move procedural torch/brazier placement out of `rpg-server/src/sprite_baker.js` into `rpg-core` with explicit `light_radius`.
   - Export computed lit/shadow state from `rpg-view/src/lib.rs` (instead of raw `grid.shadow_tiles`) so hover brackets and the HUD eye always agree.
   - Tune vault room lighting so each guarded room has a short lit route and a longer shadowed route; test that tiles adjacent to every rendered torch are lit.
2. **Visible turn order & hovered action tick cost (`#3.1`)**
   - Render the next 4–5 entries of `initiative_queue` (with ticks remaining and active wind-up markers) in `rpg-server/src/client.html`.
   - Show the tick cost of the hovered action/tile.
3. **Make defending worth a turn (`#3.2`)** *(depends on Decision #1 below)*
   - Ensure reacting/defending beats spamming attack in simulated duels across all 3 archetypes (e.g., tempo/free counter window on parry + light-armour sidestep mitigation, or revisiting the no-riposte-bonus rule).
4. **Action/combat/death correctness (`#4`)**
   - `M4`: Provoked `FriendlyNpc` switches to a data-driven fight/flee archetype instead of remaining permanently idle.
   - `M7`: Share a single `finish_player_move` helper so normal, doorway-nudged, and swap steps apply identical sneak cost and noise emission.
   - `M10`: Route normal attack and telegraphed sweep player deaths through `handle_actor_death` (with an explicit `drop_gear` option) so `ActorDied` fires consistently.
   - `L2`: Charge real displacement distance when swapping with an NPC.
   - `L3`: Align same-tick tie order (player vs enemy) with `OVERVIEW.md`.
   - `L4`: Telegraphed sweeps damage *all* overlapping living actors (enabling friendly-fire tactics).
   - `L7`: Avoid free facing turns on failed/out-of-reach attacks or blocked steps.
   - `L8`: Emit quest relic turn-in reminder only when acquiring the item, not on equip/swap.
   - `S2`: Fix backstab reaction-delay condition (`next_act_tick <= now`).
   - `S3`: Clean up unused `raw_blunt`, `stagger_power`, and `stagger_applied` values where ignored.
   - `S6`: Remove `props.is_empty()` single-tile shadow fallback in `rpg-core/src/game.rs`.
5. **Determinism hash & content validation (`#4`)**
   - `M9`: Expand `rpg-core/src/hash.rs` (destructure without `..` or hash canonical serialization) to cover `facing`, `action_kind`/`action_end_tick`, `max_hp`, `aggression`, `patrol_waypoints`, `light_radius`, item durability/materials, equipment slots, and cached zones/chunks.
   - `S7`: Add registry validation for orphan keys (e.g., `hermit_key` in `data/dungeon.toml` opens no door).
6. **Stance cleanup (`#4.S1`)** *(depends on Decision #4 below)*
   - Remove or restore leftover `data/stances.toml` `block_bonus` values and stale `"Gap-Seeker stance [4]"` text in `data/dialogues.toml:144`.
7. **Payload budget regression test (`#3` Performance)**
   - Add a test asserting serialized per-action view JSON stays below a ceiling (e.g., 300 KB; currently ~238 KB).

### B. Unified Zones, Server/Client Hardening & Refactoring (`#4`)

- **`#4.M3` Unified stealth rules:** Replace `ZoneId::Dungeon` gates with data-driven `uses_stealth: bool` and spawn procedural dungeon enemies `Unaware` with patrols (or disable stealth UI with explanation outside stealth zones).
- **`#4.L10` Dev server CSRF/origin hardening:** Validate `Host`/`Origin` and require `application/json` on `POST` endpoints in `rpg-server/src/server.rs`.
- **`#4.L12` Client error handling:** Check `res.ok` and `data.error` in `rpg-server/src/client.html` before overwriting `state`.
- **`#4.L14` Character select highlight:** Compare `state.archetype_id` against both `a.id` and `a.role` in `rpg-server/src/client.html` (currently only checks `a.role`).
- **`#4.L15` Safer zone transition:** Generate target zone/chunk *before* removing the player from current `actors`.
- **`#4.S4` Data-driven cleanup:** Move remaining hardcoded settlement names/coords, prop IDs, and flag names from Rust into `data/*.toml`.
- **`#4.S5` Decompose `step_action`:** Break the ~1,200-line match into focused per-action helpers and unify duplicated zone-snapshot code.

### C. Dialogue Decisions & Cross-Room Consequences (`#3.5`, `#3.6`)

- Hide or soften explicit `PASS`/`FAIL` previews *(depends on Decision #2 below)*.
- Add meaningful trade-offs so at least one parley has two workable outcomes with distinct consequences.
- Cross-room reactions:
  - Discovered bodies make guards search and raise parley difficulty.
  - Pacified guards vouch for you or ignore nearby noise.
  - Wounded/outnumbered enemies can surrender and talk.
- Clarify `bloodstained` scope *(depends on Decision #3 below)*.
- Add a "New Seed" option alongside "Restart Same Seed" (`#1.8`, `#3`).

### D. Remaining Issue `#1.8` & Optional Polish (`#2`)

- **Remaining `#1.8` checks:** Confirm `noteDefs` DC text in `rpg-server/src/client.html` matches `data/dialogues.toml` (`learned_watchword` `-20`, `learned_boss_secret` `-25`, check `tribute_ledger`); fix truncated archetype labels (`PERSUASIVE PACIFI.` / `SILVER-TONGUED EN.`).
- **Quick UX wins (`#2`):** Stronger actor accent colours/outlines, ≥4.5:1 dim text contrast, shortcut-key badges on left-hand icons, inventory abbreviation tooltips (`WRD`, `ARC`, `FOC`, `RL`, `RR`, `NK`), portrait-phone "please rotate" prompt, combat log deduplication & dealt/taken colours, vault sketch minimap, strip dev coords/chunk text from player-facing world map panel, Frontier start card on character select, minor writing fixes (`Murder-Hobo` label, Captain's `"ledger checks out"` when using watchword, relative compass directions in quests, `"Deliver to Elspeth"` status text, mixed-case body dialogue).
- **Larger atmosphere items (`#2`):** Distinct portrait silhouettes, subtle texture on shaded walls/doors, vault room dressing props, world-edge fog fade, brief Varek intro camera pan, route-specific ending epilogue lines, optional Web Audio SFX.
- **Verification before closing `#1`:** Confirm skinned characters render on a real mobile WebGL2 device (`#1.1`).

### E. Procedural Frontier Roadmap (`#5`)

Begin after Sections A–C make the core loop strongly replayable:
1. Trouble-first story generator prototype (plain text; validate 10 seeds feel distinct).
2. Place facts with ≥2 discovery sources and ≥1 payoff (automated 100-seed solvability test).
3. Fact-driven quests & dialogues replacing the four fixed errands.
4. Three endings per story that visibly alter the village.
5. Looping dungeons, village shortages, connected roads, and a rival-faction town.
6. Dynamic world: delayed news travel, escalating ignored trouble, chained stories, and chosen progression hooks. *(Keep any recurring-enemy design simple per `#5.8`.)*

---

## 4. Open Decisions Needed From You

1. **Defending payoff (`#3.2`):** Keep `AGENTS.md`'s *"no riposte bonus"* rule (grant guaranteed tempo/free swing after a parry + agility-based sidestep for light archetypes), or allow a riposte damage bonus?
2. **Dialogue odds display (`#3.5` / `#2`):** Keep exact `PASS`/`FAIL` and percentages, or switch to NPC mood/attitude hints?
3. **Scope of `bloodstained` (`#3.6`):** Should killing a *hostile* guard set `bloodstained` (closing peaceful parley in later rooms), or only murdering non-hostile/pacified NPCs (leaving corpse discovery to drive cross-room reaction)?
4. **Stances (`#4.S1`):** Finish removing leftover `data/stances.toml` `block_bonus` and `"Gap-Seeker stance [4]"` dialogue text, or reintroduce stance switching?
5. **Polish timing (`#2`):** Stay strictly on mechanics (Sections A–C) first, or pull in quick readability wins (actor contrast, icon key badges, label/text cleanup, `#4.L12`/`#4.L14`) alongside the next mechanics pass?
6. **Procedural Frontier vision (`#5.10`):** When we start Section E — evening vs multi-week worlds, permadeath vs inheriting the world, villain option, tone, and preferred progression hooks (Knowledge / Allies / Reputation / Scars / Growing Village / Legacy).

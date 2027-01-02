# AGENTS.md — `frontier-rpg` Engineering Standards

These rules are permanent and non-negotiable across all phases of `frontier-rpg`.

## 1. Strict Headless Core (`rpg-core`)
- `rpg-core` MUST remain a pure, headless Rust library exposing `(GameState, PlayerAction) -> Vec<GameEvent>`.
- **Allowed dependencies ONLY:** `rand`, `rand_chacha`, `serde`, `toml`.
- **Forbidden in `rpg-core`:** Any UI, HTML, CSS, JS, HTTP, TCP, graphics, windowing, or engine-specific types. `rpg-core` must wrap cleanly into either `rpg-server` (HTTP + Canvas) or Godot (`gdext`) with zero rewrite.

## 2. Unified Multi-Tile First Principle (0.5m Scale)
- Every tile is `0.5m × 0.5m`.
- **Never hardcode `1×1` actor assumptions** anywhere in `rpg-core` or `rpg-server`.
- All actors occupy an explicit `Footprint { x: i32, y: i32, w: u32, h: u32 }`:
  - Small vermin (e.g. rats): `1×1` (`0.5m`)
  - Humanoids (player, bandits): `2×2` (`1.0m`)
  - Large monsters (ogres, trolls, dragons): `3×3` to `6×6` (`1.5m–3.0m`)
- Movement, terrain clearance, actor-to-actor collision, doorway auto-nudge, edge-to-edge Chebyshev distance/reach, footprint-union FOV, flanking, and rendering MUST all operate on general `(x, y, w, h)` footprints.

## 3. Deterministic & Data-Driven
- Use an explicit `ChaCha8Rng` stored directly in `GameState`.
- **Never** use `rand::thread_rng()`, system time, or non-deterministic iteration (`std::collections::HashMap` / `HashSet`) inside `rpg-core`. Use `BTreeMap` / `BTreeSet` or sorted `Vec`s so `state_hash()` is 100% reproducible.
- **Zero hardcoded content:** Never hardcode creature, weapon, armour, material, or stance IDs or stats in Rust. Load all definitions from `data/*.toml` via `ContentRegistry` and select/generate content by structural roles, tags, and `loot_tier`.
- **Zero hardcoded presentation content:** `sprite_baker.js` must never branch on bone names, creature IDs, weapon IDs, or prop IDs. Animation is driven by rig topology (`ik_chains`, sockets, joints) and declarative data (`attack_style`, `tip_anchor`, `mount_socket`, `states`/`poses`).
- **Zero stubs:** No `TODO`, `todo!()`, `unimplemented!()`, or placeholder panics. Keep future Phase 2–4 extension points cleanly typed as explicit optional/data hooks without dead stub code.

## 4. Playability & Mechanical Invariant Testing
- Encode tactical rules directly into `cargo test --workspace` with zero warnings (`RUSTFLAGS="-D warnings"`):
  1. `ContentRegistry` loads and cross-validates all `data/*.toml` files.
  2. Deterministic replay produces identical `state_hash()`.
  3. Single-slot composite armour resolution on the 5 body zones (`Head`, `Torso`, `Hands`, `Legs`, `Feet`, at most 1 item each, no layer stacking): Slash deflection, deterministic coverage-blended Pierce gap-finding (`Gap-Seeker` vs `coverage`), and Blunt shock transmission (`blunt_transmission`) of rigid Plate vs cushioning Padded pieces, plus the 6 active accessory slots (`Cloak`, `Neck`, `Belt`, `RingLeft`, `RingRight`, `Focus`) applying their data-driven bonuses.
  4. Multi-tile clearance: `1×1` actors pass `Grate1x1` while `2×2` and `4×4` cannot; `4×4` ogre cannot enter `2`- or `3`-tile doorways; exact edge-to-edge distance.
  5. Doorway auto-nudge for off-axis `2×2` movement.
  6. Linked door atomic toggle and crush prevention.
  7. Tile-locked telegraph: full hit inside, graze (50%) on partial overlap, 0 damage when fully clear; friendly fire applies.
  8. Strict item conservation across pickup, single-slot armour swaps, accessory swaps, 2H/off-hand swaps, unequip, and drop, plus encumbrance & `arcane_interference` updates.
  9. Footprint-union FOV visibility.
  10. Rig math (`node --test rpg-server/tests/*.test.cjs`, run from `cargo test --workspace`): per-`attack_style` F3 forward weapon alignment, tip-anchored impact VFX, 2H/bow secondary-grip tolerance, arachnid leg travel & grounding, quadruped knee orientation, and door-leaf hinge rotation.
  11. Deterministic combat: waiting facing defenders apply a fixed `block_mitigation`; parry, interrupt (`poise`), and bleed use data-driven thresholds scaled by skill; no combat RNG; moving or acting leaves the defender open; `preview_action` matches `step_action` diff across scripted states.

## 5. Fresh Adversarial Browser Playtester Protocol
- **Never grade your own UI in the same context.**
- After `cargo test --workspace` passes with 0 warnings:
  1. Compile and launch `rpg-server` on localhost.
  2. Spawn a fresh `browser` subagent with vision to actually play the game: inspect screenshots, verify 0 console errors and 0 failed requests, move the `2×2` player, pick up & equip single-slot body armour and accessories on the paper doll (5 body slots + 6 accessory slots), fight `1×1` rats, open a linked door, fight a `2×2` armoured bandit (wait to auto-block/parry an attack, counter a staggered foe, and interrupt an enemy mid-swing), and engage/dodge a `4×4` hill ogre's telegraphed sweep.
  3. **Changed-flow visual check (mandatory):** Whenever you add or change a player-facing flow, control, mode button, dialogue branch, or hitbox (e.g. Thievery lockpicking, Force Attack/Dialogue modes, faction parley, NPC yielding, character select), run a fresh `browser` playtest through that **exact flow end-to-end using the real UI controls** — test clicking the actual rendered sprites/objects (e.g. upper/middle door leaves, actor torsos, mode buttons), not just keyboard shortcuts or direct `PlayerAction` unit tests. Unit tests alone do not catch `resolveMouseIntent`/hit-test mismatches.
  4. Fix every reported visual, UX, control, or gameplay defect, re-run tests, and re-verify with the browser critic before shutting down the server and reporting completion.

## 6. Commit & Push After Each Change
- **Commit and push every completed change:** Once a change is implemented and verified (all relevant tests passing with zero warnings, plus browser playtest verification for any player-facing change), commit and push it to the remote branch before reporting completion.
- **Keep commits scoped and atomic:** Stage only the files belonging to your change — never sweep in unrelated dirty files, scratch outputs, or temporary artifacts. Use a clear, concise imperative commit message describing the change.
- **Never push broken or unverified work, and never rewrite shared history:** Do not use `--force` or bypass hooks. If `git push` fails (e.g. remote has diverged or credentials/network fail), stop and report the error rather than forcing through.

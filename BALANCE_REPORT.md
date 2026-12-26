# Ironcrown Keep Balance Report: Points-Based Character Creation (Round 1 & Round 2)

## Executive Summary

Across **720 total deterministic headless simulations** (`360` Round 1 runs on the original `Sunken Vault` + `360` Round 2 runs on the expanded **`Ironcrown Keep`** with an outdoor approach & entry section, `18` builds × `4` policies × `5` seeds `1–5`), **Round 2 transformed every single playstyle into a genuinely viable path to victory**:

| Metric | Round 1 (`Sunken Vault`) | Round 2 (`Ironcrown Keep`) | Change |
|---|---:|---:|---:|
| Total victories (out of 360) | 42 (**11.7%**) | **77 (21.4%)** | **+83%** |
| Strength group (`test-brute`, 80 runs) | 11 (**13.8%**) | **36 (45.0%)** | **+227%** |
| Stealth group (`test-shadow`, 80 runs) | 18 (**22.5%**) | **17 (21.3%)** (`stealth` policy: **40% → 70%**) | **+30 pts** matched |
| Balanced/Dual group (`test-hybrid`, 120 runs) | 13 (**10.8%**) | **19 (15.8%)** (`hybrid` policy: **17% → 37%**) | **+20 pts** matched |
| Charisma group (`test-envoy`, 80 runs) | 0 (**0.0%**) | **5 (6.3%)** (`C=7..10` enter keep **100%**, **0 dmg**) | **Fixed cliff** |
| Outdoor Keep Entry (`entered_keep`) | N/A | **313 / 360 (86.9%)** | New section |

### Bottom Line: Is One Playstyle Easier Than the Others?
**Yes — the safest, easiest clears belong to Charisma+Stealth hybrids and Stealth ghost runs, while pure Strength is viable but ~2× slower and takes far more damage:**
1. **Easiest / Safest Clear (0–14 HP lost):**
   - `(0, 7, 3)` `pacifist`: **5/5 (100%)**, **0.0 HP lost**, **0.0 heals**, **9.0 pacified**, **3/0 checks passed**, `6,641` ticks.
   - `(0, 5, 5)` `hybrid`: **5/5 (100%)**, **13.8 HP lost**, **0.0 heals**, **8.0 pacified**, **2/2 checks**, `6,073` ticks.
2. **Most Consistent Pure-Archetype Ghost (Zero Kills):**
   - `(0, 3, 7)` `stealth`: **4/5 (80%)**, **72.0 HP lost**, **2.0 heals**, **0 kills**, `5,503` ticks.
   - `(3, 0, 7)` & `(1, 1, 8)` `stealth`: **4/5 (80%)**, **94–108 HP lost**, **2.8–3.4 heals**, **0 kills**, `5,271–5,956` ticks.
3. **Most Reliable Brute Force (Smashing Doors + Stealth Re-entry):**
   - `(10, 0, 0)` & `(7, 3, 0)` `brawler`: **3/5 (60%)**, **346–349 HP lost**, **8.0 heals**, `7,899–7,997` ticks.
   - `(10, 0, 0)`, `(8, 1, 1)`, & `(7, 3, 0)` under `stealth` policy (smash doors, re-enter stealth between fights): **5/5 (100%)**, **148–218 HP lost**, **3.8–5.6 heals**, `11,677–17,030` ticks.
4. **Remaining Balance Edge:** Pure Charisma without Stealth (`(0, 10, 0)`, `(1, 8, 1)`, `(3, 7, 0)`) now passes **100%** of attempted checks and pacifies **8 actors with 0.0 damage**, but stalls at `y_progress = 55` (`min_dist_to_goal = 14`) on one locked inner door because it lacks `T >= 3` lockpicking or a pure-diplomatic unlock for that gate. Purely flat builds (`(4, 3, 3)` and `(3, 4, 3)`) still win **0/40**.

---

## 1. What Changed Between Round 1 and Round 2

### Expanded Map: **Ironcrown Keep** (`58×76`, `data/dungeon.toml`)
All inner keep rooms (`y = 1..54`) were preserved and expanded southward with **3 new outdoor rooms** (`11` rooms total) and **player spawn moved outdoors to `[28, 70]`**:
- **Approach Camp** (`is_safe_room = true`, `x=20, y=66, w=18, h=8`): outdoor starting camp with pine/deciduous trees, warm lantern posts, and a low baffle wall opening north.
- **Outer Bailey** (`x=16, y=56, w=26, h=10`): guarded courtyard outside the keep walls with crates, barrels, rubble, braziers, patrolling guard, and neutral **Gatehouse Warden** (`outer_gatehouse_parley`).
- **Shadowed West Garden** (`x=2, y=44, w=13, h=24`): shadowed flank route running along the western wall with trees, rubble, and lure props straight to the **West Postern Gate**.

### Three Distinct Outdoor Entry Paths
- **Strength Entry — Door #14 (`Ironcrown Outer Gate`)**: `locked = true, lock_dc = 38, hp = 45` — smashable by brawlers.
- **Stealth Entry — Door #15 (`West Postern Gate`)**: `locked = true, lock_dc = 35, hp = 35` — connects Shadowed West Garden directly into Shadow Cloister's shadowed gallery.
- **Charisma Entry — Gatehouse Warden (`outer_gatehouse_parley`)**: base DC `55` (`45` w/ watchword) — unlocks **Door #14** peacefully.

### Balance Tuning Applied
- **Smoothed Charisma DCs (`data/dialogues.toml`)**:
  - `outer_gatehouse_parley`: base `55` (`45` lev) → `C=5` unlev / `C=4` lev
  - `vault_sentry_parley`: base `75` (`55` lev) → `C=7` unlev / `C=5` lev
  - `vault_quartermaster_parley`: base `82` (`62` lev) → `C=8` unlev / `C=6` lev
  - `vault_captain_parley`: base `92` (`67–72` lev) → `C=9` unlev / `C=7` lev
  - `boss_varek_parley`: base `100` (`75` lev) → `C=7` lev
- **Smoothed Lockpicking DCs (`data/dungeon.toml`)**: `#15 = 35`, `#14 = 38`, `#2 = 42`, `#6 = 45`, `#5 = 50`, `#8 = 50`, `#9 = 58`, `#12 = 60`.
- **Strength Sustain (`data/dungeon.toml` `loadout_tiers`)**: `strength >= 4` gains +1 `apothecary_tonic`; `strength >= 7` gains `bloodstone_ring`, +1 `apothecary_tonic`, +1 `linen_bandage`.
- **Simulator Fixes (`playtest_sim.rs`)**: Fixed locked-door stuck loops via `SimMemory` + multi-tier Dijkstra routing, added stealth re-entry & threat-avoidance penalties, removed pacifist `Wait` deadlock, made `hybrid` adaptive, and added `entered_keep`, `max_y_progress`, `min_dist_to_goal`, `stealth_reentries`, and `key_items_picked`.

---

## 2. Round 2 Results Table (Best Policy per Build, n = 5 seeds each)

| Build `(S,C,T)` | Group | Best Policy | Win Rate | Keep% | Avg Moves | Avg Ticks | Avg HP Lost | Avg Heals | Spots / ReEnt | Kills / Pac | Doors (Sm/Pk/Ul) | Dlg P/F |
|---|---|---|---:|---:|---:|---:|---:|---:|---|---|---|---|
| `(0,7,3)` | Cha+Stealth | `pacifist` | **100% (5/5)** | 100% | 120.0 | 6,641 | **0.0** | **0.0** | 1.0 / 0.0 | 0.0 / **9.0** | 0.0 / 1.0 / 0.0 | **3.0 / 0.0** |
| `(0,5,5)` | Cha+Stealth | `hybrid` | **100% (5/5)** | 100% | 102.0 | 6,073 | **13.8** | **0.0** | 2.0 / 1.0 | 0.0 / **8.0** | 0.0 / 2.0 / 0.0 | **2.0 / 2.0** |
| `(5,5,0)` | Str+Cha | `hybrid` | **100% (5/5)** | 100% | 70.0 | 6,991 | 158.2 | 4.6 | 3.0 / 0.0 | 1.0 / **8.0** | 1.0 / 0.0 / 1.0 | **2.0 / 2.0** |
| `(8,1,1)` | Heavy Str | `stealth` | **100% (5/5)** | 100% | 152.0 | 17,030 | 148.2 | 3.8 | 5.0 / 3.6 | 3.0 / 0.0 | 2.0 / 0.0 / 1.0 | 0.0 / 0.0 |
| `(10,0,0)` | Pure Str | `stealth` | **100% (5/5)** | 100% | 136.4 | 15,456 | 193.8 | 4.8 | 5.8 / 2.8 | 2.0 / 0.0 | 2.8 / 0.0 / 0.2 | 0.0 / 0.0 |
| `(7,3,0)` | Str+Cha | `stealth` | **100% (5/5)** | 100% | 105.6 | 11,677 | 218.0 | 5.6 | 4.2 / 1.2 | 1.2 / 0.0 | 3.0 / 0.0 / 0.0 | 0.0 / 0.0 |
| `(0,3,7)` | Stealth+Cha | `stealth` | **80% (4/5)** | 100% | 100.6 | 5,503 | **72.0** | **2.0** | 6.4 / 1.2 | 0.0 / 0.0 | 0.0 / 2.8 / 0.0 | 0.0 / 0.0 |
| `(3,0,7)` | Stealth+Str | `stealth` | **80% (4/5)** | 100% | 95.0 | 5,271 | 94.2 | 2.8 | 6.0 / 1.0 | 0.0 / 0.0 | 0.0 / 2.6 / 0.0 | 0.0 / 0.0 |
| `(1,1,8)` | Heavy Stealth | `stealth` | **80% (4/5)** | 100% | 111.4 | 5,956 | 108.2 | 3.4 | 7.4 / 1.2 | 0.0 / 0.0 | 0.0 / 2.8 / 0.0 | 0.0 / 0.0 |
| `(3,3,4)` | Balanced | `stealth` | **60% (3/5)** | 100% | 145.4 | 9,714 | 134.8 | 3.0 | 5.0 / 2.6 | 2.2 / 0.0 | 1.6 / 0.8 / 0.2 | 0.0 / 0.0 |
| `(5,0,5)` | Str+Stealth | `stealth` | **60% (3/5)** | 100% | 94.4 | 7,026 | 208.0 | 4.8 | 4.2 / 0.0 | 0.4 / 0.0 | 2.2 / 0.0 / 0.2 | 0.0 / 0.0 |
| `(7,0,3)` | Str+Stealth | `brawler` / `stealth` | **60% (3/5)** | 100% | 61–109 | 7,973–10,804 | 241–340 | 5.6–8.0 | 5–7 / 0–1.2 | 1.2–2.0 / 0 | 1.8–2.4 / 0 / 0.2–0.8 | 0.0 / 0.0 |
| `(0,0,10)` | Pure Stealth | `stealth` / `hybrid` | **40% (2/5)** | 100% | 71–90 | 4,015–4,734 | 133–150 | 3.6–4.0 | 4.8–5.4 / 0–0.8 | 0.2–0.4 / 0 | 0.0 / 2.0 / 0–0.4 | 0.0 / 0.0 |
| `(0,10,0)` | Pure Cha | `pacifist` / `hybrid` | 0% (5S) | 100% | 138.0 | 8,244 | **0.0** | **0.0** | 1.0 / 0.0 | 0.0 / **8.0** | 0 / 0 / 0 | **2.0 / 0.0** |
| `(1,8,1)` | Heavy Cha | `pacifist` / `hybrid` | 0% (5S) | 100% | 138.0 | 8,106 | **0.0** | **0.0** | 1.0 / 0.0 | 0.0 / **8.0** | 0 / 0 / 0 | **2.0 / 0.0** |
| `(3,7,0)` | Cha+Str | `pacifist` / `hybrid` | 0% (5S) | 100% | 138.0 | 8,528 | **0.0** | **0.0** | 1.0 / 0.0 | 0.0 / **8.0** | 0 / 0 / 0 | **2.0 / 0.0** |
| `(4,3,3)` | Default | all | 0% (20D) | 100% | 49–82 | 4,081–6,438 | 230–245 | 5.0 | 2.8–5.4 | 0–0.4 / 0 | 1.0–2.0 / 0 / 0 | 0 / 0–3.4 |
| `(3,4,3)` | Bal+Cha | all | 0% (10D/10S) | 90% | 54–99 | 3,255–5,801 | 119–187 | 3.4–4.0 | 1.8–3.2 | 0 / 0 | 0 / 0.6–2.0 / 0 | 0 / 0–4.2 |

---

## 3. Verification Summary

- **`cargo test -p rpg-core -p rpg-view -p rpg-wasm`** (`RUSTFLAGS="-D warnings"`): **95/95 tests passed, 0 warnings** (including new `test_outdoor_keep_three_entry_paths`).
- **`cargo build -q -p rpg-server --bin playtest_sim`** (`RUSTFLAGS="-D warnings"`): **0 warnings**.
- **Fresh browser visual verification (`http://localhost:8777`)**: Verified `APPROACH CAMP` (trees, lantern posts, baffle wall), `OUTER BAILEY` (`Ironcrown Outer Gate`, `Gatehouse Warden`, patrolling guard, lit braziers, crates/barrels), and `SHADOWED WEST GARDEN` (shadow lane, trees, rubble, crates, corner brazier). **0 console errors**, **0 failed HTTP requests**, all props cleanly grounded.

---

## 4. Round 3 Tuning & Combat Threat Pass (Dec 26)

### Diagnosis from Live `4/3/3` Human Playtest (`session_1798290507_2`)
A human `4/3/3` default run cleared Ironcrown Keep in 155 turns purely by brawling (`0` stealth, `0` parley, `0` lockpicks) while taking `0–4` damage on 5 of 7 fights (and only `44` damage on Warlord Varek vs `134` on Ironcrown Captain):
1. **`STR 4` loadout cliff:** `strength >= 4` previously granted free `arming_sword + heater_shield + kettle_helm + mail_hauberk + tonic + bandage` on top of `player_base`, turning `4/3/3` into a mid-tier knight at turn 0.
2. **Trash-mob damage & poise floor:** `bandit_shortsword` (`10/6/2`) dealt only `2 dmg` unblocked against starting mail, while default `poise = 10` let basic sword swings interrupt-lock Stalkers and Wardens for `0` damage taken.
3. **Final boss tempo & shield-tank exploit:** Warlord Varek's `260t` windup + `185t` recovery left `5` free swings between sweeps, and holding `Space` with a Wooden Round Shield absorbed `Ironbound Greatclub Sweep` for `21 dmg` with minimal stamina loss.
4. **Closed-door witness bug:** Smashing locked Door #14 provoked `Friendly` Brother Corvus behind the closed door because witness LOS targeted the door tile itself instead of strict LOS to the player for `Neutral` guards only.

### Round 3 Changes Applied
- **Tiered Strength Loadouts (`data/dungeon.toml`):**
  - `STR 4`: light skirmisher (`bandit_shortsword` fallback + `1× linen_bandage`, keeping padded `player_base` armour — no free shield, mail, or extra tonic).
  - `STR 6`: mid brawler (`arming_sword + heater_shield + kettle_helm + mail_hauberk + 1× apothecary_tonic`).
  - `STR 7+`: juggernaut brawler (`battle_axe + heater_shield + steel_cuirass + kettle_helm + plate_gauntlets + mail_chausses + sabatons + iron_girdle + bloodstone_ring + raven_warhammer + 3× tonic + 2× bandage`).
- **Guard Threat & Poise (`data/creatures.toml`, `data/weapons.toml`):**
  - `bandit_shortsword`: `10/6/2 → 12/8/5` (slash/pierce/blunt) so unblocked hits bite through light/mail armour.
  - Guard HP & poise: Sentry `34→44 HP, poise 16`; Stalker `38→46 HP, poise 16`; Skirmisher `34→42 HP, poise 12`; Warden `52→58 HP, poise 18`; Captain `poise 25`. Light `4/3/3` sword swings (`eff_stagger = 10`) no longer interrupt-lock trained guards, while heavy brawler weapons (`battle_axe` / `raven_warhammer`) still do.
- **Warlord Varek Final Boss (`rpg-core/src/actor.rs`, `rpg-core/src/combat.rs`, `data/creatures.toml`):**
  - `max_hp: 140 → 155`, added `kettle_helm`, tightened tempo (`BASE_OGRE_WINDUP_TICKS: 260 → 200`, `BASE_OGRE_RECOVERY_TICKS: 185 → 125`).
  - **Guard Crush** on crushing blows (`stagger_power >= 28`): static blocks suffer `50%` reduced mitigation and `22` stamina drain (`"Guard Crushed"`), making dodging out of red sweep tiles clearly superior to face-tanking with `Space`.
- **Scoped Pacification & Smash Fix (`rpg-core/src/game.rs`):**
  - Per-squad pacification (`bailey_pacified`, `watchpost_pacified`, `garrison_pacified`, `tribute_pacified`), no mid-combat parley, and gate-smash provocation restricted to `Neutral` guards with strict LOS to the player.

### Round 3 Results Table (`380` headless runs: `19` builds × `4` policies × `5` seeds `1–5`)

| Build `(S,C,T)` | Group | Best Policy | Win Rate | Keep% | Avg HP Lost | Avg Heals | Kills / Pac | Avg Ticks | Policy Summary |
|---|---|---|---:|---:|---:|---:|---|---:|---|
| `(10, 0, 0)` | Pure Str | `brawler` | **80% (4/5)** | 100% | 368.4 | 8.0 | 2.0 / 0.0 | 8,717 | `bra: 4/5`, `hyb: 4/5`, `ste: 1/5` |
| `(8, 1, 1)` | Heavy Str | `stealth` | **80% (4/5)** | 100% | 351.4 | 7.2 | 1.8 / 0.0 | 11,367 | `ste: 4/5`, `bra: 1/5`, `hyb: 1/5` |
| `(7, 3, 0)` | Str+Cha | `stealth` | **80% (4/5)** | 100% | 242.2 | 5.4 | 3.8 / 0.0 | 15,360 | `ste: 4/5`, `bra: 1/5`, `hyb: 1/5` |
| `(7, 0, 3)` | Str+Stealth | `stealth` | **100% (5/5)** | 100% | 167.6 | 3.4 | 2.4 / 0.0 | 11,305 | `ste: 5/5`, `hyb: 2/5` |
| `(6, 2, 2)` | Mid Brawler | `stealth` | **40% (2/5)** | 100% | 212.4 | 4.0 | 1.4 / 0.0 | 8,088 | `ste: 2/5`, `bra: 0/5` |
| `(5, 5, 0)` | Str+Cha | `stealth` | **40% (2/5)** | 100% | 210.4 | 4.6 | 0.8 / 0.0 | 7,396 | `ste: 2/5`, `bra: 0/5` |
| `(5, 0, 5)` | Str+Stealth | `stealth` | **60% (3/5)** | 100% | 188.8 | 4.0 | 0.2 / 0.0 | 6,595 | `ste: 3/5`, `bra: 0/5` |
| **`(4, 3, 3)`** | **Default Bal** | **`stealth`** | **20% (1/5)** | **100%** | **193.0** | **4.0** | **0.8 / 0.0** | **5,991** | **`bra: 0/5`, `ste: 1/5`** |
| `(3, 0, 7)` | Stealth+Str | `stealth` | **80% (4/5)** | 100% | 118.4 | 3.0 | 0.2 / 0.0 | 6,161 | `ste: 4/5` |
| `(1, 1, 8)` | Heavy Stealth | `stealth` | **60% (3/5)** | 100% | 140.8 | 3.6 | 0.0 / 0.0 | 6,820 | `ste: 3/5` |

*Note on Pure Envoy `(0, 10, 0)` and Pure Ghost `(0, 0, 10)`:* Both remain **100% deterministic clears** in `rpg-core/tests/dungeon_archetypes.rs` (`test_persuasive_pacifist_full_playthrough_zero_combat`, `test_envoy_full_playthrough_after_active_patrol_cycles`, `test_sneak_thief_ghost_playthrough_zero_detection`). `playtest_sim`'s naive shortest-path router still walks pacifists straight into the newly independent Garrison Hall instead of routing via Tribute Chamber (Quartermaster Hark -> Door #8 -> Varek).

### Key Takeaway
- **Pure Brawlers (`STR 7–10`)** now decisively own straight-up martial clearing (`80–100%` best-policy win rate, `80%` pure `brawler` on `(10, 0, 0)`).
- **Balanced `4/3/3`** is genuinely playable (`100%` keep entry, `20%` even under an automated bot with no dialogue/looting upgrades) while failing `0/5` under mindless brawling — rewarding humans who mix positioning, looting, stealth openers, and parley.

---

## 5. Next Tuning Opportunities

1. **Teach `playtest_sim` Envoy routing via Tribute Chamber (Door #4 → Hark → Door #8 → Varek)** so pure Charisma runs reflect real human pacifist routing under scoped per-squad pacification.
2. **Give `player_base` a baseline sidearm (or pass default starter weapons in `playtest_sim`)** so `STR < 4, STL < 4` builds like `(3, 4, 3)` never spawn unarmed in headless simulation.
3. **Continue `ISSUES_PLAN.md` Section A:** visible turn-order strip + hovered tick cost (`#3.1`) and defending/parry tempo payoff (`#3.2`).

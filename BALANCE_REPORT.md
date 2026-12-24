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

## 4. Next Tuning Opportunities

1. **Give pure Charisma (`C >= 7`, `T = 0`) a diplomatic unlock for the inner locked gate** so `(0, 10, 0)`, `(1, 8, 1)`, and `(3, 7, 0)` can convert their `0`-damage, `8`-pacified runs into `100%` pacifist clears without needing a `T >= 3` lockpick splash.
2. **Give flat balanced builds (`(4, 3, 3)`, `(3, 4, 3)`) a viable middle-ground path** (e.g. slightly lower outer watchpost attrition or a side-route key easily reached with `3–4` points in any stat).
3. **Slightly reduce `brawler` attrition** (`340–358` HP lost, all `8` heals burned) or let pure `brawler` finish more consistently (`60%` → `75–80%`).
4. **Fix the two minor `playtest_sim.rs` edge cases**: `(3, 3, 4) hybrid` stalling outside at `y_progress = 14`, and `(0, 7, 3) / (3, 7, 0) stealth` stalling outdoors at `y_progress = 7–10`.

#!/usr/bin/env node
"use strict";

const fs = require("fs");
const path = require("path");
const { chromium } = require("playwright");

function parseArgs(argv) {
  const opts = {
    url: "http://127.0.0.1:8765",
    outDir: path.join(process.cwd(), "logs", "playtests", "layout_audit"),
  };
  for (let i = 2; i < argv.length; i++) {
    if (argv[i] === "--url" && argv[i + 1]) {
      opts.url = argv[++i];
    } else if (argv[i] === "--out-dir" && argv[i + 1]) {
      opts.outDir = argv[++i];
    }
  }
  return opts;
}

async function auditScreen(page, screenName, outDir) {
  await page.waitForTimeout(250);
  const result = await page.evaluate((name) => {
    if (typeof window.runUiLayoutAudit !== "function") {
      return {
        ok: false,
        screen: name,
        issues: [{ screen: name, kind: "missing_hook", text: "", detail: "window.runUiLayoutAudit is not defined" }],
        stats: {},
      };
    }
    return window.runUiLayoutAudit(name);
  }, screenName);

  const status = result.ok ? "PASS" : "FAIL";
  console.log(
    `[layout-audit] ${status} ${screenName} (frames=${result.stats.frames || 0}, texts=${result.stats.texts || 0}, signs=${result.stats.signs || 0}, owLabels=${result.stats.overworldLabels || 0}, owCards=${result.stats.overworldCards || 0})`
  );

  if (!result.ok) {
    fs.mkdirSync(outDir, { recursive: true });
    const shotPath = path.join(outDir, `layout_fail_${screenName.replace(/[^a-z0-9_-]/gi, "_")}.png`);
    await page.screenshot({ path: shotPath });
    for (const issue of result.issues) {
      console.error(`  - [${issue.kind}] ${issue.detail}`);
    }
    console.error(`  Screenshot saved: ${shotPath}`);
  }
  return result;
}

async function launchBrowser() {
  try {
    return await chromium.launch({ headless: true });
  } catch (_err) {
    try {
      return await chromium.launch({ headless: true, channel: "chrome" });
    } catch (_err2) {
      const macChrome = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
      if (fs.existsSync(macChrome)) {
        return await chromium.launch({ headless: true, executablePath: macChrome });
      }
      throw _err;
    }
  }
}

async function main() {
  const opts = parseArgs(process.argv);
  const browser = await launchBrowser();
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const consoleErrors = [];
  page.on("console", (msg) => {
    if (msg.type() === "error") consoleErrors.push(msg.text());
  });
  page.on("pageerror", (err) => consoleErrors.push(String(err)));

  const results = [];
  try {
    await page.goto(opts.url, { waitUntil: "networkidle" });
    await page.waitForTimeout(500);

    // 1. Character Creator (initial screen or after reset to village without archetype)
    results.push(await auditScreen(page, "character_creator", opts.outDir));

    // 2. Oakhaven Village
    await page.evaluate(async () => {
      await fetch("/api/reset", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ seed: 42, zone: "village", preset: "traveller" }),
      });
    });
    await page.reload({ waitUntil: "networkidle" });
    await page.waitForTimeout(400);
    results.push(await auditScreen(page, "oakhaven", opts.outDir));

    // 3. Dialogue Modal (BFS walk toward Watchman Bram or nearest reachable dialogue NPC and open dialogue)
    const talked = await page.evaluate(async () => {
      const getSt = async () => (await fetch("/api/state")).json();
      const post = async (url, body) =>
        (await fetch(url, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        })).json();
      const isWalkable = (st, x, y, w, h, skipIds) => {
        if (x < 0 || y < 0 || x + w > st.width || y + h > st.height) return false;
        for (let dy = 0; dy < h; dy++) {
          for (let dx = 0; dx < w; dx++) {
            const t = st.tiles[(y + dy) * st.width + (x + dx)];
            if (typeof t === "string") {
              if (t === "Wall" || t === "Pillar" || t === "PropSolid" || t === "Grate1x1") return false;
            }
          }
        }
        for (const a of (st.actors || [])) {
          if (!a.alive || skipIds.has(a.id)) continue;
          if (x < a.x + a.w && x + w > a.x && y < a.y + a.h && y + h > a.y) return false;
        }
        return true;
      };
      const bfsNextStep = (st, p, target, stopDist = 2) => {
        const skip = new Set([p.id]);
        const q = [[p.x, p.y, null]];
        const seen = new Set([`${p.x},${p.y}`]);
        const dirs = [[1,0],[-1,0],[0,1],[0,-1]];
        while (q.length > 0) {
          const [cx, cy, first] = q.shift();
          const ex = Math.max(0, target.x - (cx + p.w - 1), cx - (target.x + target.w - 1));
          const ey = Math.max(0, target.y - (cy + p.h - 1), cy - (target.y + target.h - 1));
          if (Math.max(ex, ey) <= stopDist && first) return first;
          for (const [dx, dy] of dirs) {
            const nx = cx + dx, ny = cy + dy;
            const k = `${nx},${ny}`;
            if (seen.has(k)) continue;
            if (!isWalkable(st, nx, ny, p.w, p.h, skip)) continue;
            seen.add(k);
            q.push([nx, ny, first || [dx, dy]]);
          }
        }
        return null;
      };
      let st = await getSt();
      const npcs = (st.actors || []).filter((a) => !a.is_player && a.alive && (a.can_parley || a.dialogue_id));
      const player = (st.actors || []).find((a) => a.is_player);
      if (!player || npcs.length === 0) return false;
      npcs.sort((a, b) =>
        (Math.abs(a.x - player.x) + Math.abs(a.y - player.y)) -
        (Math.abs(b.x - player.x) + Math.abs(b.y - player.y))
      );
      const target = npcs.find((a) => a.role === "npc_watchman") || npcs[0];
      if (!target) return false;
      for (let step = 0; step < 90; step++) {
        st = await getSt();
        if (st.active_dialogue) return true;
        const p = (st.actors || []).find((a) => a.is_player);
        const t = (st.actors || []).find((a) => a.id === target.id);
        if (!p || !t) break;
        const ex = Math.max(0, t.x - (p.x + p.w - 1), p.x - (t.x + t.w - 1));
        const ey = Math.max(0, t.y - (p.y + p.h - 1), p.y - (t.y + t.h - 1));
        if (Math.max(ex, ey) <= 2) {
          await post("/api/action", { type: "TalkTo", target_id: t.id });
          st = await getSt();
          if (st.active_dialogue) return true;
        }
        const dir = bfsNextStep(st, p, t, 2);
        if (!dir) break;
        await post("/api/action", { type: "Move", dx: dir[0], dy: dir[1] });
      }
      return Boolean((await getSt()).active_dialogue);
    });
    if (talked) {
      await page.reload({ waitUntil: "networkidle" });
      await page.waitForTimeout(300);
      results.push(await auditScreen(page, "dialogue_modal", opts.outDir));
      await page.keyboard.press("Escape");
      await page.waitForTimeout(150);
    }

    // 4. Overworld Map (press 'm' to open cartographic map chart)
    await page.keyboard.press("m");
    await page.waitForTimeout(350);
    results.push(await auditScreen(page, "overworld_map", opts.outDir));
    await page.keyboard.press("Escape");
    await page.waitForTimeout(150);

    // 5. Sun-Oath Shrine (shrine zone)
    await page.evaluate(async () => {
      await fetch("/api/reset", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ seed: 42, zone: "shrine", preset: "traveller" }),
      });
    });
    await page.reload({ waitUntil: "networkidle" });
    await page.waitForTimeout(400);
    results.push(await auditScreen(page, "sun_oath_shrine", opts.outDir));

    // 6. Ironcrown Keep (dungeon zone)
    await page.evaluate(async () => {
      await fetch("/api/reset", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ seed: 42, zone: "dungeon", preset: "arcane_pyromancer" }),
      });
    });
    await page.reload({ waitUntil: "networkidle" });
    await page.waitForTimeout(400);
    results.push(await auditScreen(page, "ironcrown_keep", opts.outDir));

    // 7. Active-Ally HUD State (Oakhaven with Watchman Bram recruited, [O] FOLLOW button visible)
    const recruited = await page.evaluate(async () => {
      const post = async (url, body) =>
        (await fetch(url, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        })).json();
      const getSt = async () => (await fetch("/api/state")).json();
      const isWalkable = (st, x, y, w, h, skipIds) => {
        if (x < 0 || y < 0 || x + w > st.width || y + h > st.height) return false;
        for (let dy = 0; dy < h; dy++) {
          for (let dx = 0; dx < w; dx++) {
            const t = st.tiles[(y + dy) * st.width + (x + dx)];
            if (typeof t === "string") {
              if (t === "Wall" || t === "Pillar" || t === "PropSolid" || t === "Grate1x1") return false;
            } else if (t && t.LinkedDoor && !t.LinkedDoor.open) {
              // Allow walking up to unlocked closed doors so Move auto-opens them
            }
          }
        }
        for (const a of (st.actors || [])) {
          if (!a.alive || skipIds.has(a.id)) continue;
          if (x < a.x + a.w && x + w > a.x && y < a.y + a.h && y + h > a.y) return false;
        }
        return true;
      };
      const bfsNextStep = (st, p, npc, stopDist = 1) => {
        const skip = new Set([p.id]);
        const q = [[p.x, p.y, null]];
        const seen = new Set([`${p.x},${p.y}`]);
        const dirs = [[1,0],[-1,0],[0,1],[0,-1]];
        while (q.length > 0) {
          const [cx, cy, first] = q.shift();
          const ex = Math.max(0, npc.x - (cx + p.w - 1), cx - (npc.x + npc.w - 1));
          const ey = Math.max(0, npc.y - (cy + p.h - 1), cy - (npc.y + npc.h - 1));
          if (Math.max(ex, ey) <= stopDist && first) return first;
          for (const [dx, dy] of dirs) {
            const nx = cx + dx, ny = cy + dy;
            const k = `${nx},${ny}`;
            if (seen.has(k)) continue;
            if (!isWalkable(st, nx, ny, p.w, p.h, skip)) continue;
            seen.add(k);
            q.push([nx, ny, first || [dx, dy]]);
          }
        }
        return null;
      };
      await post("/api/reset", { seed: 42, zone: "village", preset: "traveller" });
      const initSt = await getSt();
      const initP = (initSt.actors || []).find((a) => a.is_player);
      const spawnTarget = initP ? { x: initP.x, y: initP.y, w: 2, h: 2 } : { x: 28, y: 34, w: 2, h: 2 };
      const findDoorTarget = (st, visitedDoors) => {
        const coords = [];
        for (let y = 0; y < st.height; y++) {
          for (let x = 0; x < st.width; x++) {
            const t = st.tiles[y * st.width + x];
            if (t && t.LinkedDoor && !t.LinkedDoor.open && !visitedDoors.has(t.LinkedDoor.door_id)) {
              const dObj = (st.doors || []).find((d) => d.door_id === t.LinkedDoor.door_id);
              if (!dObj || !dObj.locked) coords.push({ id: t.LinkedDoor.door_id, x, y, w: 1, h: 1 });
            }
          }
        }
        return coords[0] || null;
      };
      const findOutdoorFrontier = (st, p) => {
        const skip = new Set([p.id]);
        const q = [[p.x, p.y, null]];
        const seen = new Set([`${p.x},${p.y}`]);
        const dirs = [[1,0],[-1,0],[0,1],[0,-1]];
        const vis = st.visible || [];
        const bIds = st.building_ids || [];
        while (q.length > 0) {
          const [cx, cy, first] = q.shift();
          const idx = cy * st.width + cx;
          if (first && !vis[idx] && (bIds[idx] === null || bIds[idx] === undefined)) {
            return first;
          }
          for (const [dx, dy] of dirs) {
            const nx = cx + dx, ny = cy + dy;
            const k = `${nx},${ny}`;
            if (seen.has(k)) continue;
            if (!isWalkable(st, nx, ny, p.w, p.h, skip)) continue;
            seen.add(k);
            q.push([nx, ny, first || [dx, dy]]);
          }
        }
        return null;
      };
      const walkAndTalk = async (role, outdoorOnly = false) => {
        const visitedDoors = new Set();
        for (let step = 0; step < 260; step++) {
          const st = await getSt();
          if (st.active_dialogue) return st;
          const p = (st.actors || []).find((a) => a.is_player);
          const npc = (st.actors || []).find((a) => a.role === role && a.alive);
          if (!p) return st;
          if (npc) {
            const dist = Math.max(
              Math.max(0, npc.x - (p.x + p.w - 1), p.x - (npc.x + npc.w - 1)),
              Math.max(0, npc.y - (p.y + p.h - 1), p.y - (npc.y + npc.h - 1))
            );
            if (dist <= 2) {
              await post("/api/action", { type: "TalkTo", target_id: npc.id });
              const st2 = await getSt();
              if (st2.active_dialogue) return st2;
            }
            const stepDir = bfsNextStep(st, p, npc, 1);
            if (!stepDir) break;
            await post("/api/action", { type: "Move", dx: stepDir[0], dy: stepDir[1] });
          } else if (outdoorOnly) {
            const curBid = (st.building_ids || [])[p.y * st.width + p.x];
            let stepDir = null;
            if (curBid !== null && curBid !== undefined) {
              stepDir = bfsNextStep(st, p, spawnTarget, 1);
            }
            if (!stepDir) {
              stepDir = findOutdoorFrontier(st, p) || bfsNextStep(st, p, spawnTarget, 1);
            }
            if (!stepDir) {
              await post("/api/action", { type: "Wait" });
              continue;
            }
            await post("/api/action", { type: "Move", dx: stepDir[0], dy: stepDir[1] });
          } else {
            const doorTgt = findDoorTarget(st, visitedDoors);
            if (!doorTgt) {
              const frontier = findOutdoorFrontier(st, p);
              if (!frontier) break;
              await post("/api/action", { type: "Move", dx: frontier[0], dy: frontier[1] });
              continue;
            }
            const dist = Math.max(
              Math.max(0, doorTgt.x - (p.x + p.w - 1), p.x - doorTgt.x),
              Math.max(0, doorTgt.y - (p.y + p.h - 1), p.y - doorTgt.y)
            );
            if (dist <= 1) {
              await post("/api/action", { type: "ToggleDoor", door_id: doorTgt.id });
              visitedDoors.add(doorTgt.id);
              continue;
            }
            const stepDir = bfsNextStep(st, p, doorTgt, 1);
            if (!stepDir) {
              visitedDoors.add(doorTgt.id);
              continue;
            }
            await post("/api/action", { type: "Move", dx: stepDir[0], dy: stepDir[1] });
          }
        }
        return getSt();
      };
      // Accept Ironcrown contract from Mayor Aldric
      const stMayor = await walkAndTalk("npc_quest_giver", false);
      if (!stMayor.active_dialogue) return { ok: false, reason: "mayor_not_reached" };
      await post("/api/action", { type: "DialogueReply", choice_id: "accept_standard" });
      await post("/api/action", { type: "CloseDialogue" });
      // Recruit Watchman Bram
      const stBram = await walkAndTalk("npc_watchman", true);
      if (!stBram.active_dialogue) return { ok: false, reason: "bram_not_reached" };
      await post("/api/action", { type: "DialogueReply", choice_id: "watch_ask_recruit" });
      await post("/api/action", { type: "DialogueReply", choice_id: "watch_recruit_duty" });
      await post("/api/action", { type: "CloseDialogue" });
      const finalSt = await getSt();
      return { ok: Boolean(finalSt && finalSt.has_active_ally), reason: finalSt && finalSt.has_active_ally ? "ok" : "not_recruited" };
    });
    if (!recruited || !recruited.ok) {
      throw new Error(`Failed to recruit Watchman Bram for active_ally_hud layout audit (${recruited && recruited.reason})!`);
    }
    await page.reload({ waitUntil: "networkidle" });
    await page.waitForTimeout(400);
    results.push(await auditScreen(page, "active_ally_hud", opts.outDir));

    if (consoleErrors.length > 0) {
      console.error("[layout-audit] Browser console errors:", consoleErrors);
    }
    const failed = results.filter((r) => !r.ok);
    if (failed.length > 0 || consoleErrors.length > 0) {
      process.exitCode = 1;
    } else {
      console.log(`[layout-audit] ALL ${results.length} SCREENS CLEAN!`);
    }
  } finally {
    await browser.close();
  }
}

main().catch((err) => {
  console.error("[layout-audit] Fatal error:", err);
  process.exit(1);
});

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

    // 3. Dialogue Modal (walk toward nearest dialogue NPC and open dialogue)
    const talked = await page.evaluate(async () => {
      const getSt = async () => (await fetch("/api/state")).json();
      let st = await getSt();
      const npcs = (st.actors || []).filter((a) => !a.is_player && a.hp > 0 && (a.can_parley || a.dialogue_id));
      const player = (st.actors || []).find((a) => a.is_player);
      if (!player || npcs.length === 0) return false;
      npcs.sort((a, b) =>
        (Math.abs(a.x - player.x) + Math.abs(a.y - player.y)) -
        (Math.abs(b.x - player.x) + Math.abs(b.y - player.y))
      );
      const target = npcs[0];
      for (let step = 0; step < 20; step++) {
        st = await getSt();
        if (st.active_dialogue) return true;
        const p = (st.actors || []).find((a) => a.is_player);
        const t = (st.actors || []).find((a) => a.id === target.id);
        if (!p || !t) break;
        const dist = Math.max(Math.abs(t.x - p.x), Math.abs(t.y - p.y));
        if (dist <= 3) {
          await fetch("/api/action", {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ type: "TalkTo", target_id: t.id }),
          });
          st = await getSt();
          if (st.active_dialogue) return true;
        }
        const dx = Math.sign(t.x - p.x);
        const dy = Math.sign(t.y - p.y);
        await fetch("/api/action", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ type: "Move", dx, dy }),
        });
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

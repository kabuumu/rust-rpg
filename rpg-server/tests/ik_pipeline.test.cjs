const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const root = path.resolve(__dirname, "../..");
const bakerSrc = fs.readFileSync(path.join(root, "rpg-server/src/sprite_baker.js"), "utf8");
const tileMarker = "  class TileModelRegistry";
const ctx = { window: {} };
vm.runInNewContext(
  bakerSrc.slice(0, bakerSrc.indexOf(tileMarker)) +
    "globalThis.rig = { compileBlueprint, blendPoses, evaluateBoneMatrices, mat4Identity };\n})();",
  ctx
);
const { compileBlueprint, blendPoses, evaluateBoneMatrices, mat4Identity } = ctx.rig;

test("every weapon declares an attack_style and its item model a tip_anchor", () => {
  const weaponsToml = fs.readFileSync(path.join(root, "data/weapons.toml"), "utf8");
  const blocks = weaponsToml.split("[[weapons]]").slice(1);
  assert.ok(blocks.length >= 6);
  for (const block of blocks) {
    const id = (block.match(/^id = "([^"]*)"/m) || [])[1];
    const style = (block.match(/^attack_style = "([^"]*)"/m) || [])[1];
    const sil = (block.match(/^silhouette = "([^"]*)"/m) || [])[1];
    assert.ok(style, `weapon ${id} missing attack_style`);
    const itemBp = JSON.parse(fs.readFileSync(path.join(root, `data/item_models/${sil}.json`), "utf8"));
    assert.ok(Array.isArray(itemBp.tip_anchor) && itemBp.tip_anchor.length === 3, `item_model ${sil} missing tip_anchor`);
    assert.ok(
      (Array.isArray(itemBp.grip_anchor) && itemBp.grip_anchor.length === 3) ||
        (Array.isArray(itemBp.grip_offset) && itemBp.grip_offset.length === 3),
      `item_model ${sil} missing grip_anchor/grip_offset`
    );
  }
});

test("door leaves rotate on their hinge between closed and open states", () => {
  const door = compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, "data/tile_models/door_double_wood.json"), "utf8")));
  const leafYaw = (stateName, t = null) => {
    const poseOf = (name) => door.poses[door.states[name].pose];
    const pose = t === null
      ? blendPoses(door, poseOf(stateName), poseOf(stateName), 0, null)
      : blendPoses(door, poseOf("closed"), poseOf("open"), t, null);
    const mats = evaluateBoneMatrices(door, pose, mat4Identity());
    return door.sortedBones.filter((bone) => bone.parent).map((bone) => {
      const m = mats.get(bone.id);
      return Math.atan2(m[8], m[10]) * 180 / Math.PI;
    });
  };
  const closed = leafYaw("closed");
  const open = leafYaw("open");
  const half = leafYaw(null, 0.5);
  assert.ok(closed.length >= 2);
  closed.forEach((yaw, i) => {
    assert.ok(Math.abs(open[i] - yaw) >= 60, `leaf ${i} swing ${open[i] - yaw}`);
    assert.ok(Math.abs(half[i] - yaw) > 20 && Math.abs(half[i] - yaw) < Math.abs(open[i] - yaw), `leaf ${i} eases`);
  });
});

test("asset_manifest.json maps every droppable weapon to a valid asset-forge recipe", () => {
  const manifest = JSON.parse(fs.readFileSync(path.join(root, "data/asset_manifest.json"), "utf8"));
  const wMap = manifest.weapons_by_silhouette || {};
  const weaponsToml = fs.readFileSync(path.join(root, "data/weapons.toml"), "utf8");
  const blocks = weaponsToml.split("[[weapons]]").slice(1);

  const seenUrls = new Map();
  for (const [sil, entry] of Object.entries(wMap)) {
    assert.ok(
      entry.url.startsWith("/api/forge/item/") && entry.url.endsWith(".glb"),
      `Weapon ${sil} must reference /api/forge/item/*.glb, got ${entry.url}`
    );
    const id = entry.url.slice("/api/forge/item/".length, -4);
    const recipePath = path.join(root, "asset-forge/recipes/items", `${id}.toml`);
    assert.ok(fs.existsSync(recipePath), `Missing asset-forge item recipe for ${sil}: ${recipePath}`);
    const recipeText = fs.readFileSync(recipePath, "utf8");
    assert.ok(recipeText.includes("[[parts]]"), `Forge item ${id} must define [[parts]]`);
    assert.ok(recipeText.includes("[contact]"), `Forge item ${id} must define [contact]`);
    assert.ok(!seenUrls.has(entry.url), `Duplicate weapon GLB ${entry.url} for ${sil} and ${seenUrls.get(entry.url)}`);
    seenUrls.set(entry.url, sil);
  }

  for (const block of blocks) {
    const id = (block.match(/^id = "([^"]*)"/m) || [])[1];
    const sil = (block.match(/^silhouette = "([^"]*)"/m) || [])[1];
    const droppable = !/^droppable = false/m.test(block);
    if (droppable) {
      assert.ok(wMap[sil], `Droppable weapon ${id} silhouette "${sil}" missing from data/asset_manifest.json`);
    }
  }
});

test("asset-forge GLB embedded clips and tagged modular armour slots toggle cleanly", () => {
  const ql = require("../src/quaternius_loader.js");
  const mgr = new ql.QuaterniusAssetManager();
  mgr.ready = true;
  mgr.manifest = {
    player: {
      model_id: "human",
      url: "/api/forge/creature/human_fighter.glb",
      layer_mode: "tagged",
      hand_r: "weapon_main",
      hand_l: "weapon_off",
      scale_mult: 1.0,
      tint: [255, 255, 255],
      attach_weapons: false,
    },
  };

  const mockModel = {
    url: "/api/forge/creature/human_fighter.glb",
    nodes: [
      { idx: 0, name: "human_fighter", translation: [0, 0, 0], rotation: [0, 0, 0, 1], scale: [1, 1, 1], children: [1], parent: -1 },
      { idx: 1, name: "torso_0", translation: [0, 0.9, 0], rotation: [0, 0, 0, 1], scale: [1, 1, 1], children: [], parent: 0 },
    ],
    sceneRoots: [0],
    skin: {
      joints: [{ index: 0, nodeIdx: 1, name: "torso_0", ibm: ql.mat4Identity(), restPos: [0, 0.9, 0] }],
      jointByName: new Map(),
    },
    primitives: [
      { nodeName: "human_fighter", nodeKind: "root", layerTag: null, isSkinned: true, metalness: 0.0 },
      { nodeName: "armour_Head", nodeKind: "armour", layerTag: "Head", isSkinned: true, metalness: 0.2 },
      { nodeName: "armour_Torso", nodeKind: "armour", layerTag: "Torso", isSkinned: true, metalness: 0.2 },
      { nodeName: "armour_Cloak", nodeKind: "armour", layerTag: "Cloak", isSkinned: true, metalness: 0.0 },
    ],
    embeddedClips: new Map([
      ["Idle", { name: "Idle", duration: 1.0, tracks: new Map([["torso_0", { translation: { times: new Float32Array([0, 1]), values: new Float32Array([0, 0.9, 0, 0, 0.95, 0]) } }]]) }],
      ["Attack", { name: "Attack", duration: 0.9, tracks: new Map([["torso_0", { translation: { times: new Float32Array([0, 0.9]), values: new Float32Array([0, 0.9, 0, 0, 0.85, 0.25]) } }]]) }],
      ["Hit", { name: "Hit", duration: 0.6, tracks: new Map() }],
      ["Death", { name: "Death", duration: 0.8, tracks: new Map() }],
    ]),
    minY: 0,
    maxY: 1.7,
    height: 1.7,
    pelvisHeight: 0.9,
  };
  mgr.models.set(mockModel.url, mockModel);

  const nakedDraws = mgr.buildActorDraws(
    { is_player: true, facing: [0, 1], visual_armour: [], visual_cloak: null },
    ql.mat4Identity(),
    1.0,
    { animType: "idle", timeSec: 0.5 }
  );
  assert.strictEqual(nakedDraws.length, 1, "Naked actor should draw only base body mesh");

  const partialDraws = mgr.buildActorDraws(
    {
      is_player: true,
      facing: [0, 1],
      visual_armour: [{ zone: "Head", color_rgb: [180, 185, 195], metalness: 0.7 }],
      visual_cloak: { color_rgb: [60, 95, 130], metalness: 0.0 },
    },
    ql.mat4Identity(),
    1.0,
    { animType: "attack", animProgress: 0.5 }
  );
  const tagsDrawn = partialDraws.map((d) => d.prim.layerTag);
  assert.deepStrictEqual(tagsDrawn, [null, "Head", "Cloak"], "Only equipped armour slots should render");

  const atkPose = mgr.evaluatePose(mockModel, "Attack", 0.9, false);
  const torsoMat = atkPose.nodeWorldMats.get("torso_0");
  assert.ok(Math.abs(torsoMat[14] - 0.25) < 1e-4, `Embedded translation track not applied: z=${torsoMat[14]}`);
});

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");

const root = path.resolve(__dirname, "../..");
const glbDir = process.env.FORGE_GLB_DIR || path.join(root, "asset-forge/dist/creatures");
const ragdoll = require("../src/ragdoll_physics.js");
const ql = require("../src/quaternius_loader.js");

function makeOpenRoomState(w = 30, h = 30) {
  const tiles = new Array(w * h).fill("Floor");
  for (let x = 0; x < w; x++) {
    tiles[x] = "Wall";
    tiles[(h - 1) * w + x] = "Wall";
  }
  for (let y = 0; y < h; y++) {
    tiles[y * w] = "Wall";
    tiles[y * w + (w - 1)] = "Wall";
  }
  return { seed: 42, zone_id: "Dungeon", width: w, height: h, tiles };
}

function loadGlbSkeleton(fullPath) {
  const buf = fs.readFileSync(fullPath);
  const jsonLen = buf.readUInt32LE(12);
  const gltf = JSON.parse(buf.toString("utf8", 20, 20 + jsonLen));
  const binStart = 20 + jsonLen + 8;
  const binBuf = buf.buffer.slice(buf.byteOffset + binStart, buf.byteOffset + buf.byteLength);

  const readAcc = (idx) => {
    const acc = gltf.accessors[idx];
    const bv = gltf.bufferViews[acc.bufferView];
    const tc = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT4: 16 }[acc.type];
    const cs = { 5121: 1, 5123: 2, 5125: 4, 5126: 4 }[acc.componentType];
    const off = (bv.byteOffset || 0) + (acc.byteOffset || 0);
    const stride = bv.byteStride && bv.byteStride > 0 ? bv.byteStride : tc * cs;
    const dv = new DataView(binBuf);
    const out = new Float32Array(acc.count * tc);
    for (let i = 0; i < acc.count; i++) {
      for (let k = 0; k < tc; k++) {
        const p = off + i * stride + k * cs;
        if (acc.componentType === 5126) out[i * tc + k] = dv.getFloat32(p, true);
        else if (acc.componentType === 5123) out[i * tc + k] = dv.getUint16(p, true);
        else if (acc.componentType === 5121) out[i * tc + k] = dv.getUint8(p);
      }
    }
    return out;
  };

  const nodes = (gltf.nodes || []).map((n, idx) => ({
    idx,
    name: n.name || `node_${idx}`,
    translation: n.translation ? [...n.translation] : [0, 0, 0],
    rotation: n.rotation ? [...n.rotation] : [0, 0, 0, 1],
    scale: n.scale ? [...n.scale] : [1, 1, 1],
    children: n.children ? [...n.children] : [],
    parent: -1,
    extras: n.extras || null,
  }));
  for (const n of nodes) {
    for (const c of n.children) if (nodes[c]) nodes[c].parent = n.idx;
  }
  const restWorld = new Array(nodes.length);
  const visit = (idx, pm) => {
    const n = nodes[idx];
    const w = ql.mat4Mul(pm, ql.mat4FromTRS(n.translation, n.rotation, n.scale));
    restWorld[idx] = w;
    for (const c of n.children) visit(c, w);
  };
  const sceneRoots = (gltf.scenes && gltf.scenes[gltf.scene || 0]?.nodes) || [];
  for (const r of sceneRoots) visit(r, ql.mat4Identity());

  const sDef = gltf.skins[0];
  const ibmAll = readAcc(sDef.inverseBindMatrices);
  const jointNodeSet = new Set(sDef.joints);
  const joints = sDef.joints.map((nodeIdx, ji) => {
    const rw = restWorld[nodeIdx] || ql.mat4Identity();
    const n = nodes[nodeIdx];
    let pIdx = n ? n.parent : -1;
    while (pIdx >= 0 && !jointNodeSet.has(pIdx)) pIdx = nodes[pIdx] ? nodes[pIdx].parent : -1;
    return {
      index: ji,
      nodeIdx,
      name: n ? n.name : `joint_${ji}`,
      ibm: ibmAll.slice(ji * 16, ji * 16 + 16),
      parentJointName: pIdx >= 0 && nodes[pIdx] ? nodes[pIdx].name : null,
      restPos: [rw[12], rw[13], rw[14]],
    };
  });
  const nodeWorldMats = new Map();
  for (const n of nodes) nodeWorldMats.set(n.name, restWorld[n.idx] || ql.mat4Identity());
  return {
    nodes,
    sceneRoots,
    height: 1.74,
    skin: { joints, jointByName: new Map(joints.map((j) => [j.name, j])) },
    pose: { nodeWorldMats },
  };
}

function buildGltfRagdoll(glbName, opts) {
  const skel = loadGlbSkeleton(path.join(glbDir, `${glbName}.glb`));
  const modelMat0 = ql.mat4Translate(ql.mat4Identity(), opts.x ?? 10, 0.016, opts.z ?? 10);
  const mgr = new ragdoll.RagdollManager();
  const actor = {
    id: opts.actorId ?? 101,
    mass_kg: opts.massKg ?? 75,
    death_info: {
      death_tick: opts.deathTick ?? 100,
      impact_tick: opts.impactTick ?? 140,
      impulse_dir: opts.dir ?? [1, 0],
      impact_force: opts.force ?? 3.2,
      hit_zone: opts.hitZone ?? "Torso",
    },
  };
  const inst = mgr.ensureForGltf(actor, skel, modelMat0, skel.pose, opts.state || makeOpenRoomState(), {
    fastForward: !!opts.fastForward,
  });
  return { inst, skel, modelMat0 };
}

test("ragdoll preserves exact t=0 bone continuity before stepping", () => {
  const { inst, skel, modelMat0 } = buildGltfRagdoll("human_fighter", {
    force: 12.0,
    massKg: 75,
    fastForward: false,
  });
  assert.ok(inst.simBodies.length >= 4, "ragdoll creates rigid bodies");
  for (const j of skel.skin.joints) {
    const expected = ql.mat4Mul(modelMat0, skel.pose.nodeWorldMats.get(j.name));
    const actual = inst.worldMatsById.get(j.name);
    assert.ok(actual, `missing bone ${j.name}`);
    const err = Math.hypot(actual[12] - expected[12], actual[13] - expected[13], actual[14] - expected[14]);
    assert.ok(err < 1e-3, `bone ${j.name} drifted at t=0 by ${err}`);
  }
});

test("warhammer knocks enemies dramatically further than sword and dagger", () => {
  const dagger = buildGltfRagdoll("human_fighter", { actorId: 1, force: 2.2, massKg: 75, fastForward: true }).inst;
  const sword = buildGltfRagdoll("human_fighter", { actorId: 2, force: 6.4, massKg: 75, fastForward: true }).inst;
  const warhammer = buildGltfRagdoll("human_fighter", { actorId: 3, force: 17.5, massKg: 75, fastForward: true }).inst;

  const dDagger = dagger.getDisplacementXZ();
  const dSword = sword.getDisplacementXZ();
  const dHammer = warhammer.getDisplacementXZ();

  assert.ok(dagger.settled && sword.settled && warhammer.settled, "all ragdolls settle");
  assert.ok(
    dHammer > dSword * 1.45 && dHammer > dDagger * 2.0,
    `expected hammer (${dHammer.toFixed(2)}) >> sword (${dSword.toFixed(2)}) > dagger (${dDagger.toFixed(2)})`
  );
  assert.ok(dHammer >= 2.2, `warhammer displacement too small: ${dHammer.toFixed(2)}`);
});

test("lighter creatures launch further than heavy bosses under the same weapon force", () => {
  const rat = buildGltfRagdoll("rat", { actorId: 10, force: 14.0, massKg: 8, fastForward: true }).inst;
  const human = buildGltfRagdoll("human_fighter", { actorId: 11, force: 14.0, massKg: 78, fastForward: true }).inst;
  const ogre = buildGltfRagdoll("asymmetric_brute", { actorId: 12, force: 14.0, massKg: 340, fastForward: true }).inst;

  const dRat = rat.getDisplacementXZ();
  const dHuman = human.getDisplacementXZ();
  const dOgre = ogre.getDisplacementXZ();
  assert.ok(
    dRat > dHuman && dHuman > dOgre,
    `expected rat (${dRat.toFixed(2)}) > human (${dHuman.toFixed(2)}) > ogre (${dOgre.toFixed(2)})`
  );
});

test("high-force ragdoll collides cleanly with dungeon walls without tunneling", () => {
  const state = makeOpenRoomState(30, 30);
  for (let y = 5; y <= 15; y++) state.tiles[y * state.width + 13] = "Wall";

  const { inst } = buildGltfRagdoll("human_fighter", {
    actorId: 20,
    x: 11.5,
    z: 10.5,
    dir: [1, 0],
    force: 22.0,
    massKg: 70,
    state,
    fastForward: true,
  });

  assert.ok(inst.settled, "wall-impact ragdoll settles");
  for (const entry of inst.simBodies) {
    assert.ok(
      entry.body.position.x < 13.05,
      `body ${entry.nodeId} tunneled past wall at x=13: x=${entry.body.position.x.toFixed(3)}`
    );
    assert.ok(
      entry.body.position.y >= -0.02,
      `body ${entry.nodeId} sank below floor: y=${entry.body.position.y.toFixed(3)}`
    );
  }
});

test("all active asset-forge GLB creatures produce finite settled ragdolls deterministically", () => {
  for (const [glbName, massKg] of [
    ["human_fighter", 75],
    ["goblin", 42],
    ["rat", 8],
    ["asymmetric_brute", 340],
  ]) {
    const a = buildGltfRagdoll(glbName, { actorId: 55, deathTick: 200, force: 14.0, massKg, fastForward: true }).inst;
    const b = buildGltfRagdoll(glbName, { actorId: 55, deathTick: 200, force: 14.0, massKg, fastForward: true }).inst;
    assert.ok(a.settled, `${glbName} ragdoll must settle`);
    assert.ok(a.simBodies.length >= 2 && a.simBodies.length <= 15, `${glbName} body count ${a.simBodies.length}`);
    assert.ok(Array.from(a.jointMats).every(Number.isFinite), `${glbName} jointMats finite`);
    assert.deepEqual(a.getRootWorldPos(), b.getRootWorldPos(), `${glbName} ragdoll determinism`);
  }
});

test("survivable Guard-Crush Wall-Slam ragdoll bounds to landing tile, blends smoothly into Prone, and releases on StandUp", () => {
  const solver = require("../src/swordplay_solver.js");
  const model = loadGlbSkeleton(path.join(glbDir, "human_fighter.glb"));
  const state = makeOpenRoomState(30, 30);
  // Solid wall immediately behind landing tile at x = 14
  for (let y = 5; y <= 15; y++) state.tiles[y * state.width + 14] = "Wall";

  const mgr = new ragdoll.RagdollManager();
  const actor = { id: 77, mass_kg: 82 };
  const launchPose = solver.evaluateFighterPose(model, { mode: "stagger", progress: 0.2, attackStyle: "slash_1h" });
  const pronePose = solver.evaluateFighterPose(model, { mode: "prone", progress: 0, attackStyle: "slash_1h" });

  const launchMat = ragdoll.mat4Identity();
  launchMat[12] = 11.0; launchMat[13] = 0.016; launchMat[14] = 10.0;
  const targetMat = ragdoll.mat4Identity();
  targetMat[12] = 12.8; targetMat[13] = 0.016; targetMat[14] = 10.0;

  const inst = mgr.ensureKnockdownForGltf(actor, model, launchMat, launchPose, state, {
    eventKey: "gc_test_77_1",
    tick: 120,
    impulseDir: [1, 0],
    impactForce: 8.8,
    wallSlammed: true,
    targetWorldPos: [12.8, 10.0],
    landingBounds: { minX: 10.18, maxX: 13.82, minZ: 9.18, maxZ: 10.82 },
    maxSimSec: 0.60,
    blendDurationSec: 0.22,
  });

  assert.ok(inst && inst.mode === "knockdown" && inst.phase === "simulating");
  let sawBlending = false;
  let sawDone = false;
  let maxRootX = -Infinity;
  for (let step = 0; step < 90; step++) {
    inst.step(1 / 60);
    assert.ok(Array.from(inst.jointMats).every(Number.isFinite), `step ${step}: jointMats finite`);
    const rootPos = inst.getRootWorldPos();
    if (rootPos[0] > maxRootX) maxRootX = rootPos[0];
    assert.ok(rootPos[0] < 14.05, `step ${step}: knockdown must not tunnel wall at x=14 (x=${rootPos[0].toFixed(3)})`);
    assert.ok(rootPos[1] >= -0.02, `step ${step}: knockdown must not sink below floor (y=${rootPos[1].toFixed(3)})`);
    if (inst.phase === "blending") {
      sawBlending = true;
      inst.applyProneBlend(targetMat, pronePose, model.skin.joints);
      assert.ok(Array.from(inst.jointMats).every(Number.isFinite), `blend@${inst.blendAlpha.toFixed(2)} finite`);
      const sockW = inst.getSocketWorldMat("weapon_main", model);
      assert.ok(sockW && Array.from(sockW).every(Number.isFinite), "weapon socket world mat finite during blend");
    }
    if (inst.phase === "done") {
      sawDone = true;
      break;
    }
  }

  assert.ok(sawBlending, "survivable knockdown must enter blending phase before finishing");
  assert.ok(sawDone && inst.settled, "survivable knockdown must reach done & settled state");
  const finalRoot = inst.getRootWorldPos();
  const distToTarget = Math.hypot(finalRoot[0] - 12.8, finalRoot[2] - 10.0);
  assert.ok(distToTarget < 1.15, `settled knockdown stays near authoritative landing tile (dist=${distToTarget.toFixed(2)}m)`);
  assert.ok(maxRootX > 11.4, `knockdown launched noticeably toward wall (maxRootX=${maxRootX.toFixed(2)})`);

  // Clean release on StandUp
  mgr.releaseKnockdown(actor.id);
  assert.equal(mgr.getKnockdown(actor.id), null, "releaseKnockdown cleanly drops ownership");
  assert.equal(mgr.hasActiveRagdolls(), false, "no active ragdolls after release");
});

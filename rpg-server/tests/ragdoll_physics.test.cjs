const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const root = path.resolve(__dirname, "../..");
const ragdoll = require("../src/ragdoll_physics.js");
const ql = require("../src/quaternius_loader.js");

// Load compileBlueprint + evaluateBoneMatrices from sprite_baker.js
const bakerSrc = fs.readFileSync(path.join(root, "rpg-server/src/sprite_baker.js"), "utf8");
const vfxMarker = "  function appendBlueprintMesh";
const bakerCtx = { window: {} };
vm.runInNewContext(
  bakerSrc.slice(0, bakerSrc.indexOf(vfxMarker)) +
    "globalThis.rig = { compileBlueprint, evaluateProceduralPose, evaluateBoneMatrices, mat4Identity, mat4Translate };\n})();",
  bakerCtx
);
const { compileBlueprint, evaluateProceduralPose, evaluateBoneMatrices, mat4Identity, mat4Translate } = bakerCtx.rig;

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
  return { seed: 42, zone_id: "Keep", width: w, height: h, tiles };
}

function loadJsonBlueprint(id) {
  return compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, `data/models/${id}.json`), "utf8")));
}

function buildBlueprintRagdoll(modelId, opts) {
  const bp = loadJsonBlueprint(modelId);
  const pose = evaluateProceduralPose(bp, "idle", 0);
  const rootMat = mat4Translate(mat4Identity(), opts.x ?? 10, 0.016, opts.z ?? 10);
  const boneMats0 = evaluateBoneMatrices(bp, pose, rootMat);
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
  const inst = mgr.ensureForBlueprint(actor, bp, boneMats0, opts.state || makeOpenRoomState(), {
    fastForward: !!opts.fastForward,
  });
  return { inst, bp, boneMats0 };
}

function loadGlbSkeleton(relPath) {
  const buf = fs.readFileSync(path.join(root, relPath));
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
      name: n.name,
      ibm: new Float32Array(ibmAll.subarray(ji * 16, ji * 16 + 16)),
      restPos: [rw[12], rw[13], rw[14]],
      parentJointName: pIdx >= 0 && nodes[pIdx] ? nodes[pIdx].name : null,
      childJointNames: n.children.filter((c) => jointNodeSet.has(c) && nodes[c]).map((c) => nodes[c].name),
    };
  });
  const nodeWorldMats = new Map(nodes.map((n, i) => [n.name, restWorld[i] || ql.mat4Identity()]));
  return {
    skin: { joints, jointByName: new Map(joints.map((j) => [j.name, j])) },
    pose: { nodeWorldMats },
  };
}

test("ragdoll preserves exact t=0 bone continuity before stepping", () => {
  const { inst, bp, boneMats0 } = buildBlueprintRagdoll("human", {
    force: 17.6,
    massKg: 74,
    fastForward: false,
  });
  assert.ok(inst.simBodies.length >= 5, `expected articulated bodies, got ${inst.simBodies.length}`);
  for (const b of bp.sortedBones) {
    const m0 = boneMats0.get(b.id);
    const mt = inst.worldMatsById.get(b.id);
    assert.ok(mt, `missing initial matrix for bone ${b.id}`);
    for (let i = 0; i < 16; i++) {
      assert.ok(
        Math.abs(m0[i] - mt[i]) < 1e-3,
        `bone ${b.id} entry ${i} mismatch at t=0: ${m0[i]} vs ${mt[i]}`
      );
    }
  }
});

test("warhammer knocks enemies dramatically further than sword and dagger", () => {
  const dagger = buildBlueprintRagdoll("human", { force: 1.1, massKg: 74, fastForward: true }).inst;
  const sword = buildBlueprintRagdoll("human", { force: 3.2, massKg: 74, fastForward: true }).inst;
  const axe = buildBlueprintRagdoll("human", { force: 8.8, massKg: 74, fastForward: true }).inst;
  const warhammer = buildBlueprintRagdoll("human", { force: 17.6, massKg: 74, fastForward: true }).inst;
  const heavyHammer = buildBlueprintRagdoll("human", { force: 25.8, massKg: 74, fastForward: true }).inst;

  const dDagger = dagger.getDisplacementXZ();
  const dSword = sword.getDisplacementXZ();
  const dAxe = axe.getDisplacementXZ();
  const dHammer = warhammer.getDisplacementXZ();
  const dHeavyHammer = heavyHammer.getDisplacementXZ();

  assert.ok(dSword < 1.1, `sword should not knock bandit far, got ${dSword.toFixed(3)} tiles`);
  assert.ok(dHammer >= 1.8, `warhammer should knock bandit back significantly, got ${dHammer.toFixed(3)} tiles`);
  assert.ok(dHammer > dSword * 2.5, `warhammer (${dHammer.toFixed(3)}) must exceed 2.5x sword (${dSword.toFixed(3)})`);
  assert.ok(dDagger <= dSword + 0.15, `dagger (${dDagger.toFixed(3)}) <= sword (${dSword.toFixed(3)})`);
  assert.ok(dAxe > dSword, `battle axe (${dAxe.toFixed(3)}) > sword (${dSword.toFixed(3)})`);
  assert.ok(dHammer > dAxe, `warhammer (${dHammer.toFixed(3)}) > battle axe (${dAxe.toFixed(3)})`);
  assert.ok(dHeavyHammer > dHammer, `overhead heavy warhammer (${dHeavyHammer.toFixed(3)}) > balanced (${dHammer.toFixed(3)})`);
});

test("lighter creatures launch further than heavy bosses under the same weapon force", () => {
  const rat = buildBlueprintRagdoll("rat", { force: 17.6, massKg: 18, fastForward: true }).inst;
  const bandit = buildBlueprintRagdoll("human", { force: 17.6, massKg: 74, fastForward: true }).inst;
  const ogre = buildBlueprintRagdoll("ogre", { force: 17.6, massKg: 340, fastForward: true }).inst;

  assert.ok(
    rat.getDisplacementXZ() > bandit.getDisplacementXZ(),
    `rat (${rat.getDisplacementXZ().toFixed(2)}) should fly further than bandit (${bandit.getDisplacementXZ().toFixed(2)})`
  );
  assert.ok(
    bandit.getDisplacementXZ() > ogre.getDisplacementXZ(),
    `bandit (${bandit.getDisplacementXZ().toFixed(2)}) should fly further than ogre (${ogre.getDisplacementXZ().toFixed(2)})`
  );
});

test("high-force ragdoll collides cleanly with dungeon walls without tunneling", () => {
  const state = makeOpenRoomState(24, 24);
  // Solid stone wall at x = 13 across the room
  for (let y = 1; y < 23; y++) {
    state.tiles[y * 24 + 13] = "Wall";
  }
  const { inst } = buildBlueprintRagdoll("rat", {
    x: 11.2,
    z: 12.0,
    dir: [1, 0],
    force: 26.0,
    massKg: 18,
    state,
    fastForward: true,
  });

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

test("all blueprint models and 55-joint Quaternius GLB produce finite settled ragdolls deterministically", () => {
  const modelFiles = fs.readdirSync(path.join(root, "data/models")).filter((f) => f.endsWith(".json"));
  for (const file of modelFiles) {
    const id = file.replace(/\.json$/, "");
    const a = buildBlueprintRagdoll(id, { actorId: 55, deathTick: 200, force: 14.0, massKg: 70, fastForward: true }).inst;
    const b = buildBlueprintRagdoll(id, { actorId: 55, deathTick: 200, force: 14.0, massKg: 70, fastForward: true }).inst;
    assert.ok(a.settled, `${id} ragdoll must settle`);
    assert.ok(a.simBodies.length >= 2 && a.simBodies.length <= 15, `${id} body count ${a.simBodies.length}`);
    for (const [boneId, mat] of a.worldMatsById) {
      assert.ok(Array.from(mat).every(Number.isFinite), `${id} bone ${boneId} matrix finite`);
    }
    assert.deepEqual(a.getRootWorldPos(), b.getRootWorldPos(), `${id} ragdoll determinism`);
  }

  // Also test real 55-joint Quaternius Puglin.glb skinned mesh (finger pruning + world skinning)
  const puglin = loadGlbSkeleton("assets/quaternius/monsters/Puglin.glb");
  const mgr = new ragdoll.RagdollManager();
  const modelMat0 = mat4Translate(mat4Identity(), 10, 0.016, 10);
  const inst = mgr.ensureForGltf(
    {
      id: 77,
      mass_kg: 42,
      death_info: { death_tick: 120, impact_tick: 150, impulse_dir: [1, 0], impact_force: 17.6, hit_zone: "Head" },
    },
    puglin,
    modelMat0,
    puglin.pose,
    makeOpenRoomState(),
    { fastForward: true }
  );
  assert.ok(inst.settled, "Puglin.glb ragdoll must settle");
  assert.ok(inst.simBodies.length >= 6 && inst.simBodies.length <= 15, `Puglin pruned body count: ${inst.simBodies.length}`);
  assert.ok(inst.getDisplacementXZ() >= 2.0, `Puglin warhammer displacement: ${inst.getDisplacementXZ().toFixed(2)}`);
  assert.ok(Array.from(inst.jointMats).every(Number.isFinite), "Puglin jointMats finite");
});

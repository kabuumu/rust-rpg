const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");

const solver = require("../src/swordplay_solver.js");
const ql = require("../src/quaternius_loader.js");

const root = path.resolve(__dirname, "../..");

function parseGlbModel(relPath) {
  const buf = fs.readFileSync(path.join(root, relPath));
  const ab = buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
  const dv = new DataView(ab);
  assert.equal(dv.getUint32(0, true), 0x46546c67, "valid GLB magic");
  const totalLen = dv.getUint32(8, true);
  let offset = 12;
  let gltf = null;
  let binBuf = null;
  while (offset < totalLen) {
    const chunkLen = dv.getUint32(offset, true);
    const chunkType = dv.getUint32(offset + 4, true);
    const chunkStart = offset + 8;
    if (chunkType === 0x4e4f534a) {
      gltf = JSON.parse(Buffer.from(ab, chunkStart, chunkLen).toString("utf8"));
    } else if (chunkType === 0x004e4942) {
      binBuf = ab.slice(chunkStart, chunkStart + chunkLen);
    }
    offset = chunkStart + chunkLen;
  }
  assert.ok(gltf && binBuf, "GLB has JSON and BIN chunks");

  const readAccessor = (accIdx) => {
    const acc = gltf.accessors[accIdx];
    const bv = gltf.bufferViews[acc.bufferView];
    const base = (bv.byteOffset || 0) + (acc.byteOffset || 0);
    const numComp = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT4: 16 }[acc.type] || 1;
    const total = acc.count * numComp;
    if (acc.componentType === 5126) return new Float32Array(binBuf, base, total);
    if (acc.componentType === 5123) return new Uint16Array(binBuf, base, total);
    if (acc.componentType === 5125) return new Uint32Array(binBuf, base, total);
    return new Uint8Array(binBuf, base, total);
  };

  const nodes = (gltf.nodes || []).map((n, idx) => ({
    idx,
    name: n.name || `node_${idx}`,
    translation: n.translation ? [...n.translation] : [0, 0, 0],
    rotation: n.rotation ? [...n.rotation] : [0, 0, 0, 1],
    scale: n.scale ? [...n.scale] : [1, 1, 1],
    children: n.children ? [...n.children] : [],
    parent: -1,
    mesh: n.mesh,
    skin: n.skin,
    extras: n.extras || null,
  }));
  for (const n of nodes) {
    for (const c of n.children) if (nodes[c]) nodes[c].parent = n.idx;
  }

  const sDef = gltf.skins[0];
  const ibmAll = readAccessor(sDef.inverseBindMatrices);
  const joints = sDef.joints.map((nodeIdx, ji) => ({
    index: ji,
    nodeIdx,
    name: nodes[nodeIdx].name,
    ibm: new Float32Array(ibmAll.subarray(ji * 16, ji * 16 + 16)),
  }));
  const primitives = [];
  for (const n of nodes) {
    if (n.mesh === undefined) continue;
    const meshDef = gltf.meshes[n.mesh];
    if (!meshDef) continue;
    for (const pr of (meshDef.primitives || [])) {
      const attrs = pr.attributes || {};
      if (attrs.POSITION === undefined) continue;
      primitives.push({
        nodeName: n.name,
        nodeKind: (n.extras && n.extras.kind) || null,
        pos: readAccessor(attrs.POSITION),
        jointsData: attrs.JOINTS_0 !== undefined ? readAccessor(attrs.JOINTS_0) : null,
        weightsData: attrs.WEIGHTS_0 !== undefined ? readAccessor(attrs.WEIGHTS_0) : null,
      });
    }
  }
  const sceneRoots = (gltf.scenes && gltf.scenes[gltf.scene || 0]?.nodes) || [0];
  return {
    nodes,
    sceneRoots,
    skin: { joints, jointByName: new Map(joints.map((j) => [j.name, j])) },
    primitives,
    minY: 0,
    maxY: 1.74,
    height: 1.74,
  };
}

const humanModel = parseGlbModel("asset-forge/dist/creatures/human_fighter.glb");
const goblinModel = parseGlbModel("asset-forge/dist/creatures/goblin.glb");
goblinModel.height = 1.152;
goblinModel.maxY = 1.152;

test("analyzeSkinnedRig discovers human_fighter chains and ordered High/Mid/Low zones from topology", () => {
  const rig = solver.analyzeSkinnedRig(humanModel);
  assert.ok(rig, "rig parsed");
  assert.ok(rig.spine && rig.spine.segs.length >= 2, "spine chain discovered");
  assert.ok(rig.head && rig.head.segs.length >= 1, "head chain discovered");
  assert.ok(rig.mainArm && rig.mainArm.segs.length >= 2, "mainArm chain discovered");
  assert.ok(rig.offArm && rig.offArm.segs.length >= 2, "offArm chain discovered");
  assert.ok(rig.mainLeg && rig.leadLeg, "both legs discovered");
  assert.ok(rig.bodyZones.high.y > rig.bodyZones.mid.y + 0.30, "high zone clearly above mid");
  assert.ok(rig.bodyZones.mid.y > rig.bodyZones.low.y + 0.35, "mid zone clearly above low");
});

test("every weapon style produces distinct High > Mid > Low contact heights and forward reach at impact", () => {
  const styles = [
    { style: "slash_1h", contactY: 0.64, tipY: 0.88 },
    { style: "slash_2h", contactY: 0.88, tipY: 1.12, offhandGripY: -0.16 },
    { style: "thrust_1h", contactY: 0.42, tipY: 0.44 },
    { style: "thrust_2h", contactY: 1.36, tipY: 1.40, offhandGripY: 0.44 },
    { style: "bludgeon_1h", contactY: 0.68, tipY: 0.84 },
    { style: "bludgeon_2h", contactY: 0.96, tipY: 1.20, offhandGripY: -0.16 },
    { style: "unarmed", contactY: 0.06, tipY: 0.12 },
  ];

  for (const cfg of styles) {
    const impacts = {};
    for (const zone of ["high", "mid", "low"]) {
      const sample0 = solver.evaluateFighterPose(humanModel, {
        mode: "attack",
        zone,
        progress: 0,
        attackStyle: cfg.style,
        contactY: cfg.contactY,
        tipY: cfg.tipY,
        offhandGripY: cfg.offhandGripY,
        targetDistance: 1.45,
      });
      const hitT = sample0.hitT;
      const atHit = solver.evaluateFighterPose(humanModel, {
        mode: "attack",
        zone,
        progress: hitT,
        attackStyle: cfg.style,
        contactY: cfg.contactY,
        tipY: cfg.tipY,
        offhandGripY: cfg.offhandGripY,
        targetDistance: 1.45,
      });
      assert.ok(atHit.jointMats.every(Number.isFinite), `${cfg.style} ${zone} finite jointMats`);
      assert.ok(atHit.weaponContactLocal, `${cfg.style} ${zone} has contact point`);
      impacts[zone] = atHit.weaponContactLocal;
      // Weapon contact must extend clearly forward toward opponent
      const minZ = cfg.style === "unarmed" ? 0.55 : 0.82;
      assert.ok(
        atHit.weaponContactLocal[2] > minZ,
        `${cfg.style} ${zone} forward reach z=${atHit.weaponContactLocal[2].toFixed(3)} <= ${minZ}`
      );
    }
    assert.ok(
      impacts.high[1] > impacts.mid[1] + 0.18,
      `${cfg.style}: high contact y (${impacts.high[1].toFixed(2)}) must be well above mid (${impacts.mid[1].toFixed(2)})`
    );
    assert.ok(
      impacts.mid[1] > impacts.low[1] + 0.18,
      `${cfg.style}: mid contact y (${impacts.mid[1].toFixed(2)}) must be well above low (${impacts.low[1].toFixed(2)})`
    );
  }
});

test("two-handed weapons keep secondary hand locked to hilt or shaft across guard and strike", () => {
  const twoHandConfigs = [
    { style: "slash_2h", contactY: 0.88, tipY: 1.12, offhandGripY: -0.16 },
    { style: "thrust_2h", contactY: 1.36, tipY: 1.40, offhandGripY: 0.44 },
    { style: "bludgeon_2h", contactY: 0.96, tipY: 1.20, offhandGripY: -0.16 },
  ];

  for (const cfg of twoHandConfigs) {
    for (const zone of ["high", "mid", "low"]) {
      for (const u of [0.0, 0.20, 0.34, 0.46, 0.65, 0.85, 1.0]) {
        const pose = solver.evaluateFighterPose(humanModel, {
          mode: "attack",
          zone,
          progress: u,
          attackStyle: cfg.style,
          contactY: cfg.contactY,
          tipY: cfg.tipY,
          offhandGripY: cfg.offhandGripY,
          targetDistance: 1.45,
        });
        assert.ok(pose.is2H, `${cfg.style} recognized as 2H`);
        assert.ok(pose.offHandPos && pose.expectedSecondaryGripLocal);
        const err = Math.hypot(
          pose.offHandPos[0] - pose.expectedSecondaryGripLocal[0],
          pose.offHandPos[1] - pose.expectedSecondaryGripLocal[1],
          pose.offHandPos[2] - pose.expectedSecondaryGripLocal[2]
        );
        assert.ok(
          err < 0.045,
          `${cfg.style} ${zone} u=${u}: off-hand detached from secondary grip by ${(err * 100).toFixed(1)}cm`
        );
      }
    }
  }
});

test("defender hit reactions and shield blocks differentiate High, Mid, and Low zones", () => {
  const shieldY = {};
  for (const zone of ["high", "mid", "low"]) {
    const blk = solver.evaluateFighterPose(humanModel, {
      mode: "block",
      zone,
      progress: 0.46,
      attackStyle: "slash_1h",
      hasOffhand: true,
      offhandIsShield: true,
    });
    assert.ok(blk.weaponOffWorld, `shield matrix built for ${zone}`);
    shieldY[zone] = blk.weaponOffWorld[13];

    const hit = solver.evaluateFighterPose(humanModel, {
      mode: "hit_react",
      zone,
      progress: 0.22,
      attackStyle: "slash_1h",
    });
    assert.ok(hit.jointMats.every(Number.isFinite), `hit_react ${zone} finite`);
  }
  assert.ok(shieldY.high > shieldY.mid + 0.18, `shield block high (${shieldY.high.toFixed(2)}) > mid (${shieldY.mid.toFixed(2)})`);
  assert.ok(shieldY.mid > shieldY.low + 0.18, `shield block mid (${shieldY.mid.toFixed(2)}) > low (${shieldY.low.toFixed(2)})`);
});

test("QuaterniusAssetManager respects poseOverride in buildActorDraws", () => {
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
    ...humanModel,
    url: "/api/forge/creature/human_fighter.glb",
    primitives: [{ nodeName: "human_fighter", nodeKind: "root", layerTag: null, isSkinned: true, metalness: 0.0 }],
    embeddedClips: new Map(),
  };
  mgr.models.set(mockModel.url, mockModel);
  const pose = solver.evaluateFighterPose(humanModel, {
    mode: "attack",
    zone: "high",
    progress: 0.45,
    attackStyle: "slash_1h",
  });
  const draws = mgr.buildActorDraws(
    { is_player: true, facing: [0, 1], visual_armour: [] },
    ql.mat4Identity(),
    1.0,
    { poseOverride: pose }
  );
  assert.equal(draws.length, 1);
  assert.strictEqual(draws[0].jointMats, pose.jointMats, "poseOverride jointMats passed straight to draw call");
});

test("computeRigCapsules fits elliptical body radii directly from human_fighter.glb vertices", () => {
  const fit = solver.computeRigCapsules(humanModel);
  assert.ok(fit && fit.byNodeIdx.size > 0);
  const torsoMid = fit.rig.spine.segs[1];
  const torsoCap = fit.byNodeIdx.get(torsoMid.nodeIdx);
  assert.ok(torsoCap.fittedFromMesh, "torso capsule must be fitted from real mesh vertices");
  assert.ok(torsoCap.rx > torsoCap.rz, `torso width (${torsoCap.rx.toFixed(3)}) should exceed depth (${torsoCap.rz.toFixed(3)})`);
  const foreCap = fit.byNodeIdx.get(fit.rig.mainArm.segs[1].nodeIdx);
  assert.ok(foreCap.fittedFromMesh && foreCap.r > 0.025 && foreCap.r < 0.08, `forearm radius reasonable: ${foreCap.r.toFixed(3)}`);
});

test("detectPoseSelfCollisions catches forced limb-in-chest and weapon-in-head penetrations", () => {
  const basePose = solver.evaluateFighterPose(humanModel, {
    mode: "guard",
    attackStyle: "slash_1h",
    contactY: 0.64,
    tipY: 0.88,
  });
  const rig = solver.analyzeSkinnedRig(humanModel);
  const torsoMid = rig.spine.segs[1];
  const fore = rig.mainArm.segs[1];

  // Force right forearm straight into center of torso
  const badPose = {
    ...basePose,
    worldPos: basePose.worldPos.map((p) => p.slice()),
    worldRot: basePose.worldRot.map((r) => r.slice()),
    weaponGripLocal: basePose.worldPos[rig.head.segs[1].nodeIdx].slice(),
    weaponTipLocal: [
      basePose.worldPos[rig.head.segs[1].nodeIdx][0],
      basePose.worldPos[rig.head.segs[1].nodeIdx][1] + 0.5,
      basePose.worldPos[rig.head.segs[1].nodeIdx][2],
    ],
  };
  badPose.worldPos[fore.nodeIdx] = basePose.worldPos[torsoMid.nodeIdx].slice();

  const res = solver.detectPoseSelfCollisions(humanModel, badPose, { minPenetration: 0.005 });
  assert.ok(res.violations.some((v) => v.kind === "limb_body"), "must detect forearm penetrating torso");
  assert.ok(res.violations.some((v) => v.kind === "weapon_head"), "must detect weapon penetrating head");
  assert.ok(res.maxPenetration > 0.05, `forced penetration should exceed 5cm, got ${(res.maxPenetration * 100).toFixed(1)}cm`);
});

test("all procedural swordplay animations remain free of limb-body, limb-limb, and weapon self-collisions", () => {
  const loadouts = [
    { label: "arming_sword+shield", style: "slash_1h", contactY: 0.64, tipY: 0.88, hasOffhand: true, offhandIsShield: true },
    { label: "arming_sword_1h", style: "slash_1h", contactY: 0.64, tipY: 0.88, hasOffhand: false, offhandIsShield: false },
    { label: "longsword_2h", style: "slash_2h", contactY: 0.88, tipY: 1.12, offhandGripY: -0.16, hasOffhand: false, offhandIsShield: false },
    { label: "rondel_dagger", style: "thrust_1h", contactY: 0.42, tipY: 0.44, hasOffhand: false, offhandIsShield: false },
    { label: "spear_2h", style: "thrust_2h", contactY: 1.36, tipY: 1.40, offhandGripY: 0.44, hasOffhand: false, offhandIsShield: false },
    { label: "war_pick+shield", style: "bludgeon_1h", contactY: 0.68, tipY: 0.84, hasOffhand: true, offhandIsShield: true },
    { label: "greatclub_2h", style: "bludgeon_2h", contactY: 0.96, tipY: 1.20, offhandGripY: -0.16, hasOffhand: false, offhandIsShield: false },
    { label: "unarmed", style: "unarmed", contactY: 0.06, tipY: 0.12, hasOffhand: false, offhandIsShield: false },
  ];

  // Max tolerated grazing depth (2.5cm allows tight sleeve/body contact without limb pass-through)
  const MAX_PEN = 0.025;
  const failures = [];

  for (const cfg of loadouts) {
    for (const mode of ["guard", "attack", "hit_react", "block"]) {
      const zones = mode === "guard" ? ["mid"] : ["high", "mid", "low"];
      const steps = mode === "guard" ? [0] : Array.from({ length: 21 }, (_, i) => i / 20);
      for (const zone of zones) {
        for (const u of steps) {
          const pose = solver.evaluateFighterPose(humanModel, {
            mode,
            zone,
            progress: u,
            attackStyle: cfg.style,
            contactY: cfg.contactY,
            tipY: cfg.tipY,
            offhandGripY: cfg.offhandGripY,
            hasOffhand: cfg.hasOffhand,
            offhandIsShield: cfg.offhandIsShield,
            targetDistance: 1.45,
          });
          const res = solver.detectPoseSelfCollisions(humanModel, pose, { minPenetration: MAX_PEN });
          for (const v of res.violations) {
            failures.push(
              `${cfg.label} ${mode} ${zone} u=${u.toFixed(2)}: ${v.kind} ${v.aName} vs ${v.bName} (${(v.penetration * 100).toFixed(1)}cm)`
            );
          }
        }
      }
    }
  }

  assert.equal(
    failures.length,
    0,
    `Self-collision violations detected (${failures.length} total, first 25):\n` + failures.slice(0, 25).join("\n")
  );
});

test("human strikes adapt vertically to hit a shorter goblin's actual High, Mid, and Low zones without self-collision", () => {
  const humanRig = solver.analyzeSkinnedRig(humanModel);
  const goblinRig = solver.analyzeSkinnedRig(goblinModel);
  assert.ok(goblinRig && goblinRig.spine && goblinRig.head && goblinRig.mainArm && goblinRig.offArm);
  assert.ok(goblinRig.height < humanRig.height - 0.45, "goblin must be substantially shorter than human");
  assert.ok(
    goblinRig.bodyZones.high.y < humanRig.bodyZones.high.y - 0.35,
    `goblin high (${goblinRig.bodyZones.high.y.toFixed(2)}) must sit well below human high (${humanRig.bodyZones.high.y.toFixed(2)})`
  );

  const meleeStyles = [
    { style: "slash_1h", contactY: 0.64, tipY: 0.88, hasOffhand: true, offhandIsShield: true },
    { style: "slash_2h", contactY: 0.88, tipY: 1.12, offhandGripY: -0.16 },
    { style: "thrust_1h", contactY: 0.42, tipY: 0.44 },
    { style: "thrust_2h", contactY: 1.36, tipY: 1.40, offhandGripY: 0.44 },
    { style: "bludgeon_1h", contactY: 0.68, tipY: 0.84, hasOffhand: true, offhandIsShield: true },
    { style: "bludgeon_2h", contactY: 0.96, tipY: 1.20, offhandGripY: -0.16 },
  ];

  const colFailures = [];
  for (const cfg of meleeStyles) {
    const contactYs = {};
    for (const zone of ["high", "mid", "low"]) {
      const goalY = goblinRig.bodyZones[zone].y;
      const sample0 = solver.evaluateFighterPose(humanModel, {
        mode: "attack",
        zone,
        progress: 0,
        attackStyle: cfg.style,
        contactY: cfg.contactY,
        tipY: cfg.tipY,
        offhandGripY: cfg.offhandGripY,
        hasOffhand: Boolean(cfg.hasOffhand),
        offhandIsShield: Boolean(cfg.offhandIsShield),
        targetDistance: 1.45,
        targetY: goalY,
      });
      const atHit = solver.evaluateFighterPose(humanModel, {
        mode: "attack",
        zone,
        progress: sample0.hitT,
        attackStyle: cfg.style,
        contactY: cfg.contactY,
        tipY: cfg.tipY,
        offhandGripY: cfg.offhandGripY,
        hasOffhand: Boolean(cfg.hasOffhand),
        offhandIsShield: Boolean(cfg.offhandIsShield),
        targetDistance: 1.45,
        targetY: goalY,
      });
      const cy = atHit.weaponContactLocal[1];
      contactYs[zone] = cy;
      const errY = Math.abs(cy - goalY);
      assert.ok(
        errY < 0.22,
        `human(${cfg.style}) vs goblin ${zone}: contact y=${cy.toFixed(2)} missed goblin zone y=${goalY.toFixed(2)} by ${(errY * 100).toFixed(1)}cm`
      );
      // Sweep full attack for self-collisions while striking down at goblin
      for (let i = 0; i <= 20; i++) {
        const u = i / 20;
        const p = solver.evaluateFighterPose(humanModel, {
          mode: "attack",
          zone,
          progress: u,
          attackStyle: cfg.style,
          contactY: cfg.contactY,
          tipY: cfg.tipY,
          offhandGripY: cfg.offhandGripY,
          hasOffhand: Boolean(cfg.hasOffhand),
          offhandIsShield: Boolean(cfg.offhandIsShield),
          targetDistance: 1.45,
          targetY: goalY,
        });
        const col = solver.detectPoseSelfCollisions(humanModel, p, { minPenetration: 0.025 });
        for (const v of col.violations) {
          colFailures.push(`human(${cfg.style})->goblin ${zone}@${u.toFixed(2)}: ${v.kind} ${v.aName}/${v.bName} ${(v.penetration * 100).toFixed(1)}cm`);
        }
      }
    }
    assert.ok(contactYs.high > contactYs.mid + 0.14, `${cfg.style} vs goblin high (${contactYs.high.toFixed(2)}) > mid (${contactYs.mid.toFixed(2)})`);
    assert.ok(contactYs.mid > contactYs.low + 0.14, `${cfg.style} vs goblin mid (${contactYs.mid.toFixed(2)}) > low (${contactYs.low.toFixed(2)})`);
  }
  assert.equal(colFailures.length, 0, `Human vs Goblin self-collisions:\n${colFailures.slice(0, 20).join("\n")}`);
});

test("goblin animations (guard, hit_react, block, and attacks aimed up at human) stay collision-free and target correctly", () => {
  const humanRig = solver.analyzeSkinnedRig(humanModel);
  const gobFit = solver.computeRigCapsules(goblinModel);
  assert.ok(gobFit && gobFit.byNodeIdx.size > 0);
  assert.ok(gobFit.byNodeIdx.get(gobFit.rig.spine.segs[1].nodeIdx).fittedFromMesh, "goblin capsules fitted from real mesh");

  const goblinLoadouts = [
    { label: "goblin_shiv+shield", style: "thrust_1h", contactY: 0.38, tipY: 0.42, hasOffhand: true, offhandIsShield: true },
    { label: "goblin_sword", style: "slash_1h", contactY: 0.64, tipY: 0.88, hasOffhand: false, offhandIsShield: false },
    { label: "goblin_spear", style: "thrust_2h", contactY: 1.36, tipY: 1.40, offhandGripY: 0.44, hasOffhand: false, offhandIsShield: false },
  ];

  const colFailures = [];
  for (const cfg of goblinLoadouts) {
    for (const mode of ["guard", "attack", "hit_react", "block"]) {
      const zones = mode === "guard" ? ["mid"] : ["high", "mid", "low"];
      const steps = mode === "guard" ? [0] : Array.from({ length: 21 }, (_, i) => i / 20);
      const hitYs = {};
      for (const zone of zones) {
        const goalY = humanRig.bodyZones[zone].y;
        for (const u of steps) {
          const p = solver.evaluateFighterPose(goblinModel, {
            mode,
            zone,
            progress: u,
            attackStyle: cfg.style,
            contactY: cfg.contactY,
            tipY: cfg.tipY,
            offhandGripY: cfg.offhandGripY,
            hasOffhand: cfg.hasOffhand,
            offhandIsShield: cfg.offhandIsShield,
            targetDistance: 1.45,
            targetY: mode === "attack" ? goalY : undefined,
          });
          assert.ok(p.jointMats.every(Number.isFinite), `${cfg.label} ${mode} ${zone}@${u} finite`);
          if (mode === "attack" && Math.abs(u - p.hitT) < 0.03) {
            hitYs[zone] = p.weaponContactLocal[1];
          }
          const col = solver.detectPoseSelfCollisions(goblinModel, p, { minPenetration: 0.025 });
          for (const v of col.violations) {
            colFailures.push(`${cfg.label} ${mode} ${zone}@${u.toFixed(2)}: ${v.kind} ${v.aName}/${v.bName} ${(v.penetration * 100).toFixed(1)}cm`);
          }
        }
      }
      if (mode === "attack" && hitYs.high !== undefined && hitYs.mid !== undefined && hitYs.low !== undefined) {
        assert.ok(hitYs.high > hitYs.mid + 0.14, `${cfg.label} vs human high (${hitYs.high.toFixed(2)}) > mid (${hitYs.mid.toFixed(2)})`);
        assert.ok(hitYs.mid > hitYs.low + 0.14, `${cfg.label} vs human mid (${hitYs.mid.toFixed(2)}) > low (${hitYs.low.toFixed(2)})`);
      }
    }
  }
  assert.equal(colFailures.length, 0, `Goblin self-collisions:\n${colFailures.slice(0, 20).join("\n")}`);
});

test("human attacks stay finite and collision-free against dungeon enemy height extremes (rat to ogre)", () => {
  const loadouts = [
    { label: "arming_sword+shield", style: "slash_1h", contactY: 0.65, tipY: 0.88, hasOffhand: true, offhandIsShield: true },
    { label: "rondel_dagger", style: "thrust_1h", contactY: 0.41, tipY: 0.45, hasOffhand: false, offhandIsShield: false },
    { label: "warhammer+shield", style: "bludgeon_1h", contactY: 0.66, tipY: 0.85, hasOffhand: true, offhandIsShield: true },
    { label: "longsword_2h", style: "slash_2h", contactY: 0.88, tipY: 1.12, offhandGripY: -0.16, hasOffhand: false, offhandIsShield: false },
    { label: "unarmed", style: "unarmed", contactY: 0.06, tipY: 0.12, hasOffhand: false, offhandIsShield: false },
  ];
  const enemyHeights = [
    { name: "rat", height: 0.45, dist: 1.45 },
    { name: "ogre", height: 2.55, dist: 1.95 },
  ];
  const zoneRatios = { high: 0.84, mid: 0.56, low: 0.28 };

  const colFailures = [];
  for (const enemy of enemyHeights) {
    for (const cfg of loadouts) {
      for (const zone of ["high", "mid", "low"]) {
        const goalY = enemy.height * zoneRatios[zone];
        let impactY = null;
        for (let i = 0; i <= 20; i++) {
          const u = i / 20;
          const p = solver.evaluateFighterPose(humanModel, {
            mode: "attack",
            zone,
            progress: u,
            attackStyle: cfg.style,
            contactY: cfg.contactY,
            tipY: cfg.tipY,
            offhandGripY: cfg.offhandGripY,
            hasOffhand: cfg.hasOffhand,
            offhandIsShield: cfg.offhandIsShield,
            targetDistance: enemy.dist,
            targetY: goalY,
          });
          assert.ok(p.jointMats.every(Number.isFinite), `${cfg.label} vs ${enemy.name} ${zone}@${u} finite`);
          if (Math.abs(u - p.hitT) < 0.03) impactY = p.weaponContactLocal[1];
          const col = solver.detectPoseSelfCollisions(humanModel, p, { minPenetration: 0.025 });
          for (const v of col.violations) {
            colFailures.push(`${cfg.label} vs ${enemy.name} ${zone}@${u.toFixed(2)}: ${v.kind} ${v.aName}/${v.bName} ${(v.penetration * 100).toFixed(1)}cm`);
          }
        }
        assert.ok(impactY !== null, `${cfg.label} vs ${enemy.name} ${zone} sampled impact`);
        if (enemy.name === "rat") {
          assert.ok(impactY < 0.90, `${cfg.label} vs rat ${zone} should swing low, got ${impactY.toFixed(2)}m`);
        } else if (enemy.name === "ogre" && zone === "high") {
          assert.ok(impactY > 1.45, `${cfg.label} vs ogre high should reach upward, got ${impactY.toFixed(2)}m`);
        }
      }
    }
  }
  assert.equal(colFailures.length, 0, `Extreme-height self-collisions:\n${colFailures.slice(0, 20).join("\n")}`);
});

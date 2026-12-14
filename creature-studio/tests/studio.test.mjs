import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { computeSkinnedVertexPositions, evaluatePose } from "../web/src/animator.js";
import { mat4Translation, v3Dot, v3Lerp, v3Norm, v3Sub } from "../web/src/ik_solver.js";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(__dirname, "../data");
const bundlePath = "/tmp/creature-studio-presets.json";

const bundle = JSON.parse(fs.readFileSync(bundlePath, "utf8"));
const attacks = JSON.parse(fs.readFileSync(path.join(dataDir, "attacks.json"), "utf8"));
const weapons = JSON.parse(fs.readFileSync(path.join(dataDir, "weapons.json"), "utf8"));

const attackMap = new Map(attacks.map((a) => [a.id, a]));
const weaponMap = new Map(weapons.map((w) => [w.id, w]));
const presetById = new Map(bundle.presets.map((p) => [p.rig.id, p]));

function assertFinitePose(pose, label) {
  for (const [boneId, m] of Object.entries(pose.boneTransforms)) {
    assert.equal(m.length, 16, `${label}: ${boneId} matrix len`);
    for (const v of m) {
      assert.ok(Number.isFinite(v), `${label}: ${boneId} has non-finite transform`);
    }
  }
}

test("all 9 presets evaluate cleanly with zero NaN across all clips and 20 phases", () => {
  assert.equal(bundle.presets.length, 9);
  const clips = ["idle", "walk", "run", "attack", "stagger"];
  for (const { rig } of bundle.presets) {
    const attackCurve = attackMap.get(rig.default_attack_id);
    assert.ok(attackCurve, `${rig.id}: missing default_attack_id ${rig.default_attack_id}`);
    for (const clip of clips) {
      for (let i = 0; i < 20; i++) {
        const phase = i / 20;
        const pose = evaluatePose(rig, { clip, phase, weapon: weaponMap.get("unarmed"), attackCurve });
        assertFinitePose(pose, `${rig.id}:${clip}:${phase}`);
      }
    }
  }
});

test("grounding: all presets with locomotion chains ground stance feet/paws near y = 0", () => {
  for (const { rig } of bundle.presets) {
    const loco = rig.limb_chains.filter((c) => c.role === "locomotion");
    if (loco.length === 0) continue;
    for (const clip of ["idle", "walk", "run"]) {
      let minFootBottom = Infinity;
      for (let i = 0; i < 20; i++) {
        const pose = evaluatePose(rig, { clip, phase: i / 20 });
        for (const chain of loco) {
          const tipPos = mat4Translation(pose.boneTransforms[chain.tip_bone_id]);
          const bottom = tipPos[1] - chain.end_effector_height * 0.5;
          minFootBottom = Math.min(minFootBottom, bottom);
        }
      }
      assert.ok(
        Math.abs(minFootBottom) <= 0.06,
        `${rig.id} ${clip}: minFootBottom=${minFootBottom.toFixed(4)} expected within 0.06 of 0`
      );
    }
  }
});

test("emergent limb bend directions match anatomical geometry across all presets", () => {
  // Bipeds: human, goblin, ogre -> knees bend forward (+Z), elbows bend backward (-Z)
  for (const id of ["human", "goblin", "ogre"]) {
    const { rig } = presetById.get(id);
    const pose = evaluatePose(rig, { clip: "idle", phase: 0 });
    const leg = rig.limb_chains.find((c) => c.role === "locomotion");
    const hip = mat4Translation(pose.boneTransforms[leg.segments[0].bone_id]);
    const knee = mat4Translation(pose.boneTransforms[leg.segments[1].bone_id]);
    const foot = mat4Translation(pose.boneTransforms[leg.tip_bone_id]);
    const midLeg = v3Lerp(hip, foot, 0.5);
    assert.ok(knee[2] > midLeg[2], `${id}: knee Z (${knee[2]}) should be forward of chord (${midLeg[2]})`);

    const arm = rig.limb_chains.find((c) => c.role === "manipulation");
    const shoulder = mat4Translation(pose.boneTransforms[arm.segments[0].bone_id]);
    const elbow = mat4Translation(pose.boneTransforms[arm.segments[1].bone_id]);
    const hand = mat4Translation(pose.boneTransforms[arm.tip_bone_id]);
    const midArm = v3Lerp(shoulder, hand, 0.5);
    assert.ok(elbow[2] < midArm[2], `${id}: elbow Z (${elbow[2]}) should be behind chord (${midArm[2]})`);
  }

  // Bear: front elbows bend backward (-Z), hind knees bend forward (+Z)
  {
    const { rig } = presetById.get("bear");
    const pose = evaluatePose(rig, { clip: "idle", phase: 0 });
    const loco = rig.limb_chains.filter((c) => c.role === "locomotion");
    const front = loco.find((c) => c.pair_idx === 0);
    const hind = loco.find((c) => c.pair_idx === 1);

    const f0 = mat4Translation(pose.boneTransforms[front.segments[0].bone_id]);
    const f1 = mat4Translation(pose.boneTransforms[front.segments[1].bone_id]);
    const f2 = mat4Translation(pose.boneTransforms[front.tip_bone_id]);
    assert.ok(f1[2] < v3Lerp(f0, f2, 0.5)[2], "bear front elbow bends backward");

    const h0 = mat4Translation(pose.boneTransforms[hind.segments[0].bone_id]);
    const h1 = mat4Translation(pose.boneTransforms[hind.segments[1].bone_id]);
    const h2 = mat4Translation(pose.boneTransforms[hind.tip_bone_id]);
    assert.ok(h1[2] > v3Lerp(h0, h2, 0.5)[2], "bear hind knee bends forward");
  }

  // Dog & Rat: front elbows bend backward (-Z); 3-seg hind legs bend forward at joint 1 and backward at joint 2
  for (const id of ["dog", "rat"]) {
    const { rig } = presetById.get(id);
    const pose = evaluatePose(rig, { clip: "idle", phase: 0 });
    const loco = rig.limb_chains.filter((c) => c.role === "locomotion");
    const front = loco.find((c) => c.pair_idx === 0);
    const hind = loco.find((c) => c.pair_idx === 1);

    const f0 = mat4Translation(pose.boneTransforms[front.segments[0].bone_id]);
    const f1 = mat4Translation(pose.boneTransforms[front.segments[1].bone_id]);
    const f2 = mat4Translation(pose.boneTransforms[front.tip_bone_id]);
    assert.ok(f1[2] < v3Lerp(f0, f2, 0.5)[2], `${id}: front elbow bends backward`);

    assert.equal(hind.segments.length, 3, `${id}: expected 3-segment digitigrade hind leg`);
    const p0 = mat4Translation(pose.boneTransforms[hind.segments[0].bone_id]);
    const p1 = mat4Translation(pose.boneTransforms[hind.segments[1].bone_id]);
    const p2 = mat4Translation(pose.boneTransforms[hind.segments[2].bone_id]);
    const p3 = mat4Translation(pose.boneTransforms[hind.tip_bone_id]);
    assert.ok(p1[2] > v3Lerp(p0, p2, 0.5)[2], `${id}: digitigrade joint 1 bends forward`);
    assert.ok(p2[2] < v3Lerp(p1, p3, 0.5)[2], `${id}: digitigrade joint 2 bends backward`);
  }

  // Spider centaur: all 8 leg knees arch above hip-to-foot chord, travel >= 0.15, lift >= 0.05, ground <= 0.06
  {
    const { rig } = presetById.get("spider_centaur");
    const loco = rig.limb_chains.filter((c) => c.role === "locomotion");
    assert.equal(loco.length, 8);
    for (const chain of loco) {
      let minZ = Infinity, maxZ = -Infinity, minY = Infinity, maxY = -Infinity;
      for (let i = 0; i < 20; i++) {
        const pose = evaluatePose(rig, { clip: "walk", phase: i / 20 });
        const hip = mat4Translation(pose.boneTransforms[chain.segments[0].bone_id]);
        const knee = mat4Translation(pose.boneTransforms[chain.segments[1].bone_id]);
        const tip = mat4Translation(pose.boneTransforms[chain.tip_bone_id]);
        const mid = v3Lerp(hip, tip, 0.5);
        assert.ok(knee[1] > mid[1], `spider ${chain.id}: knee (${knee[1]}) must arch above chord (${mid[1]})`);

        const bottom = tip[1] - chain.end_effector_height * 0.5;
        minZ = Math.min(minZ, tip[2]);
        maxZ = Math.max(maxZ, tip[2]);
        minY = Math.min(minY, bottom);
        maxY = Math.max(maxY, bottom);
      }
      assert.ok(maxZ - minZ >= 0.15, `spider ${chain.id}: travel ${maxZ - minZ} < 0.15`);
      assert.ok(maxY - minY >= 0.05, `spider ${chain.id}: lift ${maxY - minY} < 0.05`);
      assert.ok(Math.abs(minY) <= 0.06, `spider ${chain.id}: minY ${minY} not grounded`);
    }
  }

  // Serpent-kin: ground-contact spine nodes stay >= -0.06 and oscillate laterally during walk/run
  {
    const { rig } = presetById.get("serpent_kin");
    let minX = Infinity, maxX = -Infinity, minY = Infinity;
    for (let i = 0; i < 20; i++) {
      const pose = evaluatePose(rig, { clip: "walk", phase: i / 20 });
      const tailTip = mat4Translation(pose.boneTransforms[rig.spine_bone_ids[2]]);
      const bone = rig.bones.find((b) => b.id === rig.spine_bone_ids[2]);
      minX = Math.min(minX, tailTip[0]);
      maxX = Math.max(maxX, tailTip[0]);
      minY = Math.min(minY, tailTip[1] - bone.radius_y);
    }
    assert.ok(minY >= -0.06, `serpent_kin: minY ${minY} < -0.06`);
    assert.ok(maxX - minX > 0.04, `serpent_kin: expected lateral slither oscillation, got ${maxX - minX}`);
  }

  // Winged gargoyle: wing tips oscillate vertically during walk/attack
  {
    const { rig } = presetById.get("winged_gargoyle");
    const wing = rig.limb_chains.find((c) => c.role === "wing");
    assert.ok(wing, "winged_gargoyle must have wing chain");
    let minY = Infinity, maxY = -Infinity;
    for (let i = 0; i < 20; i++) {
      const pose = evaluatePose(rig, { clip: "walk", phase: i / 20 });
      const tip = mat4Translation(pose.boneTransforms[wing.tip_bone_id]);
      minY = Math.min(minY, tip[1]);
      maxY = Math.max(maxY, tip[1]);
    }
    assert.ok(maxY - minY > 0.1, `winged_gargoyle: wing oscillation ${maxY - minY} too small`);
  }
});

test("combat: melee weapons project tip_anchor forward at p=0.45 and 2H weapons lock secondary hand", () => {
  const { rig } = presetById.get("human");
  for (const weapon of weapons) {
    if (weapon.id === "unarmed") continue;
    const attackCurve = attackMap.get(weapon.attack_id);
    const pose = evaluatePose(rig, { clip: "attack", phase: 0.45, weapon, attackCurve });
    assert.ok(pose.weaponTipWorld && pose.weaponGripWorld, `${weapon.id}: missing anchors`);

    const forwardVec = v3Norm(v3Sub(pose.weaponTipWorld, pose.weaponGripWorld));
    const minDot = weapon.attack_id.startsWith("thrust") ? 0.7 : 0.35;
    const dotZ = v3Dot(forwardVec, [0, 0, 1]);
    assert.ok(
      dotZ >= minDot,
      `${weapon.id}: tip_anchor forward dot ${dotZ.toFixed(3)} < ${minDot}`
    );

    if (weapon.offhand_grip_anchor) {
      assert.ok(pose.offhandGripWorld, `${weapon.id}: missing offhandGripWorld`);
      const offhandChain = rig.limb_chains.find(
        (c) => c.role === "manipulation" && c.socket !== weapon.mount_socket
      );
      const offhandPos = mat4Translation(pose.boneTransforms[offhandChain.tip_bone_id]);
      const err = Math.hypot(
        offhandPos[0] - pose.offhandGripWorld[0],
        offhandPos[1] - pose.offhandGripWorld[1],
        offhandPos[2] - pose.offhandGripWorld[2]
      );
      assert.ok(err <= 0.08, `${weapon.id}: 2H secondary hand error ${err} > 0.08`);
    }
  }
});

test("human Tier A: relaxed unarmed idle, non-clipping walk/run, and skinned foot grounding", () => {
  const { rig } = presetById.get("human");
  const torsoMaxRx = rig.bones
    .filter((b) => b.role_tag === "spine")
    .reduce((m, b) => Math.max(m, b.radius_x || b.radius_y || 0.15), 0.15);
  const waistY = rig.bones.find((b) => b.id === "spine_1").rest_pos[1];
  const manipChains = rig.limb_chains.filter((c) => c.role === "manipulation");
  const locoChains = rig.limb_chains.filter((c) => c.role === "locomotion");

  // 1. Relaxed unarmed idle: elbows < 40 deg bend, hands below waist & outside torsoMaxRx
  const idlePose = evaluatePose(rig, { clip: "idle", phase: 0, weapon: weaponMap.get("unarmed") });
  for (const arm of manipChains) {
    const p0 = mat4Translation(idlePose.boneTransforms[arm.segments[0].bone_id]);
    const p1 = mat4Translation(idlePose.boneTransforms[arm.segments[1].bone_id]);
    const p2 = mat4Translation(idlePose.boneTransforms[arm.tip_bone_id]);
    const v1 = v3Norm(v3Sub(p1, p0));
    const v2 = v3Norm(v3Sub(p2, p1));
    const bendDeg = Math.acos(Math.min(1, Math.max(-1, v3Dot(v1, v2)))) * (180 / Math.PI);
    assert.ok(bendDeg < 40, `human idle ${arm.id}: elbow bend ${bendDeg.toFixed(1)} >= 40 deg`);
    assert.ok(p2[1] < waistY, `human idle ${arm.id}: hand y=${p2[1].toFixed(3)} not below waist=${waistY.toFixed(3)}`);
    assert.ok(
      Math.abs(p2[0]) > torsoMaxRx + 0.04,
      `human idle ${arm.id}: hand |x|=${Math.abs(p2[0]).toFixed(3)} too close to torsoMaxRx=${torsoMaxRx.toFixed(3)}`
    );
  }

  // 2. Upright gaze (head pitch within +-15 deg), skinned foot bottoms grounded, and forearms/elbows clear of torso
  for (const clip of ["idle", "walk", "run"]) {
    let minFootY = Infinity;
    let maxKneeAngle = 0;
    for (let i = 0; i < 20; i++) {
      const pose = evaluatePose(rig, { clip, phase: i / 20, weapon: weaponMap.get("unarmed") });
      const headM = pose.boneTransforms[rig.head_bone_id];
      // Local +Z forward vector of head in world space is column 2: (headM[8], headM[9], headM[10])
      const headPitchDeg = Math.asin(Math.max(-1, Math.min(1, headM[9]))) * (180 / Math.PI);
      assert.ok(
        Math.abs(headPitchDeg) <= 15,
        `human ${clip}: head pitch ${headPitchDeg.toFixed(1)} deg outside +-15 deg`
      );

      const skinned = computeSkinnedVertexPositions(rig, pose);
      for (let v = 0; v < rig.skin_mesh.vertex_count; v++) {
        minFootY = Math.min(minFootY, skinned[v * 3 + 1]);
      }
      for (const arm of manipChains) {
        const elbow = mat4Translation(pose.boneTransforms[arm.segments[1].bone_id]);
        const hand = mat4Translation(pose.boneTransforms[arm.tip_bone_id]);
        assert.ok(
          Math.abs(elbow[0]) > torsoMaxRx,
          `human ${clip}: elbow |x|=${Math.abs(elbow[0]).toFixed(3)} clipped torsoMaxRx=${torsoMaxRx.toFixed(3)}`
        );
        assert.ok(
          Math.abs(hand[0]) > torsoMaxRx + 0.04,
          `human ${clip}: hand |x|=${Math.abs(hand[0]).toFixed(3)} clipped torsoMaxRx=${torsoMaxRx.toFixed(3)}`
        );
      }
      if (clip === "walk") {
        for (const leg of locoChains) {
          const hip = mat4Translation(pose.boneTransforms[leg.segments[0].bone_id]);
          const knee = mat4Translation(pose.boneTransforms[leg.segments[1].bone_id]);
          const foot = mat4Translation(pose.boneTransforms[leg.tip_bone_id]);
          const u1 = v3Norm(v3Sub(hip, knee));
          const u2 = v3Norm(v3Sub(foot, knee));
          const kneeAngle = Math.acos(Math.max(-1, Math.min(1, v3Dot(u1, u2)))) * (180 / Math.PI);
          maxKneeAngle = Math.max(maxKneeAngle, kneeAngle);
        }
      }
    }
    assert.ok(
      minFootY >= -0.04 && minFootY <= 0.04,
      `human ${clip}: skinned min_y=${minFootY.toFixed(4)} outside [-0.04, 0.04]`
    );
    if (clip === "walk") {
      assert.ok(
        maxKneeAngle >= 155,
        `human walk: max support knee extension ${maxKneeAngle.toFixed(1)} < 155 deg`
      );
    }
  }

  // 3. Stance feet move strictly backward along -Z during stance phase
  for (const chain of locoChains) {
    const pStart = evaluatePose(rig, { clip: "walk", phase: (chain.phase + 0.05) % 1 });
    const pEnd = evaluatePose(rig, { clip: "walk", phase: (chain.phase + 0.45) % 1 });
    const zStart = mat4Translation(pStart.boneTransforms[chain.tip_bone_id])[2];
    const zEnd = mat4Translation(pEnd.boneTransforms[chain.tip_bone_id])[2];
    assert.ok(zEnd < zStart, `human walk ${chain.id}: stance Z did not move backward (${zStart.toFixed(3)} -> ${zEnd.toFixed(3)})`);
  }
});

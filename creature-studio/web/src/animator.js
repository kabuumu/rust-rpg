// Pure topology-driven procedural animation evaluator (zero preset/species/bone-name checks).
import {
  clamp,
  lerp,
  mat4FromQuatTranslation,
  mat4FromTranslation,
  mat4Mul,
  mat4TransformPoint,
  mat4Translation,
  quatFromAxisAngle,
  quatFromEulerDeg,
  quatIdentity,
  quatMul,
  quatNorm,
  solveConstrainedFabrik,
  v3Add,
  v3Scale,
  v3Sub,
} from "./ik_solver.js";

function evalAttackKeyframes(keyframes, p) {
  if (!keyframes || keyframes.length === 0) {
    return {
      target_offset_rel: [0, 0, 0],
      wrist_pitch_deg: 0,
      wrist_yaw_deg: 0,
      spine_twist_deg: 0,
      spine_pitch_deg: 0,
      jaw_open_deg: 0,
      lunge_z: 0,
    };
  }
  const phase = clamp(p, 0, 1);
  let i0 = 0;
  for (let i = 0; i < keyframes.length - 1; i++) {
    if (phase >= keyframes[i].p && phase <= keyframes[i + 1].p) {
      i0 = i;
      break;
    }
  }
  const i1 = Math.min(i0 + 1, keyframes.length - 1);
  const k0 = keyframes[i0];
  const k1 = keyframes[i1];
  const span = Math.max(1e-5, k1.p - k0.p);
  const rawT = clamp((phase - k0.p) / span, 0, 1);
  // Smoothstep cubic easing between keyframes
  const t = rawT * rawT * (3 - 2 * rawT);

  return {
    target_offset_rel: [
      lerp(k0.target_offset_rel[0], k1.target_offset_rel[0], t),
      lerp(k0.target_offset_rel[1], k1.target_offset_rel[1], t),
      lerp(k0.target_offset_rel[2], k1.target_offset_rel[2], t),
    ],
    wrist_pitch_deg: lerp(k0.wrist_pitch_deg, k1.wrist_pitch_deg, t),
    wrist_yaw_deg: lerp(k0.wrist_yaw_deg, k1.wrist_yaw_deg, t),
    spine_twist_deg: lerp(k0.spine_twist_deg, k1.spine_twist_deg, t),
    spine_pitch_deg: lerp(k0.spine_pitch_deg, k1.spine_pitch_deg, t),
    jaw_open_deg: lerp(k0.jaw_open_deg, k1.jaw_open_deg, t),
    lunge_z: lerp(k0.lunge_z, k1.lunge_z, t),
  };
}

function buildStepArcSample(chain, stride, lift, duty, cycle) {
  if (cycle < duty) {
    const u = cycle / duty;
    const zOff = lerp(0.5 * stride, -0.5 * stride, u);
    return { pos: [chain.rest_foothold[0], chain.rest_foothold[1], chain.rest_foothold[2] + zOff], inStance: true, swingU: 0 };
  }
  const u = (cycle - duty) / (1 - duty);
  const zOff = lerp(-0.5 * stride, 0.5 * stride, u);
  const yOff = Math.sin(Math.PI * u) * lift;
  return { pos: [chain.rest_foothold[0], chain.rest_foothold[1] + yOff, chain.rest_foothold[2] + zOff], inStance: false, swingU: u };
}

export function evaluatePose(rig, state) {
  const clip = state?.clip || "idle";
  const p = ((state?.phase ?? 0) % 1 + 1) % 1;
  const weapon = state?.weapon || null;
  const attackCurve = state?.attackCurve || null;

  const boneMap = new Map();
  for (const b of rig.bones) {
    boneMap.set(b.id, b);
  }

  const boneTransforms = {};
  const ikTargets = [];
  const stepArcs = [];

  const locoChains = rig.limb_chains.filter((c) => c.role === "locomotion");
  const manipChains = rig.limb_chains.filter((c) => c.role === "manipulation");
  const wingChains = rig.limb_chains.filter((c) => c.role === "wing");

  const avgLift =
    locoChains.length > 0
      ? locoChains.reduce((s, c) => s + c.step_lift, 0) / locoChains.length
      : 0.08 * rig.scale;

  const kf =
    clip === "attack" && attackCurve
      ? evalAttackKeyframes(attackCurve.keyframes, p)
      : null;

  // 1. Root & spine kinematics
  const rootBone = boneMap.get("root");
  let rootOffset = [0, 0, 0];
  let rootQuat = quatIdentity();

  if (clip === "idle") {
    rootOffset[1] = Math.sin(p * Math.PI * 2) * 0.008 * rig.scale;
  } else if (clip === "walk") {
    rootOffset[1] = Math.abs(Math.sin(p * Math.PI * 2)) * avgLift * 0.10;
    rootQuat = quatFromEulerDeg(3, 0, 0);
  } else if (clip === "run") {
    rootOffset[1] = Math.abs(Math.sin(p * Math.PI * 2)) * avgLift * 0.10;
    rootQuat = quatFromEulerDeg(8, 0, 0);
  } else if (clip === "stagger") {
    const recoil = Math.sin(Math.min(1, p * 1.4) * Math.PI);
    rootOffset[2] = -0.10 * rig.scale * recoil;
    rootOffset[1] = -0.03 * rig.scale * recoil;
    rootQuat = quatFromEulerDeg(-6 * recoil, 4 * recoil, 0);
  } else if (clip === "attack" && kf) {
    rootOffset[2] = kf.lunge_z * rig.scale;
    rootQuat = quatFromEulerDeg(kf.spine_pitch_deg * 0.35, kf.spine_twist_deg * 0.35, 0);
  }

  const rootWorldPos = v3Add(rootBone.local_offset, rootOffset);
  boneTransforms.root = mat4FromQuatTranslation(rootQuat, rootWorldPos);

  const spineCount = rig.spine_bone_ids.length;
  const totalFlex = rig.spine_bone_ids.reduce(
    (acc, id) => acc + Math.max(0.05, boneMap.get(id).flexibility),
    0
  );

  // Build ground-contact index lookup
  const groundContactSet = new Set();
  for (const [start, end] of rig.ground_contact_runs || []) {
    for (let idx = start; idx <= end; idx++) {
      groundContactSet.add(idx);
    }
  }

  for (let i = 0; i < spineCount; i++) {
    const id = rig.spine_bone_ids[i];
    const bone = boneMap.get(id);
    const parentMat = boneTransforms[bone.parent];
    const flexW = bone.flexibility / Math.max(0.1, totalFlex);

    let rx = 0, ry = 0, rz = 0;
    let extraOffset = [0, 0, 0];

    if (clip === "idle") {
      rx = Math.sin(p * Math.PI * 2 + i * 0.5) * 1.0 * bone.flexibility;
      ry = Math.sin(p * Math.PI * 2 + i * 0.8) * 1.8 * bone.flexibility;
    } else if (clip === "walk" || clip === "run") {
      const amp = clip === "run" ? 1.5 : 1.0;
      if (groundContactSet.has(i)) {
        // Traveling lateral slither wave on ground-contact spine nodes
        const wave = Math.sin(p * Math.PI * 2 - i * 0.9);
        ry = wave * 18.0 * bone.flexibility * amp;
        extraOffset[0] = wave * 0.04 * rig.scale * bone.flexibility;
      } else {
        ry = Math.sin(p * Math.PI * 2 + i * 0.35) * 5.0 * bone.flexibility * amp;
        rx = Math.cos(p * Math.PI * 4) * 1.5 * bone.flexibility * amp;
      }
    } else if (clip === "stagger") {
      const recoil = Math.sin(Math.min(1, p * 1.4) * Math.PI);
      rx = -6.0 * recoil * flexW;
    } else if (clip === "attack" && kf) {
      rx = kf.spine_pitch_deg * flexW * 1.1;
      ry = kf.spine_twist_deg * flexW * 1.1;
      if (attackCurve.effector === "rear_spine" && i <= Math.floor(spineCount * 0.5)) {
        ry += kf.target_offset_rel[0] * 45.0 * bone.flexibility;
        rx += kf.target_offset_rel[1] * 25.0 * bone.flexibility;
      }
    }

    const localMat = mat4FromQuatTranslation(
      quatFromEulerDeg(rx, ry, rz),
      v3Add(bone.local_offset, extraOffset)
    );
    let worldMat = mat4Mul(parentMat, localMat);
    if (bone.ground_contact && worldMat[13] < bone.radius_y) {
      worldMat = [...worldMat];
      worldMat[13] = bone.radius_y;
    }
    boneTransforms[id] = worldMat;
  }

  // Head & Jaw
  const headBone = boneMap.get(rig.head_bone_id);
  const headParentMat = boneTransforms[headBone.parent];
  let headRx = 0, headRy = 0;
  let headOffset = [0, 0, 0];
  if (clip === "idle") {
    headRy = Math.sin(p * Math.PI * 2) * 3.5;
    headRx = Math.cos(p * Math.PI * 2) * 1.0;
  } else if (clip === "walk") {
    headRx = -2.5;
  } else if (clip === "run") {
    headRx = -6.5;
  } else if (clip === "attack" && kf && attackCurve.effector === "head") {
    headRx = kf.spine_pitch_deg * 0.45;
    headOffset = [
      kf.target_offset_rel[0] * rig.scale * 0.5,
      kf.target_offset_rel[1] * rig.scale * 0.5,
      kf.target_offset_rel[2] * rig.scale * 0.6,
    ];
  } else if (clip === "stagger") {
    const recoil = Math.sin(Math.min(1, p * 1.4) * Math.PI);
    headRx = -4.0 * recoil;
  }
  boneTransforms[headBone.id] = mat4Mul(
    headParentMat,
    mat4FromQuatTranslation(quatFromEulerDeg(headRx, headRy, 0), v3Add(headBone.local_offset, headOffset))
  );

  if (rig.jaw_bone_id) {
    const jawBone = boneMap.get(rig.jaw_bone_id);
    const jawOpen =
      clip === "attack" && kf
        ? kf.jaw_open_deg
        : clip === "idle"
          ? (Math.sin(p * Math.PI * 2) * 0.5 + 0.5) * 4.0
          : clip === "run"
            ? 10.0
            : 2.0;
    boneTransforms[jawBone.id] = mat4Mul(
      boneTransforms[headBone.id],
      mat4FromQuatTranslation(quatFromEulerDeg(jawOpen, 0, 0), jawBone.local_offset)
    );
  }

  // 2. Locomotion chains (unified constrained N-segment FABRIK)
  const duty = clip === "run" ? 0.38 : 0.55;
  for (const chain of locoChains) {
    const seg0Bone = boneMap.get(chain.segments[0].bone_id);
    const parentMat = boneTransforms[chain.spine_bone_id];
    const rootPos = mat4TransformPoint(parentMat, seg0Bone.local_offset);

    let targetPos = [...chain.rest_foothold];
    if (clip === "walk" || clip === "run") {
      const legLen = chain.segments.reduce((s, seg) => s + seg.length, 0);
      const stride = chain.stride_length * (clip === "run" ? 0.98 : 0.82);
      const lift = legLen * (clip === "run" ? 0.24 : 0.14);
      const cycle = ((p + chain.phase) % 1 + 1) % 1;
      targetPos = buildStepArcSample(chain, stride, lift, duty, cycle).pos;

      // Record step arc samples for debug overlay
      const arcPts = [];
      for (let s = 0; s <= 16; s++) {
        arcPts.push(buildStepArcSample(chain, stride, lift, duty, s / 16).pos);
      }
      stepArcs.push(arcPts);
    } else if (clip === "attack" && kf) {
      if (
        attackCurve.effector === "front_locomotion" &&
        chain.pair_idx === 0 &&
        chain.side_idx === 0
      ) {
        targetPos = v3Add(chain.rest_foothold, [
          kf.target_offset_rel[0] * rig.scale,
          Math.max(0, kf.target_offset_rel[1] * rig.scale),
          kf.target_offset_rel[2] * rig.scale,
        ]);
      } else {
        targetPos[2] += kf.lunge_z * rig.scale * 0.25;
      }
    }

    const solved = solveConstrainedFabrik(rootPos, targetPos, chain.segments, null, rootQuat);
    for (let si = 0; si < chain.segments.length; si++) {
      const seg = chain.segments[si];
      boneTransforms[seg.bone_id] = mat4FromQuatTranslation(
        solved.segmentQuats[si],
        solved.points[si]
      );
    }
    const tipPos = solved.points[chain.segments.length];
    const tipQuat = chain.align_to_ground
      ? quatIdentity()
      : solved.segmentQuats[chain.segments.length - 1];
    boneTransforms[chain.tip_bone_id] = mat4FromQuatTranslation(tipQuat, tipPos);
    ikTargets.push({ id: chain.id, pos: targetPos, tip: tipPos });
  }

  // 3. Wing chains (emergent sinusoidal folding & attack flare)
  for (const chain of wingChains) {
    const sign = chain.side_idx === 0 ? 1 : -1;
    const flapHz = clip === "run" ? 2 : 1;
    const flapAmp = clip === "run" ? 28 : clip === "walk" ? 16 : clip === "attack" ? 36 : 7;
    const flapDeg = Math.sin(p * Math.PI * 2 * flapHz) * flapAmp;

    let parentMat = boneTransforms[chain.spine_bone_id];
    for (let si = 0; si < chain.segments.length; si++) {
      const seg = chain.segments[si];
      const bone = boneMap.get(seg.bone_id);
      const localZ = sign * (flapDeg * (0.65 + si * 0.35));
      const localY = clip === "attack" ? -sign * 14 * Math.sin(p * Math.PI) : 0;
      const m = mat4Mul(
        parentMat,
        mat4FromQuatTranslation(quatFromEulerDeg(0, localY, localZ), bone.local_offset)
      );
      boneTransforms[seg.bone_id] = m;
      parentMat = m;
    }
    const tipBone = boneMap.get(chain.tip_bone_id);
    boneTransforms[chain.tip_bone_id] = mat4Mul(
      parentMat,
      mat4FromTranslation(tipBone.local_offset)
    );
  }

  // 4. Manipulation chains + weapon mounting + 2H secondary-hand FABRIK lock
  const mountSocket = weapon?.mount_socket || "MainHand";
  const primaryChain =
    manipChains.find((c) => c.socket === mountSocket) || manipChains[0] || null;
  const secondaryChain =
    manipChains.find((c) => c !== primaryChain) || null;

  function quatLookDir(fwd, upHint = [0, 1, 0]) {
    const fLen = Math.hypot(fwd[0], fwd[1], fwd[2]);
    const z = fLen > 1e-5 ? [fwd[0] / fLen, fwd[1] / fLen, fwd[2] / fLen] : [0, 0, 1];
    let x = [
      upHint[1] * z[2] - upHint[2] * z[1],
      upHint[2] * z[0] - upHint[0] * z[2],
      upHint[0] * z[1] - upHint[1] * z[0],
    ];
    let xLen = Math.hypot(x[0], x[1], x[2]);
    if (xLen < 1e-4) {
      x = [1, 0, 0];
      xLen = 1;
    }
    x = [x[0] / xLen, x[1] / xLen, x[2] / xLen];
    const y = [
      z[1] * x[2] - z[2] * x[1],
      z[2] * x[0] - z[0] * x[2],
      z[0] * x[1] - z[1] * x[0],
    ];
    // Convert orthonormal basis (x, y, z) to quaternion
    const trace = x[0] + y[1] + z[2];
    if (trace > 0) {
      const s = 0.5 / Math.sqrt(trace + 1.0);
      return quatNorm([(y[2] - z[1]) * s, (z[0] - x[2]) * s, (x[1] - y[0]) * s, 0.25 / s]);
    } else if (x[0] > y[1] && x[0] > z[2]) {
      const s = 2.0 * Math.sqrt(1.0 + x[0] - y[1] - z[2]);
      return quatNorm([0.25 * s, (x[1] + y[0]) / s, (z[0] + x[2]) / s, (y[2] - z[1]) / s]);
    } else if (y[1] > z[2]) {
      const s = 2.0 * Math.sqrt(1.0 + y[1] - x[0] - z[2]);
      return quatNorm([(x[1] + y[0]) / s, 0.25 * s, (y[2] + z[1]) / s, (z[0] - x[2]) / s]);
    } else {
      const s = 2.0 * Math.sqrt(1.0 + z[2] - x[0] - y[1]);
      return quatNorm([(z[0] + x[2]) / s, (y[2] + z[1]) / s, 0.25 * s, (x[1] - y[0]) / s]);
    }
  }

  const socketWorldMats = {};

  function solveManipChain(chain, targetPos, wristPitchDeg = 0, wristYawDeg = 0) {
    const seg0Bone = boneMap.get(chain.segments[0].bone_id);
    const shoulderMat = boneTransforms[chain.spine_bone_id];
    const rootPos = mat4TransformPoint(shoulderMat, seg0Bone.local_offset);
    const solved = solveConstrainedFabrik(rootPos, targetPos, chain.segments, null, rootQuat);
    for (let si = 0; si < chain.segments.length; si++) {
      boneTransforms[chain.segments[si].bone_id] = mat4FromQuatTranslation(
        solved.segmentQuats[si],
        solved.points[si]
      );
    }
    const n = chain.segments.length;
    const tipPos = solved.points[n];
    // Keep skinned hand bone twist-aligned with forearm to prevent wrist candy-wrapper pinching
    const skinTipQuat = solved.segmentQuats[n - 1];
    boneTransforms[chain.tip_bone_id] = mat4FromQuatTranslation(skinTipQuat, tipPos);

    // Build bind-pose-independent weapon socket orientation from live forearm direction
    const forearmDir = v3Sub(solved.points[n], solved.points[n - 1]);
    const handBaseQuat = quatLookDir(forearmDir, [0, 1, 0]);
    const wristRot = quatFromEulerDeg(wristPitchDeg, wristYawDeg, 0);
    const socketQuat = quatNorm(quatMul(handBaseQuat, wristRot));
    socketWorldMats[chain.tip_bone_id] = mat4FromQuatTranslation(socketQuat, tipPos);

    ikTargets.push({ id: chain.id, pos: targetPos, tip: tipPos });
  }

  const torsoMaxRx = rig.bones
    .filter((b) => b.role_tag === "spine")
    .reduce((m, b) => Math.max(m, b.radius_x || b.radius_y || 0.15), 0.15);

  for (const chain of manipChains) {
    const seg0Bone = boneMap.get(chain.segments[0].bone_id);
    const shoulderPos = mat4TransformPoint(
      boneTransforms[chain.spine_bone_id],
      seg0Bone.local_offset
    );
    const sign = chain.side_idx === 0 ? 1 : -1;
    const armLen = chain.segments.reduce((s, seg) => s + seg.length, 0);
    const armed = Boolean(weapon && weapon.id !== "unarmed");
    const minClearX = Math.max(
      Math.abs(shoulderPos[0]) + 0.03 * rig.scale,
      torsoMaxRx + 0.075 * rig.scale
    );

    if (
      chain === primaryChain &&
      clip === "attack" &&
      kf &&
      attackCurve.effector === "manipulation"
    ) {
      const targetPos = v3Add(shoulderPos, [
        sign * kf.target_offset_rel[0] * rig.scale,
        (kf.target_offset_rel[1] - 0.12) * rig.scale,
        kf.target_offset_rel[2] * rig.scale,
      ]);
      solveManipChain(chain, targetPos, kf.wrist_pitch_deg, sign * kf.wrist_yaw_deg);
    } else if (clip === "walk" || clip === "run") {
      if (armed && chain === primaryChain) {
        const bob = Math.sin(p * Math.PI * 2) * 0.03 * rig.scale;
        const guard = v3Add(shoulderPos, [
          sign * 0.08 * rig.scale,
          (-0.22 + bob) * rig.scale,
          0.32 * rig.scale,
        ]);
        solveManipChain(chain, guard, 0, 0);
      } else {
        const swingPhase = p + (chain.side_idx === 0 ? 0.5 : 0.0);
        const swingAmp = clip === "run" ? 0.34 : 0.24;
        const swingZ = Math.sin(swingPhase * Math.PI * 2) * swingAmp * armLen;
        const swingY = Math.abs(Math.sin(swingPhase * Math.PI * 2)) * 0.04 * armLen;
        const targetPos = [
          sign * minClearX,
          shoulderPos[1] - 0.86 * armLen + swingY,
          shoulderPos[2] + 0.08 * armLen + swingZ,
        ];
        solveManipChain(chain, targetPos, 0, 0);
      }
    } else if (!armed) {
      // Relaxed unarmed idle / stagger: arms hang naturally at sides with gentle ~18 deg elbow bend
      const breathe = Math.sin(p * Math.PI * 2) * 0.012 * rig.scale;
      const targetPos = [
        sign * minClearX,
        shoulderPos[1] - 0.955 * armLen + breathe,
        shoulderPos[2] + 0.05 * armLen,
      ];
      solveManipChain(chain, targetPos, 0, 0);
    } else {
      const breathe = Math.sin(p * Math.PI * 2) * 0.015 * rig.scale;
      const guard = v3Add(shoulderPos, [
        sign * 0.08 * rig.scale,
        (-0.26 + breathe) * rig.scale,
        0.28 * rig.scale,
      ]);
      solveManipChain(chain, guard, 0, 0);
    }
  }

  // 5. Anchor-first weapon mounting & 2H secondary hand lock
  let weaponWorldMatrix = null;
  let weaponTipWorld = null;
  let weaponGripWorld = null;
  let offhandGripWorld = null;
  let offhandShieldMatrix = null;

  if (weapon && primaryChain && boneTransforms[primaryChain.tip_bone_id]) {
    const socketMat =
      socketWorldMats[primaryChain.tip_bone_id] || boneTransforms[primaryChain.tip_bone_id];
    const gripOffsetMat = mat4FromTranslation(
      v3Scale(weapon.grip_offset || [0, 0, 0], rig.scale)
    );
    const gripRot = weapon.grip_rot_deg || [77, 0, 0];
    const gripRotMat = mat4FromQuatTranslation(
      quatFromEulerDeg(gripRot[0], gripRot[1], gripRot[2]),
      [0, 0, 0]
    );
    const negAnchorMat = mat4FromTranslation(
      v3Scale(weapon.grip_anchor || [0, 0, 0], -1)
    );

    weaponWorldMatrix = mat4Mul(
      socketMat,
      mat4Mul(gripOffsetMat, mat4Mul(gripRotMat, negAnchorMat))
    );
    weaponGripWorld = mat4TransformPoint(weaponWorldMatrix, weapon.grip_anchor || [0, 0, 0]);
    if (weapon.tip_anchor) {
      weaponTipWorld = mat4TransformPoint(weaponWorldMatrix, weapon.tip_anchor);
    }

    // 2H secondary-hand FABRIK lock
    const isTwoHanded = Boolean(weapon.offhand_grip_anchor || attackCurve?.two_handed);
    if (isTwoHanded && secondaryChain) {
      const localOffhand = weapon.offhand_grip_anchor || weapon.grip_anchor || [0, 0, 0];
      offhandGripWorld = mat4TransformPoint(weaponWorldMatrix, localOffhand);
      solveManipChain(secondaryChain, offhandGripWorld, 0, 0);
    } else if (weapon.offhand_shield && secondaryChain && boneTransforms[secondaryChain.tip_bone_id]) {
      const shMat =
        socketWorldMats[secondaryChain.tip_bone_id] || boneTransforms[secondaryChain.tip_bone_id];
      const shNeg = mat4FromTranslation(v3Scale(weapon.offhand_shield.grip_anchor || [0, 0, 0], -1));
      offhandShieldMatrix = mat4Mul(shMat, shNeg);
    }
  }

  // Active striking world point for Attack Arc Ribbon
  let activeStrikeWorld = weaponTipWorld;
  if (!activeStrikeWorld || (weapon && weapon.id === "unarmed")) {
    if (attackCurve?.effector === "head") {
      activeStrikeWorld = mat4TransformPoint(boneTransforms[rig.head_bone_id], [0, 0, 0.25 * rig.scale]);
    } else if (attackCurve?.effector === "front_locomotion" && locoChains.length > 0) {
      activeStrikeWorld = mat4Translation(boneTransforms[locoChains[0].tip_bone_id]);
    } else if (attackCurve?.effector === "rear_spine") {
      activeStrikeWorld = mat4Translation(boneTransforms[rig.spine_bone_ids[0]]);
    } else if (primaryChain) {
      activeStrikeWorld = mat4Translation(boneTransforms[primaryChain.tip_bone_id]);
    }
  }

  return {
    boneTransforms,
    ikTargets,
    stepArcs,
    weaponWorldMatrix,
    weaponTipWorld,
    weaponGripWorld,
    offhandGripWorld,
    offhandShieldMatrix,
    activeStrikeWorld,
  };
}

export function computeSkinMatrices(rig, boneTransforms) {
  const mats = new Array(rig.bones.length);
  for (let i = 0; i < rig.bones.length; i++) {
    const b = rig.bones[i];
    const worldM = boneTransforms[b.id];
    const invBind = mat4FromTranslation([-b.rest_pos[0], -b.rest_pos[1], -b.rest_pos[2]]);
    mats[i] = mat4Mul(worldM, invBind);
  }
  return mats;
}

export function computeSkinnedVertexPositions(rig, pose) {
  const sm = rig.skin_mesh;
  const skinMats = computeSkinMatrices(rig, pose.boneTransforms);
  const out = new Float32Array(sm.vertex_count * 3);
  for (let v = 0; v < sm.vertex_count; v++) {
    const px = sm.positions[v * 3];
    const py = sm.positions[v * 3 + 1];
    const pz = sm.positions[v * 3 + 2];
    let ox = 0, oy = 0, oz = 0;
    for (let k = 0; k < 4; k++) {
      const w = sm.joint_weights[v * 4 + k];
      if (w <= 0) continue;
      const m = skinMats[sm.joint_indices[v * 4 + k]];
      ox += w * (m[0] * px + m[4] * py + m[8] * pz + m[12]);
      oy += w * (m[1] * px + m[5] * py + m[9] * pz + m[13]);
      oz += w * (m[2] * px + m[6] * py + m[10] * pz + m[14]);
    }
    out[v * 3] = ox;
    out[v * 3 + 1] = oy;
    out[v * 3 + 2] = oz;
  }
  return out;
}

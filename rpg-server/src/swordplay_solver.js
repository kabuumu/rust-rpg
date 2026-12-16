(() => {
  "use strict";

  const DEG2RAD = Math.PI / 180;
  const MAX_JOINTS = 72;

  // --- Vector, Quaternion & Matrix Math ---
  function vecAdd(a, b) {
    return [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
  }
  function vecSub(a, b) {
    return [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
  }
  function vecScale(v, s) {
    return [v[0] * s, v[1] * s, v[2] * s];
  }
  function vecDot(a, b) {
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  }
  function vecCross(a, b) {
    return [
      a[1] * b[2] - a[2] * b[1],
      a[2] * b[0] - a[0] * b[2],
      a[0] * b[1] - a[1] * b[0],
    ];
  }
  function vecLen(v) {
    return Math.hypot(v[0], v[1], v[2]);
  }
  function vecNormalize(v, fallback = [0, 1, 0]) {
    const l = Math.hypot(v[0], v[1], v[2]);
    return l > 1e-6 ? [v[0] / l, v[1] / l, v[2] / l] : fallback.slice();
  }
  function vecLerp(a, b, t) {
    return [
      a[0] + (b[0] - a[0]) * t,
      a[1] + (b[1] - a[1]) * t,
      a[2] + (b[2] - a[2]) * t,
    ];
  }
  function clamp(v, lo, hi) {
    return v < lo ? lo : v > hi ? hi : v;
  }
  function smoothstep(edge0, edge1, x) {
    if (edge1 <= edge0) return x >= edge1 ? 1 : 0;
    const t = clamp((x - edge0) / (edge1 - edge0), 0, 1);
    return t * t * (3 - 2 * t);
  }
  function smootherstep(edge0, edge1, x) {
    if (edge1 <= edge0) return x >= edge1 ? 1 : 0;
    const t = clamp((x - edge0) / (edge1 - edge0), 0, 1);
    return t * t * t * (t * (t * 6 - 15) + 10);
  }

  function quatIdentity() {
    return [0, 0, 0, 1];
  }
  function quatNormalize(q) {
    const l = Math.hypot(q[0], q[1], q[2], q[3]) || 1;
    return [q[0] / l, q[1] / l, q[2] / l, q[3] / l];
  }
  function quatMul(a, b) {
    const ax = a[0], ay = a[1], az = a[2], aw = a[3];
    const bx = b[0], by = b[1], bz = b[2], bw = b[3];
    return [
      aw * bx + ax * bw + ay * bz - az * by,
      aw * by - ax * bz + ay * bw + az * bx,
      aw * bz + ax * by - ay * bx + az * bw,
      aw * bw - ax * bx - ay * by - az * bz,
    ];
  }
  function quatConjugate(q) {
    return [-q[0], -q[1], -q[2], q[3]];
  }
  function quatRotateVec(q, v) {
    const qx = q[0], qy = q[1], qz = q[2], qw = q[3];
    const vx = v[0], vy = v[1], vz = v[2];
    const tx = 2 * (qy * vz - qz * vy);
    const ty = 2 * (qz * vx - qx * vz);
    const tz = 2 * (qx * vy - qy * vx);
    return [
      vx + qw * tx + (qy * tz - qz * ty),
      vy + qw * ty + (qz * tx - qx * tz),
      vz + qw * tz + (qx * ty - qy * tx),
    ];
  }
  function quatFromAxisAngle(axis, rad) {
    const half = rad * 0.5;
    const s = Math.sin(half);
    const a = vecNormalize(axis);
    return [a[0] * s, a[1] * s, a[2] * s, Math.cos(half)];
  }
  // Euler XYZ intrinsic (matching glam EulerRot::XYZ = Rx * Ry * Rz)
  function quatFromEulerXYZ(rx, ry, rz) {
    const qx = quatFromAxisAngle([1, 0, 0], rx);
    const qy = quatFromAxisAngle([0, 1, 0], ry);
    const qz = quatFromAxisAngle([0, 0, 1], rz);
    return quatNormalize(quatMul(qx, quatMul(qy, qz)));
  }
  function quatSlerp(a, b, t) {
    let ax = a[0], ay = a[1], az = a[2], aw = a[3];
    let bx = b[0], by = b[1], bz = b[2], bw = b[3];
    let dot = ax * bx + ay * by + az * bz + aw * bw;
    if (dot < 0) {
      dot = -dot;
      bx = -bx; by = -by; bz = -bz; bw = -bw;
    }
    if (dot > 0.9995) {
      return quatNormalize([
        ax + t * (bx - ax),
        ay + t * (by - ay),
        az + t * (bz - az),
        aw + t * (bw - aw),
      ]);
    }
    const theta0 = Math.acos(clamp(dot, -1, 1));
    const theta = theta0 * t;
    const sinTheta = Math.sin(theta);
    const sinTheta0 = Math.sin(theta0);
    const s0 = Math.cos(theta) - dot * (sinTheta / sinTheta0);
    const s1 = sinTheta / sinTheta0;
    return [
      s0 * ax + s1 * bx,
      s0 * ay + s1 * by,
      s0 * az + s1 * bz,
      s0 * aw + s1 * bw,
    ];
  }
  function quatFromRotationArc(from, to) {
    const f = vecNormalize(from);
    const t = vecNormalize(to);
    const dot = clamp(vecDot(f, t), -1, 1);
    if (dot > 0.99999) return quatIdentity();
    if (dot < -0.99999) {
      const ref = Math.abs(f[0]) < 0.85 ? [1, 0, 0] : [0, 0, 1];
      const axis = vecNormalize(vecCross(f, ref));
      return [axis[0], axis[1], axis[2], 0];
    }
    const c = vecCross(f, t);
    return quatNormalize([c[0], c[1], c[2], 1 + dot]);
  }
  function rotateFrameToTangent(restRot, newTangent) {
    const restT = vecNormalize(quatRotateVec(restRot, [0, 1, 0]));
    const targetT = vecNormalize(newTangent, restT);
    const arc = quatFromRotationArc(restT, targetT);
    return quatNormalize(quatMul(arc, restRot));
  }

  function mat4Identity() {
    return new Float32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
  }
  function mat4Mul(a, b) {
    const out = new Float32Array(16);
    for (let c = 0; c < 4; c++) {
      const b0 = b[c * 4], b1 = b[c * 4 + 1], b2 = b[c * 4 + 2], b3 = b[c * 4 + 3];
      out[c * 4] = a[0] * b0 + a[4] * b1 + a[8] * b2 + a[12] * b3;
      out[c * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9] * b2 + a[13] * b3;
      out[c * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
      out[c * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
    }
    return out;
  }
  function mat4FromTRS(t, q, s = [1, 1, 1]) {
    const x = q[0], y = q[1], z = q[2], w = q[3];
    const x2 = x + x, y2 = y + y, z2 = z + z;
    const xx = x * x2, xy = x * y2, xz = x * z2;
    const yy = y * y2, yz = y * z2, zz = z * z2;
    const wx = w * x2, wy = w * y2, wz = w * z2;
    const sx = s[0], sy = s[1], sz = s[2];
    return new Float32Array([
      (1 - (yy + zz)) * sx, (xy + wz) * sx, (xz - wy) * sx, 0,
      (xy - wz) * sy, (1 - (xx + zz)) * sy, (yz + wx) * sy, 0,
      (xz + wy) * sz, (yz - wx) * sz, (1 - (xx + yy)) * sz, 0,
      t[0], t[1], t[2], 1,
    ]);
  }
  function mat4FromBasisOrigin(xAxis, yAxis, zAxis, origin) {
    return new Float32Array([
      xAxis[0], xAxis[1], xAxis[2], 0,
      yAxis[0], yAxis[1], yAxis[2], 0,
      zAxis[0], zAxis[1], zAxis[2], 0,
      origin[0], origin[1], origin[2], 1,
    ]);
  }
  function transformPoint(m, p) {
    return [
      m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
      m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
      m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ];
  }

  // Analytical 2-bone IK solver with pole-vector plane control
  function solveTwoBoneIK(rootPos, l1, l2, target, poleHint, minMargin = 0.015, maxRatio = 0.992) {
    const dir = vecSub(target, rootPos);
    const dist = vecLen(dir);
    const minReach = Math.abs(l1 - l2) + minMargin;
    const maxReach = (l1 + l2) * maxRatio;
    const d = clamp(dist, minReach, Math.max(minReach + 0.005, maxReach));
    const dHat = dist > 1e-5 ? vecScale(dir, 1 / dist) : [0, -1, 0];

    const cosA = clamp((l1 * l1 + d * d - l2 * l2) / (2 * l1 * d), -1, 1);
    const sinA = Math.sqrt(Math.max(0, 1 - cosA * cosA));

    let bend = vecSub(poleHint, vecScale(dHat, vecDot(poleHint, dHat)));
    if (vecLen(bend) < 1e-4) {
      const ref = Math.abs(dHat[1]) < 0.85 ? [0, 1, 0] : [0, 0, 1];
      bend = vecCross(dHat, ref);
    }
    bend = vecNormalize(bend);

    const midPos = vecAdd(
      vecAdd(rootPos, vecScale(dHat, l1 * cosA)),
      vecScale(bend, l1 * sinA)
    );
    const endPos = vecAdd(rootPos, vecScale(dHat, d));
    return { rootPos, midPos, endPos };
  }

  // --- Topology-driven Skinned Rig Analyzer ---
  // Works on any asset-forge GLB skeleton (discovers spine, head, legs, arms, cloak, sockets from extras & hierarchy).
  const rigCache = new WeakMap();

  function analyzeSkinnedRig(model) {
    if (!model || !model.nodes || !model.skin) return null;
    if (rigCache.has(model)) return rigCache.get(model);

    const nodes = model.nodes;
    const restPos = new Array(nodes.length);
    const restRot = new Array(nodes.length);
    const visit = (idx, pPos, pRot) => {
      const n = nodes[idx];
      const t = n.translation || [0, 0, 0];
      const r = n.rotation || [0, 0, 0, 1];
      const wp = vecAdd(pPos, quatRotateVec(pRot, t));
      const wr = quatNormalize(quatMul(pRot, r));
      restPos[idx] = wp;
      restRot[idx] = wr;
      for (const c of (n.children || [])) visit(c, wp, wr);
    };
    for (const r of (model.sceneRoots || [])) {
      visit(r, [0, 0, 0], quatIdentity());
    }

    const jointByNodeIdx = new Map();
    for (const j of model.skin.joints) {
      jointByNodeIdx.set(j.nodeIdx, j);
    }

    // Group bone nodes by extras.chain
    const chainMap = new Map();
    const socketsByParentNode = new Map();
    for (const n of nodes) {
      const ex = n.extras || null;
      if (ex && ex.kind === "bone" && ex.chain) {
        if (!chainMap.has(ex.chain)) chainMap.set(ex.chain, []);
        const joint = jointByNodeIdx.get(n.idx);
        chainMap.get(ex.chain).push({
          nodeIdx: n.idx,
          name: n.name,
          chain: ex.chain,
          segment: ex.segment ?? 0,
          length: ex.length ?? 0.2,
          jointIndex: joint ? joint.index : -1,
          parentNodeIdx: n.parent,
          restPos: restPos[n.idx] || [0, 0, 0],
          restRot: restRot[n.idx] || quatIdentity(),
        });
      } else if (ex && ex.kind === "socket") {
        if (!socketsByParentNode.has(n.parent)) socketsByParentNode.set(n.parent, []);
        socketsByParentNode.get(n.parent).push({
          nodeIdx: n.idx,
          name: n.name,
          parentNodeIdx: n.parent,
          localT: n.translation || [0, 0, 0],
          localR: n.rotation || [0, 0, 0, 1],
          restPos: restPos[n.idx] || [0, 0, 0],
          restRot: restRot[n.idx] || quatIdentity(),
        });
      }
    }

    const chains = [];
    for (const [chainId, segs] of chainMap.entries()) {
      segs.sort((a, b) => a.segment - b.segment);
      const first = segs[0];
      const last = segs[segs.length - 1];
      const endPos = vecAdd(last.restPos, quatRotateVec(last.restRot, [0, last.length, 0]));
      const parentNode = first.parentNodeIdx >= 0 ? nodes[first.parentNodeIdx] : null;
      const isRootBone = !(parentNode && parentNode.extras && parentNode.extras.kind === "bone");
      const chainSockets = [];
      for (const s of segs) {
        const list = socketsByParentNode.get(s.nodeIdx);
        if (list) chainSockets.push(...list);
      }
      const totalLength = segs.reduce((acc, s) => acc + s.length, 0);
      chains.push({
        id: chainId,
        segs,
        isRootBone,
        parentNodeIdx: first.parentNodeIdx,
        startPos: first.restPos,
        endPos,
        totalLength,
        sockets: chainSockets,
      });
    }

    const spine = chains.find((c) => c.isRootBone) || chains[0] || null;
    const spineMinY = spine ? Math.min(spine.startPos[1], spine.endPos[1]) : 0.85;
    const spineMaxY = spine ? Math.max(spine.startPos[1], spine.endPos[1]) : 1.48;
    const spineMidY = (spineMinY + spineMaxY) * 0.5;

    let mainArm = null;
    let offArm = null;
    let head = null;
    let cloak = null;
    const legs = [];

    for (const c of chains) {
      if (c === spine) continue;
      if (c.sockets.some((s) => s.name === "weapon_main")) {
        mainArm = c;
        continue;
      }
      if (c.sockets.some((s) => s.name === "weapon_off")) {
        offArm = c;
        continue;
      }
      const nearTop = c.startPos[1] >= spineMidY;
      const centered = Math.abs(c.startPos[0]) < 0.08;
      const goesUp = c.endPos[1] > c.startPos[1] + 0.05;
      const goesDown = c.endPos[1] < c.startPos[1] - 0.1;
      if (nearTop && centered && goesUp) {
        head = c;
      } else if (nearTop && centered && goesDown && c.startPos[2] < 0) {
        cloak = c;
      } else if (!nearTop && goesDown) {
        legs.push(c);
      } else if (nearTop && !centered) {
        if (!mainArm && c.startPos[0] < 0) mainArm = c;
        else if (!offArm && c.startPos[0] > 0) offArm = c;
      }
    }

    // Lateral sign of main weapon arm (in human_fighter.glb, arm_r is at -X, so mainSide = -1)
    const mainSide = mainArm ? (Math.sign(mainArm.startPos[0]) || -1) : -1;
    let mainLeg = null; // same side as main arm (rear leg in orthodox stance)
    let leadLeg = null; // same side as off arm (front/lead leg in orthodox stance)
    for (const l of legs) {
      if (Math.sign(l.startPos[0]) === mainSide) mainLeg = l;
      else leadLeg = l;
    }
    if (!mainLeg && legs.length > 0) mainLeg = legs[0];
    if (!leadLeg && legs.length > 1) leadLeg = legs[1];

    const height = model.height || (head ? head.endPos[1] : 1.72);
    const pelvisY = spine ? spine.startPos[1] : 0.88;
    const shoulderY = mainArm ? mainArm.startPos[1] : 1.36;
    const armLength = mainArm ? mainArm.totalLength : 0.52;
    const legLength = mainLeg ? (mainLeg.segs[0].length + (mainLeg.segs[1] ? mainLeg.segs[1].length : 0)) : 0.76;
    const hScale = height / 1.72;

    // Anatomical High / Mid / Low hit zones in model space (scaled cleanly to any creature height)
    const bodyZones = {
      high: {
        y: Math.min(height - 0.14 * hScale, shoulderY + 0.14 * hScale),
        minY: shoulderY - 0.06 * hScale,
        maxY: height + 0.04 * hScale,
        radius: 0.20 * Math.max(0.72, hScale),
        label: "HIGH",
      },
      mid: {
        y: pelvisY + (shoulderY - pelvisY) * 0.42,
        minY: pelvisY - 0.04 * hScale,
        maxY: shoulderY - 0.06 * hScale,
        radius: 0.24 * Math.max(0.72, hScale),
        label: "MID",
      },
      low: {
        y: pelvisY * 0.62,
        minY: 0.12 * hScale,
        maxY: pelvisY - 0.04 * hScale,
        radius: 0.22 * Math.max(0.72, hScale),
        label: "LOW",
      },
    };

    const rig = {
      model,
      nodes,
      restPos,
      restRot,
      chains,
      spine,
      head,
      cloak,
      mainArm,
      offArm,
      mainLeg,
      leadLeg,
      legs,
      mainSide,
      height,
      pelvisY,
      shoulderY,
      armLength,
      legLength,
      bodyZones,
    };
    rigCache.set(model, rig);
    return rig;
  }

  // --- Declarative Weapon Style & Zone Combat Profiles ---
  // Coordinates are in canonical side-normalized space:
  //   rx > 0 = main-hand side (multiplied by rig.mainSide internally)
  //   ry     = height in meters (relative to ground y = 0)
  //   rz > 0 = forward toward opponent
  //   torso: [pitchDeg (+forward), coilDeg (+coil toward main side / windup, -unwind toward lead side), rollDeg]
  //   lunge: forward root displacement (m), drop: hip drop (m), leadStep: extra lead foot forward step (m)
  //   blade: desired blade direction [rx, ry, rz] (normalized)
  //   edge:  desired cutting-edge direction [rx, ry, rz] (orthogonalized to blade)
  const GUARD_PROFILES = {
    slash_1h: {
      hand: [0.24, 1.00, 0.28],
      blade: [-0.26, 0.78, 0.56],
      edge: [-0.20, -0.50, 0.84],
      torso: [6, 18, 0],
      drop: 0.04,
      stanceSplit: 0.16,
      offHand: [-0.26, 1.02, 0.34],
    },
    slash_2h: {
      hand: [0.12, 1.06, 0.30],
      blade: [-0.32, 0.74, 0.58],
      edge: [-0.15, -0.52, 0.84],
      torso: [7, 22, 0],
      drop: 0.05,
      stanceSplit: 0.18,
      twoHanded: true,
      defaultOffhandGripY: -0.16,
    },
    thrust_1h: {
      hand: [0.22, 1.00, 0.24],
      blade: [-0.10, 0.18, 0.98],
      edge: [0, 1, 0],
      torso: [10, 22, 0],
      drop: 0.06,
      stanceSplit: 0.18,
      offHand: [-0.26, 1.04, 0.34],
    },
    thrust_2h: {
      hand: [0.22, 0.96, -0.04],
      blade: [-0.12, 0.12, 0.98],
      edge: [0, 1, 0],
      torso: [8, 28, 0],
      drop: 0.06,
      stanceSplit: 0.22,
      twoHanded: true,
      defaultOffhandGripY: 0.44,
    },
    bludgeon_1h: {
      hand: [0.26, 1.14, 0.22],
      blade: [-0.16, 0.86, 0.48],
      edge: [0.0, -0.45, 0.89],
      torso: [6, 16, 0],
      drop: 0.04,
      stanceSplit: 0.16,
      offHand: [-0.26, 1.04, 0.34],
    },
    bludgeon_2h: {
      hand: [0.16, 1.12, 0.24],
      blade: [-0.18, 0.84, 0.50],
      edge: [0.0, -0.45, 0.89],
      torso: [8, 20, 0],
      drop: 0.05,
      stanceSplit: 0.18,
      twoHanded: true,
      defaultOffhandGripY: -0.16,
    },
    unarmed: {
      hand: [0.18, 1.16, 0.32],
      blade: [0, 0.3, 0.95],
      edge: [0, 1, 0],
      torso: [10, 20, 0],
      drop: 0.05,
      stanceSplit: 0.17,
      offHand: [-0.20, 1.20, 0.38],
    },
  };

  function getGuardProfile(style) {
    return GUARD_PROFILES[style] || GUARD_PROFILES.slash_1h;
  }

  // Build biomechanically grounded keyframes for any (attackStyle, targetZone, targetDistance, weaponInfo)
  // Keyframe phases:
  //   0.00 Guard
  //   0.18 Mid-windup (weight shifts back, hands begin chambering)
  //   0.32 Full anticipation / chamber peak
  //   0.46 Impact / Contact (fast snap through enemy zone!)
  //   0.52 Micro hit-hold / follow-through entry
  //   0.68 Committed follow-through end
  //   0.85 Recovery transition
  //   1.00 Guard
  function buildStrikeKeyframes(rig, style, zone, opts = {}) {
    const guard = getGuardProfile(style);
    const zKey = zone === "high" || zone === "low" ? zone : "mid";
    const H = rig.height / 1.72;
    const armS = rig.armLength / 0.52;
    const legS = rig.legLength / 0.76;
    const selfZoneY = rig.bodyZones[zKey].y;
    const goalY = (typeof opts.targetY === "number" && Number.isFinite(opts.targetY)) ? opts.targetY : selfZoneY;
    // Canonical 1.72m-normalized targetY for base keyframe construction
    const targetY = selfZoneY / Math.max(0.25, H);

    const targetDist = opts.targetDistance ?? 1.45;
    const contactY = opts.contactY ?? (style === "unarmed" ? 0.06 : 0.64);
    const isThrust = style === "thrust_1h" || style === "thrust_2h" || style === "unarmed";
    const isBludgeon = style === "bludgeon_1h" || style === "bludgeon_2h";
    const is2H = Boolean(guard.twoHanded);

    // Compute exact lunge & hand Z so the weapon contact point stops cleanly at the opponent's body or shield face
    const stopOffset = opts.targetBlocked ? 0.48 : 0.20;
    const targetSurfaceZ = Math.max(0.58, targetDist - stopOffset);
    const bladeForwardFactor = isThrust ? 0.96 : 0.82;
    const desiredHandWorldZ = (targetSurfaceZ - contactY * bladeForwardFactor) / Math.max(0.4, armS);
    const neutralHandReach = is2H ? 0.40 : 0.46;
    const minLunge = style === "thrust_2h" ? 0.02 : 0.10;
    const maxLunge = style === "thrust_2h" ? 0.26 : (isThrust ? 0.42 : 0.34);
    const baseLunge = clamp(desiredHandWorldZ - neutralHandReach + 0.08, minLunge, maxLunge);
    // Relative hand Z (we add rootDz directly in evaluateFighterPose, so total world Z = handImpactZ + baseLunge)
    const handImpactZ = clamp(
      desiredHandWorldZ - baseLunge,
      style === "thrust_2h" ? -0.40 : 0.24,
      is2H ? 0.46 : 0.50
    );

    // Weighty timing offset for 2H / bludgeon weapons
    const heavy = isBludgeon || style === "slash_2h";
    const wPeak = heavy ? 0.35 : 0.31;
    const hitT = heavy ? 0.48 : 0.45;
    const holdT = hitT + 0.05;
    const followT = heavy ? 0.72 : 0.67;

    const gKey = {
      t: 0.0,
      hand: guard.hand,
      blade: guard.blade,
      edge: guard.edge,
      torso: guard.torso,
      lunge: 0.0,
      drop: guard.drop,
      leadStep: 0.0,
      offHand: guard.offHand || null,
    };

    let wind1, wind2, hit, hold, follow, rec;

    if (isThrust) {
      // Linear coil-and-drive thrust tuned to High / Mid / Low target heights
      const chamberY = zKey === "high" ? 1.38 : zKey === "low" ? (style === "thrust_2h" ? 0.92 : 0.82) : 1.06;
      const strikeDrop = zKey === "low" ? 0.24 : zKey === "high" ? 0.04 : 0.10;
      const impactPitch = zKey === "high" ? 8 : zKey === "low" ? (style === "thrust_2h" ? 12 : 22) : 15;
      const impactBladeY = zKey === "high" ? 0.20 : zKey === "low" ? -0.34 : 0.02;
      const handY = zKey === "high" ? Math.min(1.42, targetY - 0.08)
        : zKey === "low" ? (style === "thrust_2h" ? 0.88 : Math.max(0.70, targetY + 0.18))
        : targetY;
      const backZ = style === "thrust_2h" ? -0.36 : -0.10;
      const thrustX = style === "thrust_2h" ? (zKey === "low" ? 0.18 : 0.24) : 0.14;
      const hitBladeX = (style === "thrust_2h" && zKey === "low" && goalY < rig.pelvisY * 0.80) ? -0.26
        : (style === "thrust_2h" && zKey === "high" && goalY > selfZoneY + 0.18) ? -0.16
        : -0.04;

      wind1 = {
        t: wPeak * 0.55,
        hand: [thrustX + 0.06, chamberY, backZ * 0.65],
        blade: [hitBladeX * 0.6, impactBladeY + 0.06, 0.96],
        edge: [0, 1, 0],
        torso: [zKey === "low" ? 10 : 2, 30, 0],
        lunge: -0.06,
        drop: zKey === "low" ? 0.12 : 0.06,
        leadStep: -0.02,
      };
      wind2 = {
        t: wPeak,
        hand: [thrustX + 0.08, chamberY + 0.02, backZ],
        blade: [hitBladeX * 0.6, impactBladeY + 0.04, 0.96],
        edge: [0, 1, 0],
        torso: [zKey === "low" ? 12 : -2, 38, 0],
        lunge: -0.09,
        drop: zKey === "low" ? 0.15 : 0.08,
        leadStep: -0.03,
      };
      hit = {
        t: hitT,
        hand: [style === "thrust_2h" ? (zKey === "low" ? 0.16 : 0.22) : 0.06, handY, handImpactZ],
        blade: [hitBladeX, impactBladeY, 0.93],
        edge: [0, 1, 0],
        torso: [impactPitch, style === "thrust_2h" && zKey === "low" ? -8 : -24, 0],
        lunge: baseLunge,
        drop: strikeDrop,
        leadStep: baseLunge * 0.95,
      };
      hold = {
        t: holdT,
        hand: [style === "thrust_2h" ? (zKey === "low" ? 0.15 : 0.20) : 0.04, handY - 0.01, handImpactZ + 0.03],
        blade: [hitBladeX, impactBladeY - 0.02, 0.93],
        edge: [0, 1, 0],
        torso: [impactPitch + 2, style === "thrust_2h" && zKey === "low" ? -10 : -26, 0],
        lunge: baseLunge + 0.02,
        drop: strikeDrop + 0.01,
        leadStep: baseLunge * 0.95,
      };
      follow = {
        t: followT,
        hand: [thrustX, (handY + guard.hand[1]) * 0.5, (handImpactZ + guard.hand[2]) * 0.45],
        blade: [-0.08, (impactBladeY + guard.blade[1]) * 0.5, 0.96],
        edge: [0, 1, 0],
        torso: [impactPitch * 0.6, -8, 0],
        lunge: baseLunge * 0.55,
        drop: (strikeDrop + guard.drop) * 0.5,
        leadStep: baseLunge * 0.5,
      };
      rec = {
        t: 0.86,
        hand: vecLerp(follow.hand, guard.hand, 0.65),
        blade: vecLerp(follow.blade, guard.blade, 0.65),
        edge: guard.edge,
        torso: [guard.torso[0] + 2, guard.torso[1] * 0.6, 0],
        lunge: baseLunge * 0.15,
        drop: guard.drop,
        leadStep: baseLunge * 0.12,
      };
    } else if (isBludgeon) {
      // Heavy percussive arcs: Overhead smash (High), Side rib-crusher (Mid), Low knee-sweeper (Low)
      if (zKey === "high") {
        wind1 = {
          t: wPeak * 0.55,
          hand: [is2H ? 0.16 : 0.24, 1.56, is2H ? 0.24 : 0.08],
          blade: [0.10, 0.68, -0.72],
          edge: [0, 0.72, 0.68],
          torso: [-10, 22, -4],
          lunge: -0.06,
          drop: 0.03,
          leadStep: -0.02,
        };
        wind2 = {
          t: wPeak,
          hand: [is2H ? 0.14 : 0.22, 1.66, is2H ? 0.24 : 0.04],
          blade: [0.08, 0.48, -0.87],
          edge: [0, 0.87, 0.48],
          torso: [-14, 26, -6],
          lunge: -0.09,
          drop: 0.03,
          leadStep: -0.03,
        };
        hit = {
          t: hitT,
          hand: [-0.02, 1.32, handImpactZ],
          blade: [-0.10, 0.24, 0.96],
          edge: [0, -0.96, 0.24],
          torso: [18, -22, 4],
          lunge: baseLunge,
          drop: 0.10,
          leadStep: baseLunge * 0.92,
        };
        hold = {
          t: holdT,
          hand: [-0.06, 1.24, handImpactZ + 0.02],
          blade: [-0.12, 0.10, 0.98],
          edge: [0, -0.98, 0.10],
          torso: [20, -24, 4],
          lunge: baseLunge + 0.02,
          drop: 0.11,
          leadStep: baseLunge * 0.92,
        };
        follow = {
          t: followT,
          hand: [-0.22, 0.94, handImpactZ * 0.75],
          blade: [-0.30, -0.44, 0.84],
          edge: [0, -0.84, -0.44],
          torso: [18, -26, 2],
          lunge: baseLunge * 0.72,
          drop: 0.12,
          leadStep: baseLunge * 0.68,
        };
      } else if (zKey === "mid") {
        wind1 = {
          t: wPeak * 0.55,
          hand: [0.40, 1.12, -0.04],
          blade: [0.80, 0.25, -0.54],
          edge: [0.54, 0.0, 0.84],
          torso: [4, 38, -5],
          lunge: -0.06,
          drop: 0.06,
          leadStep: -0.02,
        };
        wind2 = {
          t: wPeak,
          hand: [0.44, 1.10, -0.14],
          blade: [0.82, 0.16, -0.55],
          edge: [0.55, 0.0, 0.83],
          torso: [6, 46, -6],
          lunge: -0.09,
          drop: 0.07,
          leadStep: -0.03,
        };
        hit = {
          t: hitT,
          hand: [-0.04, targetY + 0.02, handImpactZ],
          blade: [-0.14, 0.02, 0.98],
          edge: [-0.98, 0.0, -0.14],
          torso: [14, -30, 5],
          lunge: baseLunge,
          drop: 0.10,
          leadStep: baseLunge * 0.92,
        };
        hold = {
          t: holdT,
          hand: [-0.12, targetY, handImpactZ],
          blade: [-0.28, -0.02, 0.96],
          edge: [-0.96, 0.0, -0.28],
          torso: [15, -34, 5],
          lunge: baseLunge + 0.01,
          drop: 0.10,
          leadStep: baseLunge * 0.92,
        };
        follow = {
          t: followT,
          hand: [-0.36, 0.96, 0.26],
          blade: [-0.84, -0.14, 0.52],
          edge: [-0.52, 0.0, -0.84],
          torso: [10, -38, 3],
          lunge: baseLunge * 0.70,
          drop: 0.08,
          leadStep: baseLunge * 0.65,
        };
      } else {
        // Low knee-sweeping bludgeon
        wind1 = {
          t: wPeak * 0.55,
          hand: [0.40, 0.82, -0.02],
          blade: [0.80, -0.30, -0.52],
          edge: [0.52, 0.0, 0.85],
          torso: [16, 36, -6],
          lunge: -0.04,
          drop: 0.14,
          leadStep: -0.02,
        };
        wind2 = {
          t: wPeak,
          hand: [0.44, 0.74, -0.12],
          blade: [0.78, -0.38, -0.50],
          edge: [0.50, 0.12, 0.85],
          torso: [20, 44, -8],
          lunge: -0.06,
          drop: 0.18,
          leadStep: -0.02,
        };
        hit = {
          t: hitT,
          hand: [-0.04, targetY + 0.14, handImpactZ],
          blade: [-0.12, -0.28, 0.95],
          edge: [-0.95, 0.10, -0.12],
          torso: [24, -28, 6],
          lunge: baseLunge,
          drop: 0.22,
          leadStep: baseLunge * 0.95,
        };
        hold = {
          t: holdT,
          hand: [-0.14, targetY + 0.12, handImpactZ - 0.02],
          blade: [-0.28, -0.26, 0.92],
          edge: [-0.92, 0.12, -0.28],
          torso: [24, -32, 6],
          lunge: baseLunge + 0.01,
          drop: 0.22,
          leadStep: baseLunge * 0.95,
        };
        follow = {
          t: followT,
          hand: [-0.34, 0.82, 0.24],
          blade: [-0.82, -0.06, 0.56],
          edge: [-0.56, 0.22, -0.80],
          torso: [16, -34, 4],
          lunge: baseLunge * 0.65,
          drop: 0.14,
          leadStep: baseLunge * 0.60,
        };
      }
      rec = {
        t: 0.87,
        hand: [
          follow.hand[0] * 0.30 + guard.hand[0] * 0.70,
          follow.hand[1] * 0.30 + guard.hand[1] * 0.70,
          Math.max(0.36, follow.hand[2] * 0.30 + guard.hand[2] * 0.70 + 0.08),
        ],
        blade: vecLerp(follow.blade, guard.blade, 0.68),
        edge: guard.edge,
        torso: [guard.torso[0] + 2, guard.torso[1] * 0.55, 0],
        lunge: baseLunge * 0.18,
        drop: guard.drop + 0.01,
        leadStep: baseLunge * 0.15,
      };
    } else {
      // --- SWORDPLAY / SLASHING CUTS (slash_1h, slash_2h) ---
      if (zKey === "high") {
        // Oberhau / Zornhau: high Vom-Tag chamber forward-clear of helm -> explosive descending diagonal cut across head/neck
        wind1 = {
          t: wPeak * 0.55,
          hand: [is2H ? 0.18 : 0.36, 1.54, is2H ? 0.26 : 0.14],
          blade: [0.36, 0.74, -0.56],
          edge: [-0.45, -0.35, 0.82],
          torso: [-6, 30, -5],
          lunge: -0.06,
          drop: 0.03,
          leadStep: -0.02,
        };
        wind2 = {
          t: wPeak,
          hand: [is2H ? 0.16 : 0.38, 1.64, is2H ? 0.26 : 0.12],
          blade: [0.36, 0.66, -0.66],
          edge: [-0.52, -0.32, 0.79],
          torso: [-10, 38, -7],
          lunge: -0.08,
          drop: 0.03,
          leadStep: -0.03,
        };
        hit = {
          t: hitT,
          hand: [-0.02, 1.28, handImpactZ],
          blade: [-0.20, 0.16, 0.96],
          edge: [-0.68, -0.70, -0.18],
          torso: [12, -26, 6],
          lunge: baseLunge,
          drop: 0.09,
          leadStep: baseLunge * 0.92,
        };
        hold = {
          t: holdT,
          hand: [-0.12, 1.18, handImpactZ - 0.02],
          blade: [-0.36, 0.02, 0.93],
          edge: [-0.64, -0.72, -0.26],
          torso: [14, -30, 6],
          lunge: baseLunge + 0.01,
          drop: 0.10,
          leadStep: baseLunge * 0.92,
        };
        follow = {
          t: followT,
          hand: [-0.32, 0.86, 0.24],
          blade: [-0.74, -0.44, 0.51],
          edge: [-0.48, -0.68, -0.55],
          torso: [12, -36, 4],
          lunge: baseLunge * 0.68,
          drop: 0.10,
          leadStep: baseLunge * 0.65,
        };
      } else if (zKey === "mid") {
        // Mittelhau: wide horizontal cleave across chest/ribs at mid height
        wind1 = {
          t: wPeak * 0.55,
          hand: [is2H ? 0.34 : 0.42, 1.12, -0.02],
          blade: [0.80, 0.18, -0.57],
          edge: [0.57, 0.0, 0.82],
          torso: [4, 38, -4],
          lunge: -0.05,
          drop: 0.06,
          leadStep: -0.02,
        };
        wind2 = {
          t: wPeak,
          hand: [is2H ? 0.38 : 0.46, 1.10, -0.12],
          blade: [0.84, 0.10, -0.53],
          edge: [0.53, 0.0, 0.85],
          torso: [5, 46, -6],
          lunge: -0.08,
          drop: 0.07,
          leadStep: -0.03,
        };
        hit = {
          t: hitT,
          hand: [-0.04, targetY + 0.02, handImpactZ],
          blade: [-0.18, 0.02, 0.98],
          edge: [-0.98, 0.0, -0.18],
          torso: [13, -30, 5],
          lunge: baseLunge,
          drop: 0.10,
          leadStep: baseLunge * 0.92,
        };
        hold = {
          t: holdT,
          hand: [-0.16, targetY, handImpactZ - 0.02],
          blade: [-0.36, -0.02, 0.93],
          edge: [-0.93, 0.0, -0.36],
          torso: [14, -34, 5],
          lunge: baseLunge + 0.01,
          drop: 0.10,
          leadStep: baseLunge * 0.92,
        };
        follow = {
          t: followT,
          hand: [-0.36, 0.98, 0.24],
          blade: [-0.86, -0.10, 0.50],
          edge: [-0.50, 0.0, -0.86],
          torso: [10, -40, 3],
          lunge: baseLunge * 0.68,
          drop: 0.08,
          leadStep: baseLunge * 0.65,
        };
      } else {
        // Unterhau / Low Sweep: drop center of gravity deeply and whip a low cut across thighs/knees
        wind1 = {
          t: wPeak * 0.55,
          hand: [is2H ? 0.32 : 0.38, 0.78, -0.02],
          blade: [0.76, -0.44, -0.48],
          edge: [0.48, 0.28, 0.83],
          torso: [16, 36, -6],
          lunge: -0.04,
          drop: 0.14,
          leadStep: -0.02,
        };
        wind2 = {
          t: wPeak,
          hand: [is2H ? 0.34 : 0.42, 0.68, -0.10],
          blade: [0.74, -0.52, -0.42],
          edge: [0.42, 0.34, 0.84],
          torso: [20, 44, -8],
          lunge: -0.06,
          drop: 0.19,
          leadStep: -0.02,
        };
        hit = {
          t: hitT,
          hand: [-0.04, targetY + 0.16, handImpactZ],
          blade: [-0.16, -0.30, 0.94],
          edge: [-0.90, 0.36, -0.16],
          torso: [22, -28, 6],
          lunge: baseLunge,
          drop: 0.22,
          leadStep: baseLunge * 0.95,
        };
        hold = {
          t: holdT,
          hand: [-0.16, targetY + 0.22, handImpactZ - 0.03],
          blade: [-0.36, -0.18, 0.91],
          edge: [-0.88, 0.40, -0.26],
          torso: [20, -34, 6],
          lunge: baseLunge + 0.01,
          drop: 0.20,
          leadStep: baseLunge * 0.95,
        };
        follow = {
          t: followT,
          hand: [-0.34, 1.06, 0.26],
          blade: [-0.78, 0.34, 0.52],
          edge: [-0.52, 0.46, -0.72],
          torso: [12, -36, 4],
          lunge: baseLunge * 0.65,
          drop: 0.12,
          leadStep: baseLunge * 0.60,
        };
      }
      rec = {
        t: 0.86,
        hand: [
          follow.hand[0] * 0.30 + guard.hand[0] * 0.70,
          follow.hand[1] * 0.30 + guard.hand[1] * 0.70,
          Math.max(0.36, follow.hand[2] * 0.30 + guard.hand[2] * 0.70 + 0.08),
        ],
        blade: vecLerp(follow.blade, guard.blade, 0.68),
        edge: guard.edge,
        torso: [guard.torso[0] + 2, guard.torso[1] * 0.6, 0],
        lunge: baseLunge * 0.16,
        drop: guard.drop + 0.01,
        leadStep: baseLunge * 0.14,
      };
    }

    // Scale canonical keyframes to this creature's actual rig dimensions
    const scaleKey = (k) => ({
      ...k,
      hand: [k.hand[0] * armS, k.hand[1] * H, k.hand[2] * armS],
      blade: k.blade.slice(),
      edge: k.edge.slice(),
      torso: k.torso.slice(),
      lunge: k.lunge * legS,
      drop: k.drop * legS,
      leadStep: k.leadStep * legS,
    });

    const rawKeys = [gKey, wind1, wind2, hit, hold, follow, rec, { ...gKey, t: 1.0 }].map(scaleKey);

    // Adapt body drop, torso pitch, hand elevation, and blade angle to hit an opponent of ANY height (e.g., Human vs Goblin or Goblin vs Human!)
    const deltaY = goalY - selfZoneY;
    if (Math.abs(deltaY) > 0.04) {
      const kWind1 = rawKeys[1];
      const kWind2 = rawKeys[2];
      const kHit = rawKeys[3];
      const kHold = rawKeys[4];
      const kFollow = rawKeys[5];
      const kRec = rawKeys[6];

      const extraDrop = deltaY < 0
        ? clamp(-deltaY * 0.30, 0, rig.legLength * 0.24)
        : -clamp(deltaY * 0.12, 0, rig.legLength * 0.08);
      const extraPitch = deltaY < 0
        ? clamp(-deltaY * 24, 0, 18)
        : -clamp(deltaY * 18, 0, 12);

      kHit.drop = clamp(kHit.drop + extraDrop, 0.01, rig.legLength * 0.36);
      kHold.drop = clamp(kHold.drop + extraDrop, 0.01, rig.legLength * 0.36);
      kFollow.drop = clamp(kFollow.drop + extraDrop * 0.55, 0.01, rig.legLength * 0.32);

      kHit.torso[0] += extraPitch;
      kHold.torso[0] += extraPitch;
      kFollow.torso[0] += extraPitch * 0.55;

      const shAtHit = rig.shoulderY - kHit.drop;
      const minHandY = Math.max(0.28 * rig.height, shAtHit - rig.armLength * 0.78);
      const maxHandY = shAtHit + rig.armLength * 0.66;

      // Shift windup & follow smoothly toward the target elevation band
      const isPolearm = is2H && ((opts.offhandGripY ?? guard.defaultOffhandGripY ?? 0) > 0.1);
      const shiftY = deltaY * (isPolearm ? 0.18 : 0.38);
      kWind1.hand[1] = clamp(kWind1.hand[1] + shiftY * 0.65, minHandY, rig.height * 1.04);
      kWind2.hand[1] = clamp(kWind2.hand[1] + shiftY * 0.80, minHandY, rig.height * 1.06);
      kFollow.hand[1] = clamp(kFollow.hand[1] + shiftY * 0.85, minHandY, isPolearm ? rig.shoulderY * 0.94 : maxHandY);
      kRec.hand[1] = clamp(kRec.hand[1] + shiftY * 0.35, minHandY, isPolearm ? rig.shoulderY * 0.94 : maxHandY);

      // Solve exact hit hand height & blade vertical pitch so weapon contact point lands squarely on goalY
      const idealHandY = isPolearm
        // Seesaw leverage for polearms: rear hand stays near ribs (aiming down) or hip (aiming up) so front hand never over-extends!
        ? (deltaY < 0
            ? clamp(rig.pelvisY + (rig.shoulderY - rig.pelvisY) * 0.42, minHandY, maxHandY)
            : clamp(rig.pelvisY + 0.04 * H, minHandY, maxHandY))
        : (contactY >= 0.20
            ? goalY - Math.sign(deltaY) * Math.min(0.18, Math.abs(deltaY) * 0.35)
            : goalY);
      const solvedHandY = clamp(idealHandY, minHandY, maxHandY);
      kHit.hand[1] = solvedHandY;
      kHold.hand[1] = clamp(solvedHandY - (deltaY < 0 ? 0.04 : -0.02), minHandY, maxHandY);

      if (contactY >= 0.20) {
        const reqBladeY = clamp((goalY - solvedHandY) / contactY, -0.78, 0.78);
        const retargetBlade = (b, targetBY) => {
          const horiz = Math.hypot(b[0], b[2]) || 1e-4;
          const targetHoriz = Math.sqrt(Math.max(0.04, 1 - targetBY * targetBY));
          return vecNormalize([(b[0] / horiz) * targetHoriz, targetBY, (b[2] / horiz) * targetHoriz]);
        };
        kHit.blade = retargetBlade(kHit.blade, reqBladeY);
        kHold.blade = retargetBlade(
          kHold.blade,
          clamp(reqBladeY + (zKey === "low" && deltaY >= 0 ? 0.08 : -0.08), -0.82, 0.80)
        );
        // Compensate horizontal reach for steeper upward/downward blade angle
        const horizProj = Math.sqrt(Math.max(0.15, 1 - reqBladeY * reqBladeY));
        const extraReach = contactY * (bladeForwardFactor - horizProj * bladeForwardFactor) * 0.65;
        kHit.lunge = clamp(kHit.lunge + extraReach * 0.55, minLunge * legS, maxLunge * legS * 1.15);
        kHit.hand[2] = clamp(kHit.hand[2] + extraReach * 0.45, (style === "thrust_2h" ? -0.40 : 0.24) * armS, (is2H ? 0.48 : 0.52) * armS);
        kHold.lunge = kHit.lunge + 0.01 * legS;
        kHold.hand[2] = kHit.hand[2];
      }
    }

    return {
      keys: rawKeys,
      hitT,
      wPeak,
      followT,
    };
  }

  function sampleKeyframes(keys, u) {
    const t = clamp(u, 0, 1);
    let i = 0;
    while (i < keys.length - 2 && t > keys[i + 1].t) i++;
    const a = keys[i];
    const b = keys[i + 1];
    // Use sharper smootherstep during the strike acceleration segment for crisp snap
    const isStrikeSeg = i === 2;
    const k = isStrikeSeg ? smootherstep(a.t, b.t, t) : smoothstep(a.t, b.t, t);
    return {
      hand: vecLerp(a.hand, b.hand, k),
      blade: vecNormalize(vecLerp(a.blade, b.blade, k)),
      edge: vecNormalize(vecLerp(a.edge, b.edge, k)),
      torso: vecLerp(a.torso, b.torso, k),
      lunge: a.lunge + (b.lunge - a.lunge) * k,
      drop: a.drop + (b.drop - a.drop) * k,
      leadStep: a.leadStep + (b.leadStep - a.leadStep) * k,
    };
  }

  // Construct exact weapon world matrix (in character-local space) from hand grip position, blade +Y direction, and edge +X direction.
  function buildWeaponMatrix(handPos, bladeDir, edgeDir) {
    const yAxis = vecNormalize(bladeDir, [0, 1, 0]);
    let xAxis = vecSub(edgeDir, vecScale(yAxis, vecDot(edgeDir, yAxis)));
    if (vecLen(xAxis) < 1e-4) {
      const ref = Math.abs(yAxis[2]) < 0.85 ? [0, 0, 1] : [1, 0, 0];
      xAxis = vecCross(yAxis, ref);
    }
    xAxis = vecNormalize(xAxis);
    const zAxis = vecNormalize(vecCross(xAxis, yAxis));
    return {
      mat: mat4FromBasisOrigin(xAxis, yAxis, zAxis, handPos),
      xAxis,
      yAxis,
      zAxis,
    };
  }

  // Build shield matrix so shield front face (+Z) faces forward-outward toward incoming threat
  function buildShieldMatrix(handPos, faceNormal, upHint = [0, 1, 0]) {
    const zAxis = vecNormalize(faceNormal, [0, 0, 1]);
    let xAxis = vecCross(upHint, zAxis);
    if (vecLen(xAxis) < 1e-4) xAxis = [1, 0, 0];
    xAxis = vecNormalize(xAxis);
    const yAxis = vecNormalize(vecCross(zAxis, xAxis));
    return mat4FromBasisOrigin(xAxis, yAxis, zAxis, handPos);
  }

  // --- Core Procedural Fighter Pose Evaluator ---
  // Evaluates full skeleton jointMats + weapon transforms in model-local space, returning the exact
  // `{ jointMats, nodeWorldMats, weaponMainWorld, weaponOffWorld, weaponTipLocal, weaponGripLocal, weaponContactLocal, bodyZones, debug }`
  // structure consumed by QuaterniusAssets.buildActorDraws(..., { poseOverride }).
  function evaluateFighterPose(model, opts = {}) {
    const rig = analyzeSkinnedRig(model);
    if (!rig) return null;

    const style = opts.attackStyle || "slash_1h";
    const guard = getGuardProfile(style);
    const mode = opts.mode || "guard"; // "guard" | "attack" | "hit_react" | "block"
    const zone = opts.zone || "mid"; // "high" | "mid" | "low"
    const u = clamp(opts.progress ?? 0, 0, 1);
    const timeSec = opts.timeSec || 0;
    const hasOffhand = Boolean(opts.hasOffhand);
    const offhandIsShield = Boolean(opts.offhandIsShield);
    const is2H = Boolean(guard.twoHanded && !hasOffhand);
    const offhandGripY = opts.offhandGripY ?? guard.defaultOffhandGripY ?? -0.16;
    const contactY = opts.contactY ?? (style === "unarmed" ? 0.06 : 0.64);
    const tipY = opts.tipY ?? Math.max(contactY + 0.14, 0.85);
    const S = rig.mainSide; // -1 for human_fighter (right arm is -X)

    const H = rig.height / 1.72;
    const armS = rig.armLength / 0.52;
    const legS = rig.legLength / 0.76;
    const breath = Math.sin(timeSec * 2.4 + (opts.phaseOffset || 0));

    // 1. Determine root displacement, torso rotation, hand target, blade orientation, leg targets
    let rootDx = 0;
    let rootDy = -guard.drop * legS + breath * 0.008 * H;
    let rootDz = 0;
    let torsoPitchDeg = guard.torso[0] + breath * 1.0;
    let torsoCoilDeg = guard.torso[1]; // positive = coiled toward main-hand side
    let torsoRollDeg = guard.torso[2];
    let headExtraPitchDeg = 0;
    let headExtraYawDeg = 0;
    let leadFootZ = guard.stanceSplit * legS;
    let rearFootZ = -guard.stanceSplit * legS;
    let leadFootLift = 0;
    let rearFootLift = 0;
    let handTarget = [guard.hand[0] * armS * S, guard.hand[1] * H + breath * 0.012 * H, guard.hand[2] * armS];
    let bladeDir = vecNormalize([guard.blade[0] * S, guard.blade[1], guard.blade[2]]);
    let edgeDir = vecNormalize([guard.edge[0] * S, guard.edge[1], guard.edge[2]]);
    let offHandTarget = guard.offHand
      ? [guard.offHand[0] * armS * S, guard.offHand[1] * H + breath * 0.01 * H, guard.offHand[2] * armS]
      : [-0.20 * armS * S, 1.06 * H, 0.28 * armS];
    let shieldNormal = [-0.28 * S, 0.08, 0.95];
    let shieldUp = [0.06 * S, 1.0, 0.0];
    let cloakLagYaw = 0;
    let cloakLagPitch = 0;
    let hitT = 0.46;

    if (mode === "attack") {
      const built = buildStrikeKeyframes(rig, style, zone, {
        targetDistance: opts.targetDistance,
        targetY: opts.targetY,
        targetBlocked: Boolean(opts.targetBlocked),
        contactY,
      });
      hitT = built.hitT;
      // Kinetic chain phase lead: hips/feet lead slightly, torso follows, hand snaps last!
      const uBody = clamp(u + (u > 0.22 && u < 0.60 ? 0.03 : 0), 0, 1);
      const bodySample = sampleKeyframes(built.keys, uBody);
      const armSample = sampleKeyframes(built.keys, u);

      rootDy = -bodySample.drop;
      rootDz = bodySample.lunge;
      torsoPitchDeg = bodySample.torso[0];
      torsoCoilDeg = bodySample.torso[1];
      torsoRollDeg = bodySample.torso[2];

      leadFootZ = guard.stanceSplit * legS + bodySample.leadStep;
      // Ballistic lift on lead foot while stepping forward into the strike
      if (u > built.wPeak * 0.85 && u < built.hitT) {
        const stepU = (u - built.wPeak * 0.85) / Math.max(0.05, built.hitT - built.wPeak * 0.85);
        leadFootLift = Math.sin(stepU * Math.PI) * 0.07 * legS;
      }

      handTarget = [
        armSample.hand[0] * S,
        armSample.hand[1],
        armSample.hand[2] + rootDz,
      ];
      bladeDir = vecNormalize([armSample.blade[0] * S, armSample.blade[1], armSample.blade[2]]);
      edgeDir = vecNormalize([armSample.edge[0] * S, armSample.edge[1], armSample.edge[2]]);

      // Dynamic edge alignment during active slash/bludgeon swing: align edge with instantaneous blade tip velocity!
      if (style !== "thrust_1h" && style !== "thrust_2h" && style !== "unarmed" && u > built.wPeak + 0.02 && u < built.followT) {
        const eps = 0.015;
        const prevS = sampleKeyframes(built.keys, Math.max(0, u - eps));
        const nextS = sampleKeyframes(built.keys, Math.min(1, u + eps));
        const prevTip = vecAdd(
          [prevS.hand[0] * S, prevS.hand[1], prevS.hand[2]],
          vecScale(vecNormalize([prevS.blade[0] * S, prevS.blade[1], prevS.blade[2]]), contactY)
        );
        const nextTip = vecAdd(
          [nextS.hand[0] * S, nextS.hand[1], nextS.hand[2]],
          vecScale(vecNormalize([nextS.blade[0] * S, nextS.blade[1], nextS.blade[2]]), contactY)
        );
        const vel = vecSub(nextTip, prevTip);
        if (vecLen(vel) > 0.02) {
          const velDir = vecNormalize(vel);
          const blend = smoothstep(built.wPeak + 0.02, built.wPeak + 0.07, u) *
            (1 - smoothstep(built.followT - 0.08, built.followT, u));
          edgeDir = vecNormalize(vecLerp(edgeDir, velDir, blend * 0.82));
        }
      }

      // Off-hand counterbalance / active shield brace during 1H attacks
      if (!is2H) {
        const strikeW = smoothstep(built.wPeak, built.hitT, u) * (1 - smoothstep(built.followT, 0.95, u));
        if (offhandIsShield) {
          // Pull shield slightly tighter across chest/left flank while lunging
          offHandTarget = [
            -0.22 * armS * S,
            1.08 * H - bodySample.drop * 0.6,
            0.26 * armS + rootDz * 0.72 - strikeW * 0.04 * armS,
          ];
          shieldNormal = [-0.35 * S, 0.08, 0.93];
        } else {
          // Free off-arm counterbalances backward during forward snap
          offHandTarget = [
            (-0.22 - strikeW * 0.08) * armS * S,
            1.04 * H - bodySample.drop * 0.5,
            0.22 * armS + rootDz * 0.55 - strikeW * 0.16 * armS,
          ];
        }
      }

      // Cloak trails torso rotation and lunge velocity with physical lag
      const lagSample = sampleKeyframes(built.keys, Math.max(0, u - 0.09));
      cloakLagYaw = (lagSample.torso[1] - torsoCoilDeg) * 0.65 * DEG2RAD;
      cloakLagPitch = (rootDz - lagSample.lunge) * 1.4;
    } else if (mode === "hit_react") {
      // Zone-specific procedural hit flinch (peaks rapidly at u = 0.22, recovers by u = 1.0)
      const recoil = u < 0.22
        ? smootherstep(0, 0.22, u)
        : 1 - smoothstep(0.22, 1.0, u);
      if (zone === "high") {
        rootDz = -0.10 * legS * recoil;
        rootDy = -guard.drop * legS - 0.03 * legS * recoil;
        torsoPitchDeg = guard.torso[0] - 20 * recoil;
        torsoCoilDeg = guard.torso[1] - 18 * recoil;
        headExtraPitchDeg = -28 * recoil;
        headExtraYawDeg = -22 * S * recoil;
        handTarget = vecAdd(handTarget, [0.10 * armS * S * recoil, 0.10 * H * recoil, -0.12 * armS * recoil]);
        offHandTarget = vecAdd(offHandTarget, [-0.08 * armS * S * recoil, 0.08 * H * recoil, -0.10 * armS * recoil]);
      } else if (zone === "mid") {
        rootDz = -0.13 * legS * recoil;
        rootDy = -guard.drop * legS - 0.07 * legS * recoil;
        torsoPitchDeg = guard.torso[0] + 24 * recoil;
        torsoCoilDeg = guard.torso[1] - 12 * recoil;
        headExtraPitchDeg = 14 * recoil;
        handTarget = vecAdd(handTarget, [-0.04 * armS * S * recoil, -0.08 * H * recoil, -0.08 * armS * recoil]);
        offHandTarget = vecAdd(offHandTarget, [0.06 * armS * S * recoil, -0.06 * H * recoil, -0.06 * armS * recoil]);
      } else {
        rootDz = -0.08 * legS * recoil;
        rootDy = -guard.drop * legS - 0.16 * legS * recoil;
        torsoPitchDeg = guard.torso[0] + 14 * recoil;
        torsoCoilDeg = guard.torso[1] + 22 * recoil;
        torsoRollDeg = -10 * recoil;
        leadFootZ = (guard.stanceSplit - 0.10 * recoil) * legS;
        leadFootLift = 0.06 * legS * recoil;
        handTarget = vecAdd(handTarget, [0.08 * armS * S * recoil, -0.14 * H * recoil, -0.06 * armS * recoil]);
      }
      cloakLagPitch = -0.35 * recoil;
    } else if (mode === "block") {
      // Active zone-aware defense scaled to this creature's actual High/Mid/Low body zones!
      const parryW = u < 0.28
        ? smootherstep(0, 0.28, u)
        : u < 0.62
        ? 1.0
        : 1 - smoothstep(0.62, 1.0, u);
      const impactKick = u >= 0.42 && u <= 0.66
        ? Math.sin(((u - 0.42) / 0.24) * Math.PI)
        : 0;

      if (offhandIsShield) {
        const shieldY = zone === "high" ? rig.bodyZones.high.y - 0.04 * H
          : zone === "low" ? rig.bodyZones.low.y + 0.04 * H
          : rig.bodyZones.mid.y;
        const braceDrop = (zone === "low" ? 0.22 : 0.07) * legS;
        rootDy = -guard.drop * legS - braceDrop * parryW;
        rootDz = -0.05 * legS * impactKick;
        torsoPitchDeg = guard.torso[0] + (zone === "low" ? 18 : 4) * parryW - 4 * impactKick;
        torsoCoilDeg = guard.torso[1] + 18 * parryW;
        offHandTarget = vecLerp(
          offHandTarget,
          [-0.08 * armS * S, shieldY, (0.34 - 0.04 * impactKick) * armS],
          parryW
        );
        shieldNormal = vecNormalize([
          -0.12 * S,
          zone === "high" ? 0.22 : zone === "low" ? -0.18 : 0.04,
          0.96,
        ]);
        handTarget = vecLerp(handTarget, [0.28 * armS * S, 1.08 * H, 0.16 * armS], parryW * 0.7);
      } else {
        const parryDrop = (zone === "low" ? 0.14 : 0.06) * legS;
        rootDy = -guard.drop * legS - parryDrop * parryW;
        rootDz = -0.06 * legS * impactKick;
        torsoPitchDeg = guard.torso[0] + (zone === "low" ? 14 : 4) * parryW - 5 * impactKick;
        torsoCoilDeg = guard.torso[1] + (zone === "high" ? -12 : 12) * parryW;
        const pHand = zone === "high"
          ? [0.06 * armS * S, rig.bodyZones.high.y - 0.02 * H, (0.34 - 0.05 * impactKick) * armS]
          : zone === "low"
          ? [0.02 * armS * S, rig.bodyZones.low.y + 0.30 * H, (0.34 - 0.05 * impactKick) * armS]
          : [-0.02 * armS * S, rig.bodyZones.mid.y, (0.36 - 0.05 * impactKick) * armS];
        const pBlade = zone === "high"
          ? (is2H && offhandGripY < 0 ? [0.68 * S, 0.62, 0.38] : [-0.88 * S, 0.32, 0.34])
          : zone === "low"
          ? [-0.30 * S, -0.88, 0.34]
          : [-0.14 * S, 0.94, 0.30];
        const pEdge = [0, 0, 1];
        handTarget = vecLerp(handTarget, pHand, parryW);
        bladeDir = vecNormalize(vecLerp(bladeDir, pBlade, parryW));
        edgeDir = vecNormalize(vecLerp(edgeDir, pEdge, parryW));
      }
    }

    // 2. Evaluate World Positions & Rotations of All Bones (starting from rest pose)
    const numNodes = rig.nodes.length;
    const worldPos = rig.restPos.map((p) => (p ? p.slice() : [0, 0, 0]));
    const worldRot = rig.restRot.map((r) => (r ? r.slice() : quatIdentity()));

    const propagateChainFromParent = (chain) => {
      if (!chain || chain.parentNodeIdx < 0) return;
      const pIdx = chain.parentNodeIdx;
      const pRestPos = rig.restPos[pIdx];
      const pRestRot = rig.restRot[pIdx];
      const pAnimPos = worldPos[pIdx];
      const pAnimRot = worldRot[pIdx];
      const deltaRot = quatNormalize(quatMul(pAnimRot, quatConjugate(pRestRot)));
      for (const seg of chain.segs) {
        const rel = vecSub(seg.restPos, pRestPos);
        worldPos[seg.nodeIdx] = vecAdd(pAnimPos, quatRotateVec(deltaRot, rel));
        worldRot[seg.nodeIdx] = quatNormalize(quatMul(deltaRot, seg.restRot));
      }
    };

    // 2a. Spine / Torso (distributed across segments for organic S-curve & torque)
    // Remember: in human_fighter (S = -1), coiling main-hand (-X) backward is NEGATIVE Y rotation!
    // So yawRad = torsoCoilDeg * S * DEG2RAD.
    const spineYawRad = torsoCoilDeg * S * DEG2RAD;
    const spinePitchRad = torsoPitchDeg * DEG2RAD;
    const spineRollRad = torsoRollDeg * S * DEG2RAD;

    if (rig.spine) {
      const segs = rig.spine.segs;
      const nSeg = segs.length;
      const deltaQ = quatFromEulerXYZ(spinePitchRad, spineYawRad, spineRollRad);
      let curPos = vecAdd(segs[0].restPos, [rootDx, rootDy, rootDz]);
      for (let i = 0; i < nSeg; i++) {
        const seg = segs[i];
        const frac = (i + 1) / nSeg;
        const segQ = quatSlerp(quatIdentity(), deltaQ, frac);
        worldPos[seg.nodeIdx] = curPos;
        worldRot[seg.nodeIdx] = quatNormalize(quatMul(segQ, seg.restRot));
        const tangent = vecNormalize(quatRotateVec(worldRot[seg.nodeIdx], [0, 1, 0]));
        curPos = vecAdd(curPos, vecScale(tangent, seg.length));
      }
    }

    // 2b. Head (counter-rotates so fighter keeps eyes locked on the opponent!)
    if (rig.head) {
      propagateChainFromParent(rig.head);
      const counterYaw = -spineYawRad * 0.78 + headExtraYawDeg * DEG2RAD;
      const counterPitch = -spinePitchRad * 0.55 + headExtraPitchDeg * DEG2RAD;
      const headQ = quatFromEulerXYZ(counterPitch, counterYaw, 0);
      let curPos = worldPos[rig.head.segs[0].nodeIdx];
      for (const seg of rig.head.segs) {
        worldPos[seg.nodeIdx] = curPos;
        worldRot[seg.nodeIdx] = quatNormalize(quatMul(headQ, worldRot[seg.nodeIdx]));
        const tangent = vecNormalize(quatRotateVec(worldRot[seg.nodeIdx], [0, 1, 0]));
        curPos = vecAdd(curPos, vecScale(tangent, seg.length));
      }
    }

    // 2c. Cloak (draped back with dynamic inertia lag)
    if (rig.cloak) {
      propagateChainFromParent(rig.cloak);
      let curPos = worldPos[rig.cloak.segs[0].nodeIdx];
      for (let i = 0; i < rig.cloak.segs.length; i++) {
        const seg = rig.cloak.segs[i];
        const w = (i + 1) / rig.cloak.segs.length;
        const swayQ = quatFromEulerXYZ(
          (0.08 + cloakLagPitch) * w,
          cloakLagYaw * w + breath * 0.03 * w,
          0
        );
        worldPos[seg.nodeIdx] = curPos;
        worldRot[seg.nodeIdx] = quatNormalize(quatMul(swayQ, worldRot[seg.nodeIdx]));
        const tangent = vecNormalize(quatRotateVec(worldRot[seg.nodeIdx], [0, 1, 0]));
        curPos = vecAdd(curPos, vecScale(tangent, seg.length));
      }
    }

    // 2d. Legs (analytical 2-bone IK keeping feet planted & knees bending forward!)
    const solveLeg = (legChain, footZ, footLift, lateralOut) => {
      if (!legChain || legChain.segs.length < 2) return;
      propagateChainFromParent(legChain);
      const segs = legChain.segs;
      const hip = segs[0];
      const shin = segs[1];
      const foot = segs.length >= 3 ? segs[2] : null;
      const restAnkle = foot ? foot.restPos : vecAdd(shin.restPos, quatRotateVec(shin.restRot, [0, shin.length, 0]));
      const ankleTarget = [
        restAnkle[0] + lateralOut,
        restAnkle[1] + footLift,
        restAnkle[2] + footZ,
      ];
      const hipPos = worldPos[hip.nodeIdx];
      const ik = solveTwoBoneIK(hipPos, hip.length, shin.length, ankleTarget, [lateralOut * 0.8, 0, 1]);
      worldPos[hip.nodeIdx] = ik.rootPos;
      worldRot[hip.nodeIdx] = rotateFrameToTangent(hip.restRot, vecSub(ik.midPos, ik.rootPos));
      worldPos[shin.nodeIdx] = ik.midPos;
      worldRot[shin.nodeIdx] = rotateFrameToTangent(shin.restRot, vecSub(ik.endPos, ik.midPos));
      if (foot) {
        worldPos[foot.nodeIdx] = ik.endPos;
        // Keep planted foot flat on the ground, slightly turned outward for athletic base
        const footTurn = quatFromAxisAngle([0, 1, 0], Math.sign(hip.restPos[0]) * 10 * DEG2RAD);
        worldRot[foot.nodeIdx] = quatNormalize(quatMul(footTurn, foot.restRot));
      }
    };
    solveLeg(rig.leadLeg, leadFootZ, leadFootLift, -0.04 * S);
    solveLeg(rig.mainLeg, rearFootZ, rearFootLift, 0.05 * S);

    // 2e. Collision-Aware Main Arm + Weapon Matrix + Two-Handed Secondary Grip Solver!
    let weaponMainWorld = null;
    let weaponOffWorld = null;
    let weaponGripLocal = null;
    let weaponTipLocal = null;
    let weaponContactLocal = null;

    if (rig.mainArm && rig.mainArm.segs.length >= 2) {
      propagateChainFromParent(rig.mainArm);
      if (rig.offArm) propagateChainFromParent(rig.offArm);

      const fitCaps = computeRigCapsules(model);
      const spineSegs = rig.spine ? rig.spine.segs : [];
      const headSegs = rig.head ? rig.head.segs : [];
      const bodyCaps = [];
      for (let i = 0; i < spineSegs.length; i++) {
        const s = spineSegs[i];
        const cap = fitCaps.byNodeIdx.get(s.nodeIdx);
        if (cap) bodyCaps.push({ pos: worldPos[s.nodeIdx], rot: worldRot[s.nodeIdx], cap, isTopSpine: i === spineSegs.length - 1, isHead: false });
      }
      for (const s of headSegs) {
        const cap = fitCaps.byNodeIdx.get(s.nodeIdx);
        if (cap) bodyCaps.push({ pos: worldPos[s.nodeIdx], rot: worldRot[s.nodeIdx], cap, isTopSpine: false, isHead: true });
      }

      // Push a target point clear of torso/head capsules (always preferring forward +Z clearance so arms wrap in front of the chest)
      const pushPointClearOfBody = (pt, extraR, sideSign) => {
        let cur = pt.slice();
        for (let pass = 0; pass < 3; pass++) {
          let moved = false;
          for (const bc of bodyCaps) {
            const inv = quatConjugate(bc.rot);
            const loc = quatRotateVec(inv, vecSub(cur, bc.pos));
            const cy = clamp(loc[1], 0, bc.cap.length);
            const dx = loc[0], dy = loc[1] - cy, dz = loc[2];
            const ax = bc.cap.rx + extraR;
            const ay = Math.min(bc.cap.rx, bc.cap.rz) + extraR;
            const az = bc.cap.rz + extraR;
            const q = Math.hypot(dx / ax, dy / ay, dz / az);
            if (q < 1.0) {
              // Push outward; prefer forward (+Z) when in front of or near the mid-plane
              let dirLoc = [dx, dy * 0.35, dz >= -0.04 ? Math.max(dz, 0.08) : dz];
              if (vecLen(dirLoc) < 1e-4) dirLoc = [sideSign * 0.5, 0, 0.85];
              const d = Math.hypot(dx, dy, dz);
              const pen = (d > 1e-5 ? d * (1 / q - 1) : az) + 0.012;
              const pushW = quatRotateVec(bc.rot, vecScale(vecNormalize(dirLoc), pen));
              cur = vecAdd(cur, pushW);
              moved = true;
            }
          }
          if (!moved) break;
        }
        return cur;
      };

      const evalArmBodyPen = (ik, upperR, lowerR, otherSegs = null, closeHilt = false) => {
        let maxP = 0;
        let sumP = 0;
        const u0 = vecLerp(ik.rootPos, ik.midPos, 0.32);
        const u1 = ik.midPos;
        const f0 = vecLerp(ik.midPos, ik.endPos, 0.08);
        const f1 = vecLerp(ik.midPos, ik.endPos, 0.95);
        for (const bc of bodyCaps) {
          const hitF = checkEllipticalCapsuleVsSegment(bc.pos, bc.rot, bc.cap, f0, f1, lowerR, 0, 1);
          if (hitF) {
            maxP = Math.max(maxP, hitF.penetration);
            sumP += hitF.penetration;
          }
          if (!bc.isTopSpine) {
            const hitU = checkEllipticalCapsuleVsSegment(bc.pos, bc.rot, bc.cap, u0, u1, upperR, 0, 1);
            if (hitU) {
              maxP = Math.max(maxP, hitU.penetration);
              sumP += hitU.penetration;
            }
          }
        }
        if (otherSegs) {
          const fEnd = closeHilt ? vecLerp(ik.midPos, ik.endPos, 0.72) : f1;
          for (const os of otherSegs) {
            const cpF = closestPointsSegSeg(f0, fEnd, os.p0, os.p1);
            const pF = (lowerR + os.r) - cpF.dist;
            if (pF > 0) { maxP = Math.max(maxP, pF); sumP += pF; }
            const cpU = closestPointsSegSeg(vecLerp(ik.rootPos, ik.midPos, 0.20), ik.midPos, os.p0, os.p1);
            const pU = (upperR + os.r) - cpU.dist;
            if (pU > 0) { maxP = Math.max(maxP, pU); sumP += pU; }
          }
        }
        return { maxP, sumP };
      };

      // Rotate a pole vector around an arbitrary unit axis
      const rotateAboutAxis = (v, axis, rad) => {
        const q = quatFromAxisAngle(axis, rad);
        return quatRotateVec(q, v);
      };

      // Adaptive elbow pole + swivel-angle search around (shoulder -> target) so arms wrap naturally around torso & head!
      const solveCollisionFreeArm = (shoulder, l1, l2, rawTarget, sideSign, upperR, lowerR, otherSegs = null, closeHilt = false) => {
        const maxReach = (l1 + l2) * 0.96;
        let target = pushPointClearOfBody(rawTarget, lowerR + 0.015, sideSign);
        const clampReach = (p) => {
          const d = vecSub(p, shoulder);
          return vecLen(d) > maxReach ? vecAdd(shoulder, vecScale(vecNormalize(d), maxReach)) : p;
        };
        target = clampReach(target);

        const solveWithSwivel = (tgt) => {
          // Cross-body detection: when hand crosses across centerline toward opposite side, bring elbow forward (+Z)
          const relX = (tgt[0] - shoulder[0]) * sideSign;
          const cross = clamp((-relX - 0.04) / 0.26, 0, 1);
          const lift = clamp((tgt[1] - shoulder[1]) / 0.30, 0, 1);
          const basePole = vecNormalize([
            (0.65 - cross * 0.25) * sideSign,
            -0.45 + lift * 0.25,
            -0.42 + cross * 1.15 + lift * 0.35,
          ]);
          const axis = vecNormalize(vecSub(tgt, shoulder), [0, -1, 0]);
          let bestIK = solveTwoBoneIK(shoulder, l1, l2, tgt, basePole);
          let bestEval = evalArmBodyPen(bestIK, upperR, lowerR, otherSegs, closeHilt);
          if (bestEval.maxP <= 0.006) return { ik: bestIK, eval: bestEval, target: tgt };

          const swivelDegs = [18, -18, 36, -36, 56, -56, 78, -78, 102, -102, 128, -128, 155, -155];
          let bestScore = bestEval.maxP * 10 + bestEval.sumP;
          for (const deg of swivelDegs) {
            const pole = rotateAboutAxis(basePole, axis, deg * DEG2RAD);
            const cand = solveTwoBoneIK(shoulder, l1, l2, tgt, pole);
            const ev = evalArmBodyPen(cand, upperR, lowerR, otherSegs, closeHilt);
            // Small angle preference tie-breaker so elbow stays smooth & anatomical
            const score = ev.maxP * 10 + ev.sumP + Math.abs(deg) * 0.00018;
            if (score < bestScore) {
              bestScore = score;
              bestIK = cand;
              bestEval = ev;
              if (ev.maxP <= 0.004) break;
            }
          }
          return { ik: bestIK, eval: bestEval, target: tgt };
        };

        let res = solveWithSwivel(target);
        // If straight shoulder->target chord still cuts through torso/head, gently arc target forward/outward
        if (res.eval.maxP > 0.016) {
          for (let step = 1; step <= 4; step++) {
            const nudged = clampReach(vecAdd(target, [sideSign * 0.025 * step, 0, 0.048 * step]));
            const cand = solveWithSwivel(nudged);
            if (cand.eval.maxP < res.eval.maxP) {
              res = cand;
              if (res.eval.maxP <= 0.012) break;
            }
          }
        }
        return res;
      };

      const mUpper = rig.mainArm.segs[0];
      const mLower = rig.mainArm.segs[1];
      const mShoulder = worldPos[mUpper.nodeIdx];
      const mMaxReach = (mUpper.length + mLower.length) * 0.96;
      const mCapU = fitCaps.byNodeIdx.get(mUpper.nodeIdx);
      const mCapL = fitCaps.byNodeIdx.get(mLower.nodeIdx);
      const mRU = mCapU ? mCapU.r : 0.056;
      const mRL = mCapL ? mCapL.r : 0.040;

      // Clamp & clear main hand target
      let mTarget = pushPointClearOfBody(handTarget, mRL + 0.02, S);
      const fromMain = vecSub(mTarget, mShoulder);
      if (vecLen(fromMain) > mMaxReach) {
        mTarget = vecAdd(mShoulder, vecScale(vecNormalize(fromMain), mMaxReach));
      }

      // If two-handed, keep both hands reachable AND both arm chords clear of the torso/head as a rigid pair!
      if (is2H && rig.offArm && rig.offArm.segs.length >= 2) {
        const oUpper = rig.offArm.segs[0];
        const oLower = rig.offArm.segs[1];
        const oShoulder = worldPos[oUpper.nodeIdx];
        const oMaxReach = (oUpper.length + oLower.length) * 0.93;
        const oCapL = fitCaps.byNodeIdx.get(oLower.nodeIdx);
        const oRL = oCapL ? oCapL.r : 0.040;
        for (let iter = 0; iter < 10; iter++) {
          let secPt = vecAdd(mTarget, vecScale(bladeDir, offhandGripY));
          // Ensure secondary grip point AND the midpoint of oShoulder->secPt stay clear of torso & head
          const clearedSec = pushPointClearOfBody(secPt, oRL + 0.028, -S);
          const secShift = vecSub(clearedSec, secPt);
          if (vecLen(secShift) > 0.002) {
            mTarget = vecAdd(mTarget, secShift);
            secPt = vecAdd(mTarget, vecScale(bladeDir, offhandGripY));
          }
          const midChord = vecLerp(oShoulder, secPt, 0.62);
          const clearedMid = pushPointClearOfBody(midChord, oRL + 0.025, -S);
          const midShift = vecSub(clearedMid, midChord);
          if (vecLen(midShift) > 0.002) {
            mTarget = vecAdd(mTarget, vecScale(midShift, 0.9));
            secPt = vecAdd(mTarget, vecScale(bladeDir, offhandGripY));
          }
          const toSec = vecSub(secPt, oShoulder);
          const distO = vecLen(toSec);
          if (distO > oMaxReach) {
            const pull = vecScale(vecNormalize(toSec), -(distO - oMaxReach) * 0.85);
            mTarget = vecAdd(mTarget, pull);
          }
          const dMain = vecSub(mTarget, mShoulder);
          if (vecLen(dMain) > mMaxReach) {
            mTarget = vecAdd(mShoulder, vecScale(vecNormalize(dMain), mMaxReach));
          }
        }
      }

      const mSolved = solveCollisionFreeArm(mShoulder, mUpper.length, mLower.length, mTarget, S, mRU, mRL);
      const mIK = mSolved.ik;
      worldPos[mUpper.nodeIdx] = mIK.rootPos;
      worldRot[mUpper.nodeIdx] = rotateFrameToTangent(mUpper.restRot, vecSub(mIK.midPos, mIK.rootPos));
      worldPos[mLower.nodeIdx] = mIK.midPos;
      worldRot[mLower.nodeIdx] = rotateFrameToTangent(mLower.restRot, vecSub(mIK.endPos, mIK.midPos));

      // Weapon grip sits cleanly at the solved main hand end position; ensure blade/shaft avoids own head/torso
      weaponGripLocal = mIK.endPos.slice();
      let safeBladeDir = bladeDir.slice();
      if (tipY > 0.24) {
        for (let wIter = 0; wIter < 6; wIter++) {
          const wStart = vecAdd(weaponGripLocal, vecScale(safeBladeDir, Math.min(0.18, tipY * 0.35)));
          const wEnd = vecAdd(weaponGripLocal, vecScale(safeBladeDir, tipY));
          let worst = null;
          for (const bc of bodyCaps) {
            const hit = checkEllipticalCapsuleVsSegment(bc.pos, bc.rot, bc.cap, wStart, wEnd, 0.026, 0, 1);
            if (hit && (!worst || hit.penetration > worst.penetration)) {
              worst = { hit, bc };
            }
          }
          if (!worst || worst.hit.penetration <= 0.010) break;
          // Deflect blade/shaft cleanly outward (forward + main-hand side) away from own body/head capsule
          const rawAway = vecSub(worst.hit.pointB, worst.hit.pointA);
          const away = vecNormalize([
            rawAway[0] * S > 0 ? rawAway[0] : S * 0.14,
            rawAway[1] * 0.35,
            Math.max(0.14, rawAway[2]),
          ], [S * 0.65, 0.2, 0.75]);
          const lever = Math.max(0.22, worst.hit.t);
          const pushScale = (worst.hit.penetration / lever) * 1.45 + 0.06;
          const newEnd = vecAdd(wEnd, vecScale(away, pushScale));
          safeBladeDir = vecNormalize(vecSub(newEnd, weaponGripLocal), safeBladeDir);
        }
      }
      const builtW = buildWeaponMatrix(weaponGripLocal, safeBladeDir, edgeDir);
      weaponMainWorld = builtW.mat;
      weaponTipLocal = vecAdd(weaponGripLocal, vecScale(builtW.yAxis, tipY));
      weaponContactLocal = vecAdd(weaponGripLocal, vecScale(builtW.yAxis, contactY));

      // Solve Off-Arm with collision-free swivel avoidance (glued to 2H weapon grip, or holding shield/offhand)
      if (rig.offArm && rig.offArm.segs.length >= 2) {
        const oUpper = rig.offArm.segs[0];
        const oLower = rig.offArm.segs[1];
        const oShoulder = worldPos[oUpper.nodeIdx];
        const oCapU = fitCaps.byNodeIdx.get(oUpper.nodeIdx);
        const oCapL = fitCaps.byNodeIdx.get(oLower.nodeIdx);
        const oRU = oCapU ? oCapU.r : 0.056;
        const oRL = oCapL ? oCapL.r : 0.040;
        const closeHilt = Boolean(is2H && Math.abs(offhandGripY) < 0.24);
        const mainArmSegs = [
          { p0: vecLerp(mIK.rootPos, mIK.midPos, 0.20), p1: mIK.midPos, r: mRU },
          { p0: vecLerp(mIK.midPos, mIK.endPos, 0.05), p1: closeHilt ? vecLerp(mIK.midPos, mIK.endPos, 0.72) : vecLerp(mIK.midPos, mIK.endPos, 0.95), r: mRL },
        ];
        const oRawTarget = is2H
          ? vecAdd(weaponGripLocal, vecScale(builtW.yAxis, offhandGripY))
          : offHandTarget;

        let oIK;
        if (is2H) {
          // For 2H grip, keep exact hand attachment on weapon grip while swivel-optimizing the elbow around torso/head!
          const oAxis = vecNormalize(vecSub(oRawTarget, oShoulder), [0, -1, 0]);
          const relX = (oRawTarget[0] - oShoulder[0]) * (-S);
          const cross = clamp((-relX - 0.04) / 0.26, 0, 1);
          const lift = clamp((oRawTarget[1] - oShoulder[1]) / 0.30, 0, 1);
          const basePole = vecNormalize([
            (0.65 - cross * 0.25) * (-S),
            -0.45 + lift * 0.25,
            -0.42 + cross * 1.15 + lift * 0.35,
          ]);
          oIK = solveTwoBoneIK(oShoulder, oUpper.length, oLower.length, oRawTarget, basePole);
          let bestEv = evalArmBodyPen(oIK, oRU, oRL, mainArmSegs, closeHilt);
          if (bestEv.maxP > 0.005) {
            let bestScore = bestEv.maxP * 10 + bestEv.sumP;
            for (const deg of [18, -18, 36, -36, 56, -56, 78, -78, 102, -102, 128, -128, 155, -155]) {
              const cand = solveTwoBoneIK(oShoulder, oUpper.length, oLower.length, oRawTarget, rotateAboutAxis(basePole, oAxis, deg * DEG2RAD));
              const ev = evalArmBodyPen(cand, oRU, oRL, mainArmSegs, closeHilt);
              const score = ev.maxP * 10 + ev.sumP + Math.abs(deg) * 0.00018;
              if (score < bestScore) {
                bestScore = score;
                oIK = cand;
                bestEv = ev;
                if (ev.maxP <= 0.004) break;
              }
            }
          }
        } else {
          oIK = solveCollisionFreeArm(oShoulder, oUpper.length, oLower.length, oRawTarget, -S, oRU, oRL, mainArmSegs, false).ik;
        }

        worldPos[oUpper.nodeIdx] = oIK.rootPos;
        worldRot[oUpper.nodeIdx] = rotateFrameToTangent(oUpper.restRot, vecSub(oIK.midPos, oIK.rootPos));
        worldPos[oLower.nodeIdx] = oIK.midPos;
        worldRot[oLower.nodeIdx] = rotateFrameToTangent(oLower.restRot, vecSub(oIK.endPos, oIK.midPos));

        if (hasOffhand) {
          if (offhandIsShield) {
            // Mount shield clear of the outer forearm & wrist so fist/arm never clips through front face
            const forearmMid = vecLerp(oIK.midPos, oIK.endPos, 0.68);
            const shieldPos = vecAdd(forearmMid, vecScale(vecNormalize(shieldNormal), 0.115));
            weaponOffWorld = buildShieldMatrix(shieldPos, shieldNormal, shieldUp);
          } else {
            // Off-hand dagger / parrying blade
            const offBlade = vecNormalize([0.16 * S, 0.45, 0.88]);
            const offEdge = vecNormalize([0.30 * S, -0.80, 0.50]);
            weaponOffWorld = buildWeaponMatrix(oIK.endPos, offBlade, offEdge).mat;
          }
        }
      }
    }

    // 3. Build nodeWorldMats & GPU skinning jointMats
    const nodeWorldMats = new Map();
    const worldMatsByIdx = new Array(numNodes);
    for (let i = 0; i < numNodes; i++) {
      const n = rig.nodes[i];
      const wm = mat4FromTRS(worldPos[i], worldRot[i], n.scale || [1, 1, 1]);
      worldMatsByIdx[i] = wm;
      nodeWorldMats.set(n.name, wm);
    }

    // Update socket nodes from their parent bones (or exact solved weapon matrices)
    for (const c of rig.chains) {
      for (const sock of c.sockets) {
        if (sock.name === "weapon_main" && weaponMainWorld) {
          worldMatsByIdx[sock.nodeIdx] = weaponMainWorld;
          nodeWorldMats.set(sock.name, weaponMainWorld);
        } else if (sock.name === "weapon_off" && weaponOffWorld) {
          worldMatsByIdx[sock.nodeIdx] = weaponOffWorld;
          nodeWorldMats.set(sock.name, weaponOffWorld);
        } else if (sock.parentNodeIdx >= 0 && worldMatsByIdx[sock.parentNodeIdx]) {
          const localM = mat4FromTRS(sock.localT, sock.localR, [1, 1, 1]);
          const wm = mat4Mul(worldMatsByIdx[sock.parentNodeIdx], localM);
          worldMatsByIdx[sock.nodeIdx] = wm;
          nodeWorldMats.set(sock.name, wm);
        }
      }
    }

    const jointMats = new Float32Array(MAX_JOINTS * 16);
    for (let i = 0; i < MAX_JOINTS; i++) {
      jointMats[i * 16] = 1;
      jointMats[i * 16 + 5] = 1;
      jointMats[i * 16 + 10] = 1;
      jointMats[i * 16 + 15] = 1;
    }
    const joints = model.skin.joints;
    const limit = Math.min(MAX_JOINTS, joints.length);
    for (let i = 0; i < limit; i++) {
      const j = joints[i];
      const wm = worldMatsByIdx[j.nodeIdx] || mat4Identity();
      const jm = mat4Mul(wm, j.ibm);
      jointMats.set(jm, i * 16);
    }

    // Collect debug bone segments & key points for optional skeleton overlay (skip unequipped cloak chain)
    const debugBones = [];
    for (const c of rig.chains) {
      if (c === rig.cloak && !opts.hasCloak) continue;
      for (const seg of c.segs) {
        const p0 = worldPos[seg.nodeIdx];
        const p1 = vecAdd(p0, vecScale(vecNormalize(quatRotateVec(worldRot[seg.nodeIdx], [0, 1, 0])), seg.length));
        debugBones.push({ chain: c.id, start: p0, end: p1 });
      }
    }

    const offHandPos = (rig.offArm && rig.offArm.segs.length >= 2)
      ? vecAdd(
          worldPos[rig.offArm.segs[1].nodeIdx],
          vecScale(vecNormalize(quatRotateVec(worldRot[rig.offArm.segs[1].nodeIdx], [0, 1, 0])), rig.offArm.segs[1].length)
        )
      : null;

    return {
      jointMats,
      nodeWorldMats,
      worldPos,
      worldRot,
      weaponMainWorld,
      weaponOffWorld,
      weaponGripLocal,
      weaponTipLocal,
      weaponContactLocal,
      offHandPos,
      expectedSecondaryGripLocal: (is2H && weaponGripLocal)
        ? vecAdd(weaponGripLocal, vecScale(vecNormalize(vecSub(weaponTipLocal, weaponGripLocal)), offhandGripY))
        : null,
      bodyZones: rig.bodyZones,
      hitT,
      is2H,
      offhandIsShield,
      offhandGripY,
      debugBones,
    };
  }

  // --- Exact 3D Segment-to-Segment & Mesh-Fitted Elliptical Capsule Self-Collision ---
  function closestPointsSegSeg(p1, q1, p2, q2) {
    const d1 = vecSub(q1, p1);
    const d2 = vecSub(q2, p2);
    const r = vecSub(p1, p2);
    const a = vecDot(d1, d1);
    const e = vecDot(d2, d2);
    const f = vecDot(d2, r);
    let s = 0;
    let t = 0;

    if (a <= 1e-8 && e <= 1e-8) {
      return { pointA: p1.slice(), pointB: p2.slice(), dist: vecLen(r), s: 0, t: 0 };
    }
    if (a <= 1e-8) {
      t = clamp(f / e, 0, 1);
    } else {
      const c = vecDot(d1, r);
      if (e <= 1e-8) {
        s = clamp(-c / a, 0, 1);
      } else {
        const b = vecDot(d1, d2);
        const denom = a * e - b * b;
        if (denom > 1e-8) {
          s = clamp((b * f - c * e) / denom, 0, 1);
        } else {
          s = 0;
        }
        t = (b * s + f) / e;
        if (t < 0) {
          t = 0;
          s = clamp(-c / a, 0, 1);
        } else if (t > 1) {
          t = 1;
          s = clamp((b - c) / a, 0, 1);
        }
      }
    }
    const pointA = vecAdd(p1, vecScale(d1, s));
    const pointB = vecAdd(p2, vecScale(d2, t));
    return { pointA, pointB, dist: vecLen(vecSub(pointA, pointB)), s, t };
  }

  const capsuleCache = new WeakMap();

  function percentile(sortedArr, p) {
    if (!sortedArr || sortedArr.length === 0) return 0;
    const idx = Math.min(sortedArr.length - 1, Math.max(0, Math.floor((sortedArr.length - 1) * p)));
    return sortedArr[idx];
  }

  // Fit elliptical (rx, rz) capsule radii for every bone directly from the skinned base-body mesh vertices.
  function computeRigCapsules(model) {
    if (!model) return null;
    if (capsuleCache.has(model)) return capsuleCache.get(model);
    const rig = analyzeSkinnedRig(model);
    if (!rig) return null;

    const boneByJoint = new Map();
    const samplesByNode = new Map();
    for (const c of rig.chains) {
      for (const seg of c.segs) {
        if (seg.jointIndex >= 0) boneByJoint.set(seg.jointIndex, seg);
        samplesByNode.set(seg.nodeIdx, { xs: [], zs: [], rs: [] });
      }
    }

    const prims = Array.isArray(model.primitives) ? model.primitives : [];
    for (const pr of prims) {
      if (!pr || !pr.pos || !pr.jointsData || !pr.weightsData) continue;
      // Fit anatomical body capsules to base body geometry (skip detached armour overlays)
      if (pr.nodeKind === "armour" || (pr.nodeName && pr.nodeName.startsWith("armour"))) continue;
      const pos = pr.pos;
      const jd = pr.jointsData;
      const wd = pr.weightsData;
      const vCount = (pos.length / 3) | 0;
      for (let v = 0; v < vCount; v++) {
        let bestW = -1;
        let bestJ = -1;
        const o4 = v * 4;
        for (let k = 0; k < 4; k++) {
          if (wd[o4 + k] > bestW) {
            bestW = wd[o4 + k];
            bestJ = jd[o4 + k] | 0;
          }
        }
        if (bestW < 0.45) continue;
        const seg = boneByJoint.get(bestJ);
        if (!seg) continue;
        const p = [pos[v * 3], pos[v * 3 + 1], pos[v * 3 + 2]];
        const rel = vecSub(p, seg.restPos);
        const loc = quatRotateVec(quatConjugate(seg.restRot), rel);
        if (loc[1] < -0.04 || loc[1] > seg.length + 0.04) continue;
        const bucket = samplesByNode.get(seg.nodeIdx);
        bucket.xs.push(Math.abs(loc[0]));
        bucket.zs.push(Math.abs(loc[2]));
        bucket.rs.push(Math.hypot(loc[0], loc[2]));
      }
    }

    // Fallback defaults by topological role if a mock model without vertex buffers is passed
    const roleOfChain = (c) => {
      if (c === rig.spine) return "axial";
      if (c === rig.head) return "cranial";
      if (c === rig.mainArm || c === rig.offArm) return "arm";
      if (c === rig.mainLeg || c === rig.leadLeg) return "leg";
      return "other";
    };

    const byNodeIdx = new Map();
    for (const c of rig.chains) {
      const role = roleOfChain(c);
      for (const seg of c.segs) {
        const b = samplesByNode.get(seg.nodeIdx);
        let rx, rz, r;
        if (b && b.rs.length >= 6) {
          b.xs.sort((u, v) => u - v);
          b.zs.sort((u, v) => u - v);
          b.rs.sort((u, v) => u - v);
          // 88th percentile captures true body contour; clamp cranial width to skull depth so protruding ears/horns don't inflate head width into shoulders
          rx = Math.max(0.028, percentile(b.xs, role === "cranial" ? 0.72 : 0.88));
          rz = Math.max(0.028, percentile(b.zs, role === "cranial" ? 0.78 : 0.88));
          if (role === "cranial") rx = Math.min(rx, rz * 1.10);
          r = Math.max(0.028, percentile(b.rs, role === "cranial" ? 0.75 : 0.85));
        } else {
          if (role === "axial") { rx = 0.145; rz = 0.095; r = 0.12; }
          else if (role === "cranial") { rx = 0.085; rz = 0.095; r = 0.09; }
          else if (role === "arm") { rx = 0.042; rz = 0.042; r = 0.042; }
          else if (role === "leg") { rx = 0.056; rz = 0.058; r = 0.057; }
          else { rx = 0.03; rz = 0.03; r = 0.03; }
        }
        byNodeIdx.set(seg.nodeIdx, {
          nodeIdx: seg.nodeIdx,
          name: seg.name,
          chain: c.id,
          role,
          segment: seg.segment,
          length: seg.length,
          rx,
          rz,
          r,
          fittedFromMesh: Boolean(b && b.rs.length >= 6),
        });
      }
    }

    const res = { rig, byNodeIdx };
    capsuleCache.set(model, res);
    return res;
  }

  // Elliptical capsule A (at animated posA/rotA, local half-axes rx/rz, length L) vs circular capsule B (segB0..segB1, radius rB)
  function checkEllipticalCapsuleVsSegment(posA, rotA, capA, segB0, segB1, rB, trimA0 = 0.0, trimA1 = 1.0) {
    const invA = quatConjugate(rotA);
    const l0 = quatRotateVec(invA, vecSub(segB0, posA));
    const l1 = quatRotateVec(invA, vecSub(segB1, posA));
    const yMin = capA.length * trimA0;
    const yMax = Math.max(yMin, capA.length * trimA1);
    const rx = capA.rx;
    const rz = capA.rz;
    const ry = Math.min(rx, rz);
    const ax = rx + rB;
    const ay = ry + rB;
    const az = rz + rB;

    let bestPen = 0;
    let bestT = 0;
    let bestLocB = l0;
    let bestLocA = [0, yMin, 0];

    const steps = 8;
    for (let i = 0; i <= steps; i++) {
      const t = i / steps;
      const p = vecLerp(l0, l1, t);
      const cy = clamp(p[1], yMin, yMax);
      const dx = p[0];
      const dy = p[1] - cy;
      const dz = p[2];
      const q = Math.hypot(dx / ax, dy / ay, dz / az);
      if (q < 1.0) {
        const d = Math.hypot(dx, dy, dz);
        const pen = d > 1e-6 ? d * (1 / q - 1) : Math.min(ax, az);
        if (pen > bestPen) {
          bestPen = pen;
          bestT = t;
          bestLocB = p;
          bestLocA = [0, cy, 0];
        }
      }
    }

    if (bestPen <= 0) return null;
    return {
      penetration: bestPen,
      t: bestT,
      pointA: vecAdd(posA, quatRotateVec(rotA, bestLocA)),
      pointB: vecAdd(posA, quatRotateVec(rotA, bestLocB)),
    };
  }

  function boneSegmentWorld(pose, seg, trim0 = 0.0, trim1 = 1.0) {
    const p0 = pose.worldPos[seg.nodeIdx];
    const rot = pose.worldRot[seg.nodeIdx];
    const axis = vecNormalize(quatRotateVec(rot, [0, 1, 0]));
    return [
      vecAdd(p0, vecScale(axis, seg.length * trim0)),
      vecAdd(p0, vecScale(axis, seg.length * trim1)),
    ];
  }

  // Detect all non-adjacent limb-vs-body, limb-vs-limb, weapon-vs-body, and shield-vs-forearm penetrations.
  function detectPoseSelfCollisions(model, pose, opts = {}) {
    if (!model || !pose || !pose.worldPos || !pose.worldRot) {
      return { violations: [], maxPenetration: 0, capsules: [] };
    }
    const fit = computeRigCapsules(model);
    if (!fit) return { violations: [], maxPenetration: 0, capsules: [] };

    const { rig, byNodeIdx } = fit;
    const minReport = opts.minPenetration ?? 0.005;
    const violations = [];

    const checkBoneVsElliptical = (bodySeg, limbSeg, kind, trimBody = [0, 1], trimLimb = [0.08, 0.96]) => {
      if (!bodySeg || !limbSeg) return;
      const capBody = byNodeIdx.get(bodySeg.nodeIdx);
      const capLimb = byNodeIdx.get(limbSeg.nodeIdx);
      if (!capBody || !capLimb) return;
      const [b0, b1] = boneSegmentWorld(pose, limbSeg, trimLimb[0], trimLimb[1]);
      const hit = checkEllipticalCapsuleVsSegment(
        pose.worldPos[bodySeg.nodeIdx],
        pose.worldRot[bodySeg.nodeIdx],
        capBody,
        b0,
        b1,
        capLimb.r,
        trimBody[0],
        trimBody[1]
      );
      if (hit && hit.penetration >= minReport) {
        violations.push({
          kind,
          aName: limbSeg.name,
          bName: bodySeg.name,
          aNodeIdx: limbSeg.nodeIdx,
          bNodeIdx: bodySeg.nodeIdx,
          penetration: hit.penetration,
          pointA: hit.pointB,
          pointB: hit.pointA,
        });
      }
    };

    const checkSegSegBones = (segA, segB, kind, trimA = [0.05, 0.96], trimB = [0.05, 0.96]) => {
      if (!segA || !segB) return;
      const capA = byNodeIdx.get(segA.nodeIdx);
      const capB = byNodeIdx.get(segB.nodeIdx);
      if (!capA || !capB) return;
      const [a0, a1] = boneSegmentWorld(pose, segA, trimA[0], trimA[1]);
      const [b0, b1] = boneSegmentWorld(pose, segB, trimB[0], trimB[1]);
      const cp = closestPointsSegSeg(a0, a1, b0, b1);
      const pen = (capA.r + capB.r) - cp.dist;
      if (pen >= minReport) {
        violations.push({
          kind,
          aName: segA.name,
          bName: segB.name,
          aNodeIdx: segA.nodeIdx,
          bNodeIdx: segB.nodeIdx,
          penetration: pen,
          pointA: cp.pointA,
          pointB: cp.pointB,
        });
      }
    };

    const spineSegs = rig.spine ? rig.spine.segs : [];
    const headSegs = rig.head ? rig.head.segs : [];
    const arms = [rig.mainArm, rig.offArm].filter(Boolean);

    // 1. Arms vs Torso & Head
    for (const arm of arms) {
      const upper = arm.segs[0];
      const lower = arm.segs[1];
      for (let i = 0; i < spineSegs.length; i++) {
        // Forearm vs all spine segments
        checkBoneVsElliptical(spineSegs[i], lower, "limb_body", [0.0, 1.0], [0.08, 0.95]);
        // Upper arm (trimmed clear of shoulder socket) vs non-socket spine segments
        if (i < spineSegs.length - 1) {
          checkBoneVsElliptical(spineSegs[i], upper, "limb_body", [0.0, 1.0], [0.32, 1.0]);
        }
      }
      for (const hs of headSegs) {
        checkBoneVsElliptical(hs, lower, "limb_head", [0.0, 1.0], [0.08, 0.96]);
        checkBoneVsElliptical(hs, upper, "limb_head", [0.0, 1.0], [0.25, 1.0]);
      }
    }

    // 2. Arm vs Arm (cross-body clipping)
    if (rig.mainArm && rig.offArm) {
      const m0 = rig.mainArm.segs[0], m1 = rig.mainArm.segs[1];
      const o0 = rig.offArm.segs[0], o1 = rig.offArm.segs[1];
      // For close-hilt 2H grips, wrists naturally meet on the hilt; still check forearms/elbows
      const closeHilt2H = Boolean(pose.is2H && Math.abs(pose.offhandGripY || 0) < 0.24);
      const foreTrim = closeHilt2H ? [0.05, 0.72] : [0.05, 0.95];
      checkSegSegBones(m1, o1, "limb_limb", foreTrim, foreTrim);
      checkSegSegBones(m1, o0, "limb_limb", [0.05, 0.92], [0.20, 0.95]);
      checkSegSegBones(m0, o1, "limb_limb", [0.20, 0.95], [0.05, 0.92]);
    }

    // 3. Leg vs Leg (thighs & shins crossing)
    if (rig.mainLeg && rig.leadLeg) {
      const lA0 = rig.mainLeg.segs[0], lA1 = rig.mainLeg.segs[1];
      const lB0 = rig.leadLeg.segs[0], lB1 = rig.leadLeg.segs[1];
      checkSegSegBones(lA0, lB0, "limb_limb", [0.28, 0.98], [0.28, 0.98]);
      checkSegSegBones(lA1, lB1, "limb_limb", [0.05, 0.96], [0.05, 0.96]);
      checkSegSegBones(lA0, lB1, "limb_limb", [0.28, 0.98], [0.05, 0.96]);
      checkSegSegBones(lA1, lB0, "limb_limb", [0.05, 0.96], [0.28, 0.98]);
    }

    // 4. Held Weapon Blade vs Own Head & Torso
    if (opts.checkWeapon !== false && pose.weaponGripLocal && pose.weaponTipLocal) {
      const wVec = vecSub(pose.weaponTipLocal, pose.weaponGripLocal);
      const wLen = vecLen(wVec);
      if (wLen > 0.24) {
        const wDir = vecScale(wVec, 1 / wLen);
        // Start blade capsule past the grip hand/crossguard
        const wStart = vecAdd(pose.weaponGripLocal, vecScale(wDir, Math.min(0.18, wLen * 0.35)));
        const wEnd = pose.weaponTipLocal;
        const wRad = 0.022;
        for (const hs of headSegs) {
          const capH = byNodeIdx.get(hs.nodeIdx);
          if (!capH) continue;
          const hit = checkEllipticalCapsuleVsSegment(
            pose.worldPos[hs.nodeIdx], pose.worldRot[hs.nodeIdx], capH, wStart, wEnd, wRad, 0, 1
          );
          if (hit && hit.penetration >= minReport) {
            violations.push({
              kind: "weapon_head",
              aName: "weapon_main",
              bName: hs.name,
              aNodeIdx: -1,
              bNodeIdx: hs.nodeIdx,
              penetration: hit.penetration,
              pointA: hit.pointB,
              pointB: hit.pointA,
            });
          }
        }
        for (const ss of spineSegs) {
          const capS = byNodeIdx.get(ss.nodeIdx);
          if (!capS) continue;
          const hit = checkEllipticalCapsuleVsSegment(
            pose.worldPos[ss.nodeIdx], pose.worldRot[ss.nodeIdx], capS, wStart, wEnd, wRad, 0, 1
          );
          if (hit && hit.penetration >= minReport) {
            violations.push({
              kind: "weapon_body",
              aName: "weapon_main",
              bName: ss.name,
              aNodeIdx: -1,
              bNodeIdx: ss.nodeIdx,
              penetration: hit.penetration,
              pointA: hit.pointB,
              pointB: hit.pointA,
            });
          }
        }
      }
    }

    // 5. Off-hand Shield Face Clearance (ensure forearm/wrist doesn't poke through front face of shield!)
    if (pose.offhandIsShield && pose.weaponOffWorld && rig.offArm && rig.offArm.segs.length >= 2) {
      const m = pose.weaponOffWorld;
      const sOrigin = [m[12], m[13], m[14]];
      const sX = [m[0], m[1], m[2]];
      const sY = [m[4], m[5], m[6]];
      const sZ = [m[8], m[9], m[10]]; // shield outward face normal
      const fore = rig.offArm.segs[1];
      const capF = byNodeIdx.get(fore.nodeIdx);
      const rF = capF ? capF.r : 0.04;
      const [f0, f1] = boneSegmentWorld(pose, fore, 0.10, 1.0);
      for (let i = 0; i <= 4; i++) {
        const pt = vecLerp(f0, f1, i / 4);
        const rel = vecSub(pt, sOrigin);
        const lx = vecDot(rel, sX);
        const ly = vecDot(rel, sY);
        const lz = vecDot(rel, sZ);
        // Inside shield silhouette (0.25w x 0.34h) and protruding past back plane (z=0.0) into/through shield face
        if (Math.abs(lx) < 0.24 && Math.abs(ly) < 0.32 && lz + rF > 0.025) {
          const pen = (lz + rF) - 0.025;
          if (pen >= minReport) {
            violations.push({
              kind: "shield_forearm",
              aName: fore.name,
              bName: "weapon_off",
              aNodeIdx: fore.nodeIdx,
              bNodeIdx: -1,
              penetration: pen,
              pointA: pt,
              pointB: vecAdd(sOrigin, vecAdd(vecScale(sX, lx), vecScale(sY, ly))),
            });
            break;
          }
        }
      }
    }

    violations.sort((a, b) => b.penetration - a.penetration);
    const maxPenetration = violations.length > 0 ? violations[0].penetration : 0;

    return { violations, maxPenetration };
  }

  const api = {
    analyzeSkinnedRig,
    computeRigCapsules,
    closestPointsSegSeg,
    detectPoseSelfCollisions,
    evaluateFighterPose,
    getGuardProfile,
    buildStrikeKeyframes,
    solveTwoBoneIK,
    GUARD_PROFILES,
    transformPoint,
  };

  if (typeof window !== "undefined") {
    window.SwordplaySolver = api;
  }
  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  }
})();

(() => {
  "use strict";

  const CANNON = (typeof window !== "undefined" && window.CANNON)
    || (typeof module !== "undefined" && module.exports ? require("./vendor/cannon-es.umd.js") : null);

  const MAX_JOINTS = 72;
  const GROUP_ENV = 1;
  const GROUP_RAGDOLL = 2;
  const FIXED_DT = 1 / 120;
  const MAX_SIM_SECONDS = 3.2;
  const SETTLE_SPEED = 0.12;
  const SETTLE_ANG_SPEED = 0.22;
  const SETTLE_HOLD_SECONDS = 0.35;

  // Deterministic Mulberry32 PRNG
  function makeRng(seed) {
    let a = (seed >>> 0) || 1;
    return () => {
      a = (a + 0x6d2b79f5) | 0;
      let t = Math.imul(a ^ (a >>> 15), 1 | a);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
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

  function mat4FromPosQuat(pos, quat) {
    const x = quat.x, y = quat.y, z = quat.z, w = quat.w;
    const x2 = x + x, y2 = y + y, z2 = z + z;
    const xx = x * x2, xy = x * y2, xz = x * z2;
    const yy = y * y2, yz = y * z2, zz = z * z2;
    const wx = w * x2, wy = w * y2, wz = w * z2;
    return new Float32Array([
      1 - (yy + zz), xy + wz, xz - wy, 0,
      xy - wz, 1 - (xx + zz), yz + wx, 0,
      xz + wy, yz - wx, 1 - (xx + yy), 0,
      pos.x, pos.y, pos.z, 1,
    ]);
  }

  // Exact inverse of an affine 4x4 matrix with invertible upper 3x3 (handles rotation + uniform/non-uniform scale + translation).
  function mat4InvertAffine(m) {
    const a00 = m[0], a01 = m[4], a02 = m[8];
    const a10 = m[1], a11 = m[5], a12 = m[9];
    const a20 = m[2], a21 = m[6], a22 = m[10];
    const tx = m[12], ty = m[13], tz = m[14];

    const c00 = a11 * a22 - a12 * a21;
    const c01 = -(a10 * a22 - a12 * a20);
    const c02 = a10 * a21 - a11 * a20;
    const c10 = -(a01 * a22 - a02 * a21);
    const c11 = a00 * a22 - a02 * a20;
    const c12 = -(a00 * a21 - a01 * a20);
    const c20 = a01 * a12 - a02 * a11;
    const c21 = -(a00 * a12 - a02 * a10);
    const c22 = a00 * a11 - a01 * a10;

    const det = a00 * c00 + a01 * c01 + a02 * c02;
    if (Math.abs(det) < 1e-10) return mat4Identity();
    const invDet = 1.0 / det;

    // Inverse of upper 3x3 is adjugate / det = transpose(cofactor) / det
    const i00 = c00 * invDet, i01 = c10 * invDet, i02 = c20 * invDet;
    const i10 = c01 * invDet, i11 = c11 * invDet, i12 = c21 * invDet;
    const i20 = c02 * invDet, i21 = c12 * invDet, i22 = c22 * invDet;

    const itx = -(i00 * tx + i01 * ty + i02 * tz);
    const ity = -(i10 * tx + i11 * ty + i12 * tz);
    const itz = -(i20 * tx + i21 * ty + i22 * tz);

    return new Float32Array([
      i00, i10, i20, 0,
      i01, i11, i21, 0,
      i02, i12, i22, 0,
      itx, ity, itz, 1,
    ]);
  }

  function quatFromUnitVectors(from, to) {
    const fx = from[0], fy = from[1], fz = from[2];
    const tx = to[0], ty = to[1], tz = to[2];
    const dot = fx * tx + fy * ty + fz * tz;
    const q = new CANNON.Quaternion();
    if (dot < -0.999999) {
      let ax = 1, ay = 0, az = 0;
      if (Math.abs(fx) > 0.9) { ax = 0; ay = 0; az = 1; }
      const cx = fy * az - fz * ay;
      const cy = fz * ax - fx * az;
      const cz = fx * ay - fy * ax;
      const len = Math.hypot(cx, cy, cz) || 1;
      q.setFromAxisAngle(new CANNON.Vec3(cx / len, cy / len, cz / len), Math.PI);
      return q;
    }
    if (dot > 0.999999) {
      q.set(0, 0, 0, 1);
      return q;
    }
    const cx = fy * tz - fz * ty;
    const cy = fz * tx - fx * tz;
    const cz = fx * ty - fy * tx;
    q.set(cx, cy, cz, 1 + dot);
    q.normalize();
    return q;
  }

  function vecDist(a, b) {
    return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
  }

  function mat4DecomposeTRS(m) {
    const tx = m[12], ty = m[13], tz = m[14];
    const sx = Math.hypot(m[0], m[1], m[2]) || 1;
    const sy = Math.hypot(m[4], m[5], m[6]) || 1;
    const sz = Math.hypot(m[8], m[9], m[10]) || 1;
    const r00 = m[0] / sx, r01 = m[4] / sy, r02 = m[8] / sz;
    const r10 = m[1] / sx, r11 = m[5] / sy, r12 = m[9] / sz;
    const r20 = m[2] / sx, r21 = m[6] / sy, r22 = m[10] / sz;
    const tr = r00 + r11 + r22;
    let qx, qy, qz, qw;
    if (tr > 0) {
      const s = Math.sqrt(tr + 1.0) * 2;
      qw = 0.25 * s; qx = (r21 - r12) / s; qy = (r02 - r20) / s; qz = (r10 - r01) / s;
    } else if (r00 > r11 && r00 > r22) {
      const s = Math.sqrt(1.0 + r00 - r11 - r22) * 2;
      qw = (r21 - r12) / s; qx = 0.25 * s; qy = (r01 + r10) / s; qz = (r02 + r20) / s;
    } else if (r11 > r22) {
      const s = Math.sqrt(1.0 + r11 - r00 - r22) * 2;
      qw = (r02 - r20) / s; qx = (r01 + r10) / s; qy = 0.25 * s; qz = (r12 + r21) / s;
    } else {
      const s = Math.sqrt(1.0 + r22 - r00 - r11) * 2;
      qw = (r10 - r01) / s; qx = (r02 + r20) / s; qy = (r12 + r21) / s; qz = 0.25 * s;
    }
    const qLen = Math.hypot(qx, qy, qz, qw) || 1;
    return {
      t: [tx, ty, tz],
      q: [qx / qLen, qy / qLen, qz / qLen, qw / qLen],
      s: [sx, sy, sz],
    };
  }

  function quatSlerpArr(a, b, t) {
    let bx = b[0], by = b[1], bz = b[2], bw = b[3];
    let dot = a[0] * bx + a[1] * by + a[2] * bz + a[3] * bw;
    if (dot < 0) {
      dot = -dot;
      bx = -bx; by = -by; bz = -bz; bw = -bw;
    }
    if (dot > 0.9995) {
      const rx = a[0] + (bx - a[0]) * t;
      const ry = a[1] + (by - a[1]) * t;
      const rz = a[2] + (bz - a[2]) * t;
      const rw = a[3] + (bw - a[3]) * t;
      const l = Math.hypot(rx, ry, rz, rw) || 1;
      return [rx / l, ry / l, rz / l, rw / l];
    }
    const th0 = Math.acos(Math.min(1, Math.max(-1, dot)));
    const sin0 = Math.sin(th0) || 1;
    const w0 = Math.sin((1 - t) * th0) / sin0;
    const w1 = Math.sin(t * th0) / sin0;
    return [
      a[0] * w0 + bx * w1,
      a[1] * w0 + by * w1,
      a[2] * w0 + bz * w1,
      a[3] * w0 + bw * w1,
    ];
  }

  function mat4FromTRSArr(t, q, s) {
    const x = q[0], y = q[1], z = q[2], w = q[3];
    const x2 = x + x, y2 = y + y, z2 = z + z;
    const xx = x * x2, xy = x * y2, xz = x * z2;
    const yy = y * y2, yz = y * z2, zz = z * z2;
    const wx = w * x2, wy = w * y2, wz = w * z2;
    return new Float32Array([
      (1 - (yy + zz)) * s[0], (xy + wz) * s[0], (xz - wy) * s[0], 0,
      (xy - wz) * s[1], (1 - (xx + zz)) * s[1], (yz + wx) * s[1], 0,
      (xz + wy) * s[2], (yz - wx) * s[2], (1 - (xx + yy)) * s[2], 0,
      t[0], t[1], t[2], 1,
    ]);
  }

  function isSolidTile(tile) {
    return tile === "Wall"
      || tile === "Pillar"
      || tile === "PropSolid"
      || (tile && typeof tile === "object" && tile.LinkedDoor && !tile.LinkedDoor.open);
  }

  function addLocalEnvironmentColliders(world, envMat, state, originX, originZ, radiusTiles) {
    // Ground plane y = 0
    const ground = new CANNON.Body({
      mass: 0,
      material: envMat,
      collisionFilterGroup: GROUP_ENV,
      collisionFilterMask: GROUP_RAGDOLL,
    });
    ground.addShape(new CANNON.Plane());
    ground.quaternion.setFromEuler(-Math.PI / 2, 0, 0);
    world.addBody(ground);

    if (!state || !Array.isArray(state.tiles) || !state.width || !state.height) return;
    const w = state.width;
    const h = state.height;
    const tiles = state.tiles;

    const minX = Math.max(0, Math.floor(originX - radiusTiles));
    const maxX = Math.min(w - 1, Math.ceil(originX + radiusTiles));
    const minY = Math.max(0, Math.floor(originZ - radiusTiles));
    const maxY = Math.min(h - 1, Math.ceil(originZ + radiusTiles));

    const wallHalfH = 2.5;

    // Merge contiguous horizontal runs of solid tiles per row into static wall boxes.
    // 0.11m XZ padding prevents skinned armour/limbs from visually clipping wall or door faces.
    const wallPad = 0.11;
    for (let y = minY; y <= maxY; y++) {
      let runStart = -1;
      for (let x = minX; x <= maxX + 1; x++) {
        const solid = x <= maxX && isSolidTile(tiles[y * w + x]);
        if (solid && runStart < 0) {
          runStart = x;
        } else if (!solid && runStart >= 0) {
          const runLen = x - runStart;
          const body = new CANNON.Body({
            mass: 0,
            material: envMat,
            collisionFilterGroup: GROUP_ENV,
            collisionFilterMask: GROUP_RAGDOLL,
            position: new CANNON.Vec3(runStart + runLen * 0.5, wallHalfH, y + 0.5),
          });
          body.addShape(new CANNON.Box(new CANNON.Vec3(runLen * 0.5 + wallPad, wallHalfH, 0.5 + wallPad)));
          world.addBody(body);
          runStart = -1;
        }
      }
    }

    // Perimeter boundary walls
    const bounds = [
      { pos: [-0.5, wallHalfH, h * 0.5], half: [0.5, wallHalfH, h * 0.5 + 1] },
      { pos: [w + 0.5, wallHalfH, h * 0.5], half: [0.5, wallHalfH, h * 0.5 + 1] },
      { pos: [w * 0.5, wallHalfH, -0.5], half: [w * 0.5 + 1, wallHalfH, 0.5] },
      { pos: [w * 0.5, wallHalfH, h + 0.5], half: [w * 0.5 + 1, wallHalfH, 0.5] },
    ];
    for (const b of bounds) {
      const body = new CANNON.Body({
        mass: 0,
        material: envMat,
        collisionFilterGroup: GROUP_ENV,
        collisionFilterMask: GROUP_RAGDOLL,
        position: new CANNON.Vec3(b.pos[0], b.pos[1], b.pos[2]),
      });
      body.addShape(new CANNON.Box(new CANNON.Vec3(b.half[0], b.half[1], b.half[2])));
      world.addBody(body);
    }
  }

  /**
   * Purely topology-driven skeleton ragdoll instance.
   * Accepts any joint tree `nodes: [{ id, parentId, worldMat0, ibm?, jointIndex? }]`
   * with ZERO hardcoded bone names or creature IDs.
   */
  class RagdollInstance {
    constructor(opts) {
      this.actorId = opts.actorId;
      this.deathTick = (opts.deathInfo && opts.deathInfo.death_tick) || 0;
      this.impactTick = (opts.deathInfo && opts.deathInfo.impact_tick) || 0;
      this.impactForce = (opts.deathInfo && opts.deathInfo.impact_force) || 0;
      this.hitZone = (opts.deathInfo && opts.deathInfo.hit_zone) || "Torso";
      this.massKg = Math.max(8, opts.massKg || 75);
      this.nodes = opts.nodes || [];
      this.isSkinnedGltf = !!opts.isSkinnedGltf;
      this.skinJointCount = opts.skinJointCount || this.nodes.length;
      this.settled = false;
      this.elapsedSec = 0;
      this.settleAccum = 0;
      this.accumulator = 0;
      this.mode = opts.mode === "knockdown" ? "knockdown" : "corpse";
      this.eventKey = opts.eventKey || null;
      this.maxSimSec = (typeof opts.maxSimSec === "number" && opts.maxSimSec > 0.1)
        ? opts.maxSimSec
        : (this.mode === "knockdown" ? 0.66 : MAX_SIM_SECONDS);
      this.blendDurationSec = (typeof opts.blendDurationSec === "number" && opts.blendDurationSec > 0.02)
        ? opts.blendDurationSec
        : 0.22;
      this.targetWorldPos = Array.isArray(opts.targetWorldPos) && opts.targetWorldPos.length >= 2
        ? [Number(opts.targetWorldPos[0]), Number(opts.targetWorldPos[1])]
        : null;
      this.landingBounds = opts.landingBounds || null;
      this.wallSlammed = Boolean(opts.wallSlammed);
      this.phase = "simulating"; // "simulating" | "blending" | "done"
      this.blendElapsedSec = 0;
      this.blendAlpha = 0;
      this.settledWorldMats = null;

      this.world = new CANNON.World({
        gravity: new CANNON.Vec3(0, -16.5, 0),
        allowSleep: false, // managed deterministically via our settle check
      });
      this.world.broadphase = new CANNON.SAPBroadphase(this.world);
      this.world.solver.iterations = 20;
      this.world.solver.tolerance = 0.001;

      const envMat = new CANNON.Material("env");
      const bodyMat = new CANNON.Material("ragdoll");
      const contactMat = new CANNON.ContactMaterial(bodyMat, envMat, {
        friction: 0.72,
        restitution: 0.16,
        contactEquationStiffness: 1e7,
        contactEquationRelaxation: 3,
      });
      this.world.addContactMaterial(contactMat);
      this.world.defaultContactMaterial = contactMat;

      this.simBodies = []; // { nodeId, body, bodyToJoint, radius, parentBodyId, childCount }
      this.simBodyByNodeId = new Map();
      this.rigidBindings = []; // { nodeId, ancestorId, ancToJoint }
      this.nodeById = new Map();
      this.rootBody = null;
      this.initialRootPos = [0, 0, 0];
      this.worldW = (opts.state && opts.state.width) || 64;
      this.worldH = (opts.state && opts.state.height) || 64;
      this.stateTiles = (opts.state && Array.isArray(opts.state.tiles)) ? opts.state.tiles : null;

      this._buildTopologyAndPhysics(opts, envMat, bodyMat);
      this._applyDeathImpulse(opts);

      // Cached output buffers
      this.worldMatsById = new Map();
      this.jointMats = this.isSkinnedGltf ? new Float32Array(MAX_JOINTS * 16) : null;
      this._syncOutputs();
    }

    _buildTopologyAndPhysics(opts, envMat, bodyMat) {
      const nodes = this.nodes;
      if (nodes.length === 0) {
        this.settled = true;
        return;
      }

      const byId = new Map();
      const childrenMap = new Map();
      const posById = new Map();
      for (const n of nodes) {
        byId.set(n.id, n);
        this.nodeById.set(n.id, n);
        childrenMap.set(n.id, []);
        const m = n.worldMat0;
        posById.set(n.id, [m[12], m[13], m[14]]);
      }

      const roots = [];
      for (const n of nodes) {
        if (n.parentId !== null && n.parentId !== undefined && byId.has(n.parentId)) {
          childrenMap.get(n.parentId).push(n.id);
        } else {
          roots.push(n.id);
        }
      }

      // Compute world bounding box of skeleton at t = 0
      let minX = Infinity, maxX = -Infinity;
      let minY = Infinity, maxY = -Infinity;
      let minZ = Infinity, maxZ = -Infinity;
      for (const p of posById.values()) {
        if (p[0] < minX) minX = p[0];
        if (p[0] > maxX) maxX = p[0];
        if (p[1] < minY) minY = p[1];
        if (p[1] > maxY) maxY = p[1];
        if (p[2] < minZ) minZ = p[2];
        if (p[2] > maxZ) maxZ = p[2];
      }
      const spanX = Math.max(0.05, maxX - minX);
      const spanY = Math.max(0.05, maxY - minY);
      const spanZ = Math.max(0.05, maxZ - minZ);
      const charSpan = Math.max(spanX, spanY, spanZ, 0.35);
      this.minY0 = minY;
      this.spanY0 = spanY;
      this.charSpan = charSpan;

      const centerX = (minX + maxX) * 0.5;
      const centerZ = (minZ + maxZ) * 0.5;
      this.initialRootPos = [centerX, (minY + maxY) * 0.5, centerZ];

      // Add local static floor + walls around actor (generous radius for high-force warhammer launches)
      addLocalEnvironmentColliders(this.world, envMat, opts.state, centerX, centerZ, 12);

      // Determine effective root (skip ground-origin wrapper node if it sits at floor with a single elevated child)
      const effectiveRoots = [];
      const skippedWrappers = [];
      for (const rId of roots) {
        const rKids = childrenMap.get(rId) || [];
        const rPos = posById.get(rId);
        if (rKids.length === 1 && spanY > 0.25) {
          const cPos = posById.get(rKids[0]);
          if (rPos[1] <= minY + 0.08 * spanY && cPos[1] >= minY + 0.20 * spanY) {
            effectiveRoots.push(rKids[0]);
            skippedWrappers.push({ wrapperId: rId, childId: rKids[0] });
            continue;
          }
        }
        effectiveRoots.push(rId);
      }
      if (effectiveRoots.length === 0 && nodes.length > 0) {
        effectiveRoots.push(nodes[0].id);
      }

      // Compute subtree geometric span bottom-up
      const subtreeSpan = new Map();
      const calcSpan = (id) => {
        if (subtreeSpan.has(id)) return subtreeSpan.get(id);
        const p0 = posById.get(id);
        let best = 0;
        const kids = childrenMap.get(id) || [];
        const stack = [...kids];
        while (stack.length > 0) {
          const cur = stack.pop();
          const d = vecDist(p0, posById.get(cur));
          if (d > best) best = d;
          const ck = childrenMap.get(cur) || [];
          for (const k of ck) stack.push(k);
        }
        subtreeSpan.set(id, best);
        return best;
      };
      for (const n of nodes) calcSpan(n.id);

      // Select significant joints by pure geometric topology (max 15 simulated rigid bodies)
      const MAX_SIM_BODIES = 15;
      const selected = new Set();
      const simParentOf = new Map(); // nodeId -> nearest selected ancestor id (or null)
      const simDepthOf = new Map();

      const queue = [];
      for (const er of effectiveRoots) {
        selected.add(er);
        simParentOf.set(er, null);
        simDepthOf.set(er, 0);
        queue.push({ id: er, simAnc: er, depth: 0 });
      }

      while (queue.length > 0) {
        const { id, simAnc, depth } = queue.shift();
        const kids = childrenMap.get(id) || [];
        // Prioritize children with larger subtree spans / distances so major limbs & head are selected first
        const orderedKids = [...kids].sort((a, b) => {
          const sa = subtreeSpan.get(a) * 1.4 + vecDist(posById.get(a), posById.get(simAnc));
          const sb = subtreeSpan.get(b) * 1.4 + vecDist(posById.get(b), posById.get(simAnc));
          return sb - sa;
        });

        for (const cid of orderedKids) {
          const distFromAnc = vecDist(posById.get(cid), posById.get(simAnc));
          const cKids = childrenMap.get(cid) || [];
          const cSpan = subtreeSpan.get(cid);
          const isLeaf = cKids.length === 0;

          // Keep body if far enough from its simulated ancestor (root hips allowed closer) AND
          // either has real subtree span or is a major terminal limb/head (skip tiny toes/fingers)
          const minDist = depth === 0 ? charSpan * 0.055 : charSpan * 0.11;
          const isSignificant =
            distFromAnc >= minDist &&
            depth < 4 &&
            (isLeaf ? distFromAnc >= charSpan * 0.13 : (cSpan >= charSpan * 0.09 || cKids.length >= 2));

          let nextAnc = simAnc;
          let nextDepth = depth;
          if (isSignificant && selected.size < MAX_SIM_BODIES) {
            selected.add(cid);
            simParentOf.set(cid, simAnc);
            simDepthOf.set(cid, depth + 1);
            nextAnc = cid;
            nextDepth = depth + 1;
          } else {
            simParentOf.set(cid, simAnc);
          }
          queue.push({ id: cid, simAnc: nextAnc, depth: nextDepth });
        }
      }

      // Count simulated children per selected body
      const simChildrenMap = new Map();
      for (const sid of selected) simChildrenMap.set(sid, []);
      for (const sid of selected) {
        const sp = simParentOf.get(sid);
        if (sp !== null && sp !== undefined && simChildrenMap.has(sp)) {
          simChildrenMap.get(sp).push(sid);
        }
      }

      // Compute segment geometry & relative volume weights for mass distribution
      const bodySpecs = [];
      let totalWeight = 0;

      for (const sid of selected) {
        const pStart = posById.get(sid);
        const simKids = simChildrenMap.get(sid) || [];
        const rawKids = childrenMap.get(sid) || [];
        const sp = simParentOf.get(sid);
        const isCore = sp === null || simKids.length >= 2;

        let pEnd = null;
        if (simKids.length === 1) {
          pEnd = posById.get(simKids[0]);
        } else if (simKids.length > 1) {
          let sx = 0, sy = 0, sz = 0;
          for (const k of simKids) {
            const pk = posById.get(k);
            sx += pk[0]; sy += pk[1]; sz += pk[2];
          }
          pEnd = [sx / simKids.length, sy / simKids.length, sz / simKids.length];
        } else if (rawKids.length > 0) {
          // Use farthest direct child for terminal limbs
          let bestP = posById.get(rawKids[0]);
          let bestD = vecDist(pStart, bestP);
          for (let i = 1; i < rawKids.length; i++) {
            const pk = posById.get(rawKids[i]);
            const d = vecDist(pStart, pk);
            if (d > bestD) { bestD = d; bestP = pk; }
          }
          pEnd = bestP;
        }

        let dir = [0, 1, 0];
        let segLen = charSpan * 0.16;
        if (pEnd && vecDist(pStart, pEnd) > 1e-4) {
          const dx = pEnd[0] - pStart[0];
          const dy = pEnd[1] - pStart[1];
          const dz = pEnd[2] - pStart[2];
          segLen = Math.hypot(dx, dy, dz);
          dir = [dx / segLen, dy / segLen, dz / segLen];
        } else if (sp !== null && sp !== undefined) {
          const pAnc = posById.get(sp);
          const dx = pStart[0] - pAnc[0];
          const dy = pStart[1] - pAnc[1];
          const dz = pStart[2] - pAnc[2];
          const d = Math.hypot(dx, dy, dz);
          if (d > 1e-4) {
            dir = [dx / d, dy / d, dz / d];
            segLen = Math.min(charSpan * 0.18, d * 0.65);
          }
        }
        segLen = Math.max(charSpan * 0.07, Math.min(charSpan * 0.45, segLen));

        let radius = isCore
          ? Math.max(0.065, Math.min(0.32, charSpan * 0.12))
          : Math.max(0.045, Math.min(0.20, charSpan * 0.075));

        const mid = [
          pStart[0] + dir[0] * segLen * 0.5,
          pStart[1] + dir[1] * segLen * 0.5,
          pStart[2] + dir[2] * segLen * 0.5,
        ];
        // Inset capsule spheres by full radius so endpoints reach ground without embedding below y=0
        const halfInner = Math.max(0, segLen * 0.5 - radius);
        const lowestSphereCenterY = mid[1] - Math.abs(dir[1]) * halfInner;
        if (lowestSphereCenterY < radius + 0.008) {
          // Only modestly taper radius for very low-slung ground creatures, never collapsing to paper-thin
          const minAllowedR = Math.max(0.032, charSpan * 0.045);
          radius = Math.max(minAllowedR, lowestSphereCenterY - 0.006);
        }

        const weight = (isCore ? 2.6 : 1.0) * radius * radius * (segLen + radius);
        totalWeight += weight;

        bodySpecs.push({
          nodeId: sid,
          parentBodyId: sp,
          pStart,
          mid,
          dir,
          segLen,
          radius,
          isCore,
          weight,
          childCount: simKids.length,
        });
      }

      // Compute uniform vertical clearance lift if any body's bottom sphere starts below y = 0.012 (flagstone top)
      let uniformLiftY = 0;
      for (const spec of bodySpecs) {
        const halfInner = Math.max(0, spec.segLen * 0.5 - spec.radius);
        const sphereBottom = spec.mid[1] - Math.abs(spec.dir[1]) * halfInner - spec.radius;
        if (sphereBottom < 0.012) {
          uniformLiftY = Math.max(uniformLiftY, 0.012 - sphereBottom);
        }
      }
      uniformLiftY = Math.min(uniformLiftY, charSpan * 0.12);

      // Create CANNON rigid bodies (smooth 2-sphere capsule approximation)
      for (const spec of bodySpecs) {
        const bodyMass = Math.max(0.4, (this.massKg * spec.weight) / Math.max(1e-6, totalWeight));
        const q0 = quatFromUnitVectors([0, 1, 0], spec.dir);
        const body = new CANNON.Body({
          mass: bodyMass,
          material: bodyMat,
          position: new CANNON.Vec3(spec.mid[0], spec.mid[1] + uniformLiftY, spec.mid[2]),
          quaternion: q0,
          linearDamping: 0.22,
          angularDamping: 0.46,
          collisionFilterGroup: GROUP_RAGDOLL,
          collisionFilterMask: GROUP_ENV,
        });

        const halfInner = Math.max(0, spec.segLen * 0.5 - spec.radius);
        if (halfInner > 0.015) {
          body.addShape(new CANNON.Sphere(spec.radius), new CANNON.Vec3(0, -halfInner, 0));
          body.addShape(new CANNON.Sphere(spec.radius), new CANNON.Vec3(0, halfInner, 0));
        } else {
          body.addShape(new CANNON.Sphere(spec.radius));
        }

        this.world.addBody(body);

        const B0 = mat4FromPosQuat(body.position, body.quaternion);
        const W0 = byId.get(spec.nodeId).worldMat0;
        const bodyToJoint = mat4Mul(mat4InvertAffine(B0), W0);

        const entry = {
          nodeId: spec.nodeId,
          body,
          bodyToJoint,
          radius: spec.radius,
          parentBodyId: spec.parentBodyId,
          isCore: spec.isCore,
          childCount: spec.childCount,
          dir: spec.dir,
          pStart: [spec.pStart[0], spec.pStart[1] + uniformLiftY, spec.pStart[2]],
        };
        this.simBodies.push(entry);
        this.simBodyByNodeId.set(spec.nodeId, entry);
        if (!this.rootBody && spec.parentBodyId === null) {
          this.rootBody = entry;
        }
      }
      if (!this.rootBody && this.simBodies.length > 0) {
        this.rootBody = this.simBodies[0];
      }
      if (this.rootBody) {
        const bp = this.rootBody.body.position;
        this.initialRootPos = [bp.x, bp.y, bp.z];
      }

      // Connect parent <-> child bodies with ConeTwistConstraints
      for (const childEntry of this.simBodies) {
        if (childEntry.parentBodyId === null || childEntry.parentBodyId === undefined) continue;
        const parentEntry = this.simBodyByNodeId.get(childEntry.parentBodyId);
        if (!parentEntry) continue;

        const jointPos = new CANNON.Vec3(childEntry.pStart[0], childEntry.pStart[1], childEntry.pStart[2]);
        const pivotA = parentEntry.body.pointToLocalFrame(jointPos);
        const pivotB = childEntry.body.pointToLocalFrame(jointPos);

        const worldAxis = new CANNON.Vec3(childEntry.dir[0], childEntry.dir[1], childEntry.dir[2]);
        const axisA = parentEntry.body.quaternion.inverse().vmult(worldAxis);
        const axisB = childEntry.body.quaternion.inverse().vmult(worldAxis);
        axisA.normalize();
        axisB.normalize();

        const isSpineJoint = childEntry.isCore;
        const constraint = new CANNON.ConeTwistConstraint(parentEntry.body, childEntry.body, {
          pivotA,
          pivotB,
          axisA,
          axisB,
          angle: isSpineJoint ? 0.52 : 0.98,
          twistAngle: isSpineJoint ? 0.30 : 0.52,
          collideConnected: false,
        });
        this.world.addConstraint(constraint);
      }

      // Bind every non-simulated node rigidly to its nearest simulated ancestor,
      // and add compound collision spheres for protruding rigid appendages (e.g., head, feet)
      // so they collide solidly with floor and walls too.
      for (const sw of skippedWrappers) {
        if (!selected.has(sw.wrapperId) && selected.has(sw.childId)) {
          const wAnc = byId.get(sw.childId).worldMat0;
          const wSelf = byId.get(sw.wrapperId).worldMat0;
          this.rigidBindings.push({
            nodeId: sw.wrapperId,
            ancestorId: sw.childId,
            ancToJoint: mat4Mul(mat4InvertAffine(wAnc), wSelf),
          });
        }
      }
      const extraSphereCount = new Map();
      for (const n of nodes) {
        if (selected.has(n.id)) continue;
        if (this.rigidBindings.some((rb) => rb.nodeId === n.id)) continue;
        let ancId = simParentOf.get(n.id);
        if (ancId === null || ancId === undefined || !selected.has(ancId)) {
          ancId = this.rootBody ? this.rootBody.nodeId : null;
        }
        if (ancId !== null && ancId !== undefined && byId.has(ancId)) {
          const wAnc = byId.get(ancId).worldMat0;
          const wSelf = n.worldMat0;
          this.rigidBindings.push({
            nodeId: n.id,
            ancestorId: ancId,
            ancToJoint: mat4Mul(mat4InvertAffine(wAnc), wSelf),
          });
          const ancEntry = this.simBodyByNodeId.get(ancId);
          const count = extraSphereCount.get(ancId) || 0;
          if (ancEntry && count < 2) {
            const np = posById.get(n.id);
            const wp = new CANNON.Vec3(np[0], np[1] + uniformLiftY, np[2]);
            const distToBody = wp.distanceTo(ancEntry.body.position);
            if (distToBody >= ancEntry.radius * 1.15 && np[1] + uniformLiftY >= ancEntry.radius * 0.85) {
              const localOff = ancEntry.body.pointToLocalFrame(wp);
              const subR = Math.max(0.04, Math.min(ancEntry.radius * 0.82, charSpan * 0.075));
              ancEntry.body.addShape(new CANNON.Sphere(subR), localOff);
              extraSphereCount.set(ancId, count + 1);
            }
          }
        }
      }
    }

    _applyDeathImpulse(opts) {
      if (this.simBodies.length === 0) return;
      const deathInfo = opts.deathInfo || {};
      const rng = makeRng(((this.actorId * 2654435761) ^ (this.deathTick * 2246822519)) >>> 0);

      let dirX = Array.isArray(deathInfo.impulse_dir) ? Number(deathInfo.impulse_dir[0] || 0) : 0;
      let dirZ = Array.isArray(deathInfo.impulse_dir) ? Number(deathInfo.impulse_dir[1] || 0) : 0;
      const dirLen = Math.hypot(dirX, dirZ);
      if (dirLen > 1e-4) {
        dirX /= dirLen;
        dirZ /= dirLen;
      } else {
        // Bleed / directionless death: deterministic slump direction
        const angle = rng() * Math.PI * 2;
        dirX = Math.cos(angle);
        dirZ = Math.sin(angle);
      }

      const F = Math.max(0, Number(deathInfo.impact_force || 0));
      const massFactor = Math.pow(this.massKg / 75.0, 0.55);

      let vHoriz = 0.08;
      let vUp = 0.0;
      if (F > 0.15) {
        if (F <= 4.5) {
          vHoriz = (F * 0.14) / massFactor;
          vUp = 0.0;
        } else {
          const heavyExcess = F - 4.5;
          vHoriz = Math.min(13.5, (4.5 * 0.14 + heavyExcess * 0.42) / massFactor);
          vUp = Math.min(4.8, 0.35 + Math.pow(heavyExcess / massFactor, 0.85) * 0.34);
        }
      }

      // Map hit zone to normalized skeleton height so strike hits the right body region
      const zoneHeightTarget = {
        Head: 0.92,
        Torso: 0.62,
        Hands: 0.58,
        Legs: 0.28,
        Feet: 0.08,
      }[this.hitZone] ?? 0.62;

      let struckEntry = this.rootBody || this.simBodies[0];
      let bestScore = Infinity;
      const spanY = Math.max(0.1, this.spanY0);
      for (const entry of this.simBodies) {
        const normH = (entry.body.position.y - this.minY0) / spanY;
        let score = Math.abs(normH - zoneHeightTarget);
        if (this.hitZone === "Hands" && !entry.isCore) score -= 0.15;
        if (score < bestScore) {
          bestScore = score;
          struckEntry = entry;
        }
      }

      // Perpendicular horizontal tumble axis (rotates body backwards away from blow)
      const perpX = dirZ;
      const perpZ = -dirX;
      const tumbleSign = (this.hitZone === "Legs" || this.hitZone === "Feet") ? -0.85 : 1.0;
      const baseSpin = F <= 0.15
        ? 0.45
        : (F <= 4.5
          ? (0.55 + vHoriz * 0.55) * tumbleSign
          : Math.min(8.5, 1.2 + vHoriz * 0.85) * tumbleSign);
      const yawSpin = (rng() - 0.5) * 2.0 * Math.min(2.2, Math.max(0.25, F / 7.0));
      const jitterLat = (rng() - 0.5) * Math.min(0.45, vHoriz * 0.08);

      for (const entry of this.simBodies) {
        const b = entry.body;
        const isStruck = entry === struckEntry || entry.nodeId === struckEntry.parentBodyId;
        const bodyMult = isStruck ? 1.18 : 0.86;
        const upMult = isStruck ? 1.12 : 0.88;
        const limbJitter = (rng() - 0.5) * Math.min(0.35, 0.08 + vHoriz * 0.04);

        b.velocity.set(
          dirX * vHoriz * bodyMult + perpX * (jitterLat + limbJitter),
          vUp * upMult + (rng() - 0.3) * Math.min(0.4, vUp * 0.12),
          dirZ * vHoriz * bodyMult + perpZ * (jitterLat + limbJitter)
        );

        const spinMult = isStruck ? 1.25 : 0.85;
        b.angularVelocity.set(
          perpX * baseSpin * spinMult + (rng() - 0.5) * 0.5,
          yawSpin + (rng() - 0.5) * 0.8,
          perpZ * baseSpin * spinMult + (rng() - 0.5) * 0.5
        );
      }
    }

    step(dtSec) {
      if (this.settled || this.simBodies.length === 0) return false;
      const clampedDt = Math.min(0.05, Math.max(0, dtSec));
      if (this.mode === "knockdown" && this.phase === "blending") {
        this.blendElapsedSec += clampedDt;
        const raw = Math.min(1, Math.max(0, this.blendElapsedSec / Math.max(0.02, this.blendDurationSec)));
        this.blendAlpha = raw * raw * (3 - 2 * raw);
        if (raw >= 1) {
          this.blendAlpha = 1;
          this.phase = "done";
          this.settled = true;
        }
        return !this.settled;
      }
      this.accumulator += clampedDt;
      let stepped = false;
      let substeps = 0;
      while (this.accumulator >= FIXED_DT && substeps < 8 && !this.settled && this.phase === "simulating") {
        this._stepFixed();
        this.accumulator -= FIXED_DT;
        substeps++;
        stepped = true;
      }
      if (stepped) {
        this._syncOutputs();
        if (this.mode === "knockdown" && this.phase === "blending" && !this.settledWorldMats) {
          this._snapshotSettledWorldMats();
        }
      }
      return !this.settled;
    }

    fastForward() {
      if (this.settled || this.simBodies.length === 0) return;
      const maxSteps = Math.ceil(this.maxSimSec / FIXED_DT) + 4;
      for (let i = 0; i < maxSteps && !this.settled && this.phase === "simulating"; i++) {
        this._stepFixed();
      }
      this._syncOutputs();
      if (this.mode === "knockdown") {
        this._snapshotSettledWorldMats();
        this.phase = "done";
        this.blendAlpha = 1;
        this.settled = true;
      } else {
        this.settled = true;
      }
    }

    _snapshotSettledWorldMats() {
      this.settledWorldMats = new Map();
      for (const [k, m] of this.worldMatsById.entries()) {
        this.settledWorldMats.set(k, new Float32Array(m));
      }
    }

    _stepFixed() {
      this.world.step(FIXED_DT);
      this.elapsedSec += FIXED_DT;

      // For survivable knockdowns, gently steer the sprawling body onto the authoritative landing tile
      // after the initial throw / wall-rebound impulse so limbs never desync from the tactical grid.
      if (this.mode === "knockdown" && this.targetWorldPos && this.rootBody && this.elapsedSec >= 0.14) {
        const rb = this.rootBody.body;
        const steerT = Math.min(1, (this.elapsedSec - 0.14) / 0.38);
        const dx = this.targetWorldPos[0] - rb.position.x;
        const dz = this.targetWorldPos[1] - rb.position.z;
        const kPull = (8.5 + steerT * 14.0) * FIXED_DT;
        const damp = Math.max(0.76, 0.94 - steerT * 0.14);
        for (const entry of this.simBodies) {
          const b = entry.body;
          const weight = entry === this.rootBody ? 1.0 : 0.45;
          b.velocity.x = b.velocity.x * damp + dx * kPull * weight;
          b.velocity.z = b.velocity.z * damp + dz * kPull * weight;
          b.angularVelocity.scale(0.92, b.angularVelocity);
        }
      }

      let maxLinSq = 0;
      let maxAngSq = 0;
      for (const entry of this.simBodies) {
        const b = entry.body;
        // Safety floor & map bounds clamp so no limb ever sinks beneath flagstones (y = 0.010)
        const floorMinY = entry.radius + 0.012;
        if (b.position.y < floorMinY) {
          b.position.y = floorMinY;
          if (b.velocity.y < 0) b.velocity.y *= -0.1;
          b.velocity.x *= 0.82;
          b.velocity.z *= 0.82;
        }
        if (b.position.x < 0.15) { b.position.x = 0.15; if (b.velocity.x < 0) b.velocity.x *= -0.2; }
        if (b.position.x > this.worldW - 0.15) { b.position.x = this.worldW - 0.15; if (b.velocity.x > 0) b.velocity.x *= -0.2; }
        if (b.position.z < 0.15) { b.position.z = 0.15; if (b.velocity.z < 0) b.velocity.z *= -0.2; }
        if (b.position.z > this.worldH - 0.15) { b.position.z = this.worldH - 0.15; if (b.velocity.z > 0) b.velocity.z *= -0.2; }

        // Prevent high-impulse limbs from resting inside solid wall/door tiles
        if (this.stateTiles) {
          const tx = Math.floor(b.position.x);
          const tz = Math.floor(b.position.z);
          if (tx >= 0 && tx < this.worldW && tz >= 0 && tz < this.worldH && isSolidTile(this.stateTiles[tz * this.worldW + tx])) {
            const cands = [
              [tx - 1, tz, tx - 0.14, b.position.z],
              [tx + 1, tz, tx + 1.14, b.position.z],
              [tx, tz - 1, b.position.x, tz - 0.14],
              [tx, tz + 1, b.position.x, tz + 1.14],
            ];
            let best = null;
            let bestD = Infinity;
            for (const [nx, nz, px, pz] of cands) {
              if (nx < 0 || nx >= this.worldW || nz < 0 || nz >= this.worldH) continue;
              if (isSolidTile(this.stateTiles[nz * this.worldW + nx])) continue;
              const d = Math.hypot(px - b.position.x, pz - b.position.z);
              if (d < bestD) { bestD = d; best = [px, pz]; }
            }
            if (best) {
              b.position.x = best[0];
              b.position.z = best[1];
              b.velocity.x *= -0.2;
              b.velocity.z *= -0.2;
            }
          }
        }

        // Enforce walkable landing bounds for survivable knockdowns
        if (this.mode === "knockdown" && this.landingBounds && entry === this.rootBody && this.elapsedSec >= 0.24) {
          const lb = this.landingBounds;
          if (b.position.x < lb.minX) { b.position.x = lb.minX; if (b.velocity.x < 0) b.velocity.x *= -0.2; }
          if (b.position.x > lb.maxX) { b.position.x = lb.maxX; if (b.velocity.x > 0) b.velocity.x *= -0.2; }
          if (b.position.z < lb.minZ) { b.position.z = lb.minZ; if (b.velocity.z < 0) b.velocity.z *= -0.2; }
          if (b.position.z > lb.maxZ) { b.position.z = lb.maxZ; if (b.velocity.z > 0) b.velocity.z *= -0.2; }
        }

        // Extra ground contact rolling resistance so bodies stop cleanly without rolling like spheres
        if (b.position.y <= entry.radius * 1.45) {
          b.velocity.x *= 0.945;
          b.velocity.z *= 0.945;
          b.angularVelocity.scale(0.88, b.angularVelocity);
        }

        const linSq = b.velocity.lengthSquared();
        const angSq = b.angularVelocity.lengthSquared();
        if (linSq > maxLinSq) maxLinSq = linSq;
        if (angSq > maxAngSq) maxAngSq = angSq;
      }

      const holdNeeded = this.mode === "knockdown" ? 0.08 : SETTLE_HOLD_SECONDS;
      const speedThresh = this.mode === "knockdown" ? SETTLE_SPEED * 1.8 : SETTLE_SPEED;
      const angThresh = this.mode === "knockdown" ? SETTLE_ANG_SPEED * 1.8 : SETTLE_ANG_SPEED;
      if (maxLinSq < speedThresh * speedThresh && maxAngSq < angThresh * angThresh) {
        this.settleAccum += FIXED_DT;
        if (this.settleAccum >= holdNeeded) {
          if (this.mode === "knockdown") {
            this.phase = "blending";
          } else {
            this.settled = true;
          }
        }
      } else {
        this.settleAccum = 0;
      }

      if (this.elapsedSec >= this.maxSimSec) {
        if (this.mode === "knockdown") {
          this.phase = "blending";
        } else {
          this.settled = true;
        }
      }
    }

    // Smoothly blend settled ragdoll bone transforms into an articulated Prone pose (alpha in 0..1)
    applyProneBlend(targetModelMat, targetPose, skinJoints) {
      if (!this.isSkinnedGltf || !this.jointMats || !targetPose || !targetPose.nodeWorldMats) {
        return this.jointMats;
      }
      if (!this.settledWorldMats) {
        this._snapshotSettledWorldMats();
      }
      const alpha = Math.min(1, Math.max(0, this.blendAlpha));
      for (let i = 0; i < MAX_JOINTS; i++) {
        const o = i * 16;
        this.jointMats[o] = 1; this.jointMats[o + 1] = 0; this.jointMats[o + 2] = 0; this.jointMats[o + 3] = 0;
        this.jointMats[o + 4] = 0; this.jointMats[o + 5] = 1; this.jointMats[o + 6] = 0; this.jointMats[o + 7] = 0;
        this.jointMats[o + 8] = 0; this.jointMats[o + 9] = 0; this.jointMats[o + 10] = 1; this.jointMats[o + 11] = 0;
        this.jointMats[o + 12] = 0; this.jointMats[o + 13] = 0; this.jointMats[o + 14] = 0; this.jointMats[o + 15] = 1;
      }
      const joints = skinJoints || this.nodes;
      for (const j of joints) {
        const jIdx = j.index !== undefined ? j.index : j.jointIndex;
        if (jIdx === undefined || jIdx < 0 || jIdx >= MAX_JOINTS) continue;
        const name = j.name || j.id;
        const targetLocal = targetPose.nodeWorldMats.get(name);
        const targetWorld = targetLocal ? mat4Mul(targetModelMat, targetLocal) : (this.settledWorldMats.get(name) || mat4Identity());
        const fromWorld = this.settledWorldMats.get(name) || targetWorld;

        let blendedWorld = targetWorld;
        if (alpha < 0.999) {
          const dA = mat4DecomposeTRS(fromWorld);
          const dB = mat4DecomposeTRS(targetWorld);
          const t = [
            dA.t[0] + (dB.t[0] - dA.t[0]) * alpha,
            dA.t[1] + (dB.t[1] - dA.t[1]) * alpha,
            dA.t[2] + (dB.t[2] - dA.t[2]) * alpha,
          ];
          const q = quatSlerpArr(dA.q, dB.q, alpha);
          const s = [
            dA.s[0] + (dB.s[0] - dA.s[0]) * alpha,
            dA.s[1] + (dB.s[1] - dA.s[1]) * alpha,
            dA.s[2] + (dB.s[2] - dA.s[2]) * alpha,
          ];
          const cand = mat4FromTRSArr(t, q, s);
          if (cand.every(Number.isFinite)) {
            blendedWorld = cand;
          }
        }
        this.worldMatsById.set(name, blendedWorld);
        const jm = j.ibm ? mat4Mul(blendedWorld, j.ibm) : blendedWorld;
        this.jointMats.set(jm, jIdx * 16);
      }
      return this.jointMats;
    }

    // Resolve an equipment socket's world transform from live/blended ragdoll parent joint matrices
    getSocketWorldMat(socketName, model) {
      if (!socketName || !model || !Array.isArray(model.nodes)) return null;
      const direct = this.worldMatsById.get(socketName);
      if (direct) return direct;
      const sock = model.nodes.find((n) => n.name === socketName);
      if (!sock || sock.parent < 0 || !model.nodes[sock.parent]) return null;
      const pName = model.nodes[sock.parent].name;
      const pMat = this.worldMatsById.get(pName);
      if (!pMat) return null;
      const locT = sock.translation || [0, 0, 0];
      const locR = sock.rotation || [0, 0, 0, 1];
      const locS = sock.scale || [1, 1, 1];
      return mat4Mul(pMat, mat4FromTRSArr(locT, locR, locS));
    }

    _syncOutputs() {
      this.worldMatsById.clear();
      for (const entry of this.simBodies) {
        const bt = mat4FromPosQuat(entry.body.position, entry.body.quaternion);
        const wt = mat4Mul(bt, entry.bodyToJoint);
        this.worldMatsById.set(entry.nodeId, wt);
      }
      for (const rb of this.rigidBindings) {
        const wAnc = this.worldMatsById.get(rb.ancestorId);
        if (wAnc) {
          this.worldMatsById.set(rb.nodeId, mat4Mul(wAnc, rb.ancToJoint));
        }
      }

      if (this.isSkinnedGltf && this.jointMats) {
        for (let i = 0; i < MAX_JOINTS; i++) {
          const o = i * 16;
          this.jointMats[o] = 1; this.jointMats[o + 1] = 0; this.jointMats[o + 2] = 0; this.jointMats[o + 3] = 0;
          this.jointMats[o + 4] = 0; this.jointMats[o + 5] = 1; this.jointMats[o + 6] = 0; this.jointMats[o + 7] = 0;
          this.jointMats[o + 8] = 0; this.jointMats[o + 9] = 0; this.jointMats[o + 10] = 1; this.jointMats[o + 11] = 0;
          this.jointMats[o + 12] = 0; this.jointMats[o + 13] = 0; this.jointMats[o + 14] = 0; this.jointMats[o + 15] = 1;
        }
        for (const n of this.nodes) {
          if (n.jointIndex === undefined || n.jointIndex < 0 || n.jointIndex >= MAX_JOINTS) continue;
          const wt = this.worldMatsById.get(n.id) || n.worldMat0;
          const jm = n.ibm ? mat4Mul(wt, n.ibm) : wt;
          this.jointMats.set(jm, n.jointIndex * 16);
        }
      }
    }

    getRootWorldPos() {
      if (this.rootBody) {
        const p = this.rootBody.body.position;
        return [p.x, p.y, p.z];
      }
      return [...this.initialRootPos];
    }

    getDisplacementXZ() {
      const cur = this.getRootWorldPos();
      return Math.hypot(cur[0] - this.initialRootPos[0], cur[2] - this.initialRootPos[2]);
    }
  }

  class RagdollManager {
    constructor() {
      this.instances = new Map(); // actorId -> corpse RagdollInstance
      this.knockdowns = new Map(); // actorId -> survivable knockdown RagdollInstance
      this.zoneKey = null;
      this.lastStepMs = null;
    }

    isAvailable() {
      return !!CANNON;
    }

    clear() {
      this.instances.clear();
      this.knockdowns.clear();
      this.zoneKey = null;
      this.lastStepMs = null;
    }

    syncZone(state) {
      if (!state) return;
      const nextKey = `${state.seed || 0}:${state.zone_id || "Keep"}:${state.width}x${state.height}`;
      if (this.zoneKey !== null && this.zoneKey !== nextKey) {
        this.instances.clear();
        this.knockdowns.clear();
      }
      this.zoneKey = nextKey;
    }

    get(actorId) {
      return this.instances.get(actorId) || null;
    }

    getKnockdown(actorId) {
      return this.knockdowns.get(actorId) || null;
    }

    releaseKnockdown(actorId) {
      if (this.knockdowns.delete(actorId)) {
        this._publishStatus();
      }
    }

    ensureForGltf(actor, model, modelMat0, initialPose, state, opts = {}) {
      if (!CANNON || !actor || !model || !model.skin) return null;
      this.syncZone(state);
      // Death supersedes any active survivable knockdown cleanly
      this.knockdowns.delete(actor.id);
      const existing = this.instances.get(actor.id);
      if (existing) return existing;

      const nodes = [];
      for (const j of model.skin.joints) {
        const nodeLocalWorld = (initialPose && initialPose.nodeWorldMats && initialPose.nodeWorldMats.get(j.name))
          || mat4Identity();
        const worldMat0 = mat4Mul(modelMat0, nodeLocalWorld);
        nodes.push({
          id: j.name,
          parentId: j.parentJointName,
          worldMat0,
          ibm: j.ibm,
          jointIndex: j.index,
        });
      }

      const inst = new RagdollInstance({
        actorId: actor.id,
        mode: "corpse",
        deathInfo: actor.death_info || opts.deathInfo || null,
        massKg: actor.mass_kg || 75,
        nodes,
        isSkinnedGltf: true,
        skinJointCount: model.skin.joints.length,
        state,
      });

      if (opts.fastForward) {
        inst.fastForward();
      } else {
        this.lastStepMs = null;
      }
      this.instances.set(actor.id, inst);
      this._publishStatus();
      return inst;
    }

    ensureKnockdownForGltf(actor, model, modelMat0, initialPose, state, spec = {}) {
      if (!CANNON || !actor || !model || !model.skin) return null;
      this.syncZone(state);
      const eventKey = spec.eventKey || `kd_${actor.id}_${spec.tick || 0}`;
      const existing = this.knockdowns.get(actor.id);
      if (existing && existing.eventKey === eventKey) {
        return existing;
      }

      const nodes = [];
      for (const j of model.skin.joints) {
        const nodeLocalWorld = (initialPose && initialPose.nodeWorldMats && initialPose.nodeWorldMats.get(j.name))
          || mat4Identity();
        const worldMat0 = mat4Mul(modelMat0, nodeLocalWorld);
        nodes.push({
          id: j.name,
          parentId: j.parentJointName,
          worldMat0,
          ibm: j.ibm,
          jointIndex: j.index,
        });
      }

      const dir = Array.isArray(spec.impulseDir) ? spec.impulseDir : [1, 0];
      const force = typeof spec.impactForce === "number" ? spec.impactForce : 8.5;
      const inst = new RagdollInstance({
        actorId: actor.id,
        mode: "knockdown",
        eventKey,
        deathInfo: {
          death_tick: spec.tick || 0,
          impulse_dir: dir,
          impact_force: force,
          hit_zone: spec.hitZone || "Torso",
        },
        targetWorldPos: spec.targetWorldPos || null,
        landingBounds: spec.landingBounds || null,
        wallSlammed: Boolean(spec.wallSlammed),
        maxSimSec: spec.maxSimSec || 0.66,
        blendDurationSec: spec.blendDurationSec || 0.22,
        massKg: actor.mass_kg || 75,
        nodes,
        isSkinnedGltf: true,
        skinJointCount: model.skin.joints.length,
        state,
      });

      this.lastStepMs = null;
      this.knockdowns.set(actor.id, inst);
      this._publishStatus();
      return inst;
    }

    stepAll(nowMs) {
      if (this.instances.size === 0 && this.knockdowns.size === 0) {
        this.lastStepMs = nowMs;
        return false;
      }
      const dt = this.lastStepMs === null
        ? (1 / 60)
        : Math.min(0.05, Math.max(0.001, (nowMs - this.lastStepMs) / 1000));
      this.lastStepMs = nowMs;

      let anyActive = false;
      for (const inst of this.instances.values()) {
        if (!inst.settled) {
          inst.step(dt);
          if (!inst.settled) anyActive = true;
        }
      }
      for (const inst of this.knockdowns.values()) {
        if (!inst.settled) {
          inst.step(dt);
          if (!inst.settled) anyActive = true;
        }
      }
      this._publishStatus();
      return anyActive;
    }

    hasActiveRagdolls() {
      for (const inst of this.instances.values()) {
        if (!inst.settled) return true;
      }
      for (const inst of this.knockdowns.values()) {
        if (!inst.settled) return true;
      }
      return false;
    }

    getStatus() {
      const corpses = [];
      for (const inst of this.instances.values()) {
        const pos = inst.getRootWorldPos();
        corpses.push({
          actorId: inst.actorId,
          mode: "corpse",
          settled: inst.settled,
          bodies: inst.simBodies.length,
          impactForce: Math.round(inst.impactForce * 100) / 100,
          displacementXZ: Math.round(inst.getDisplacementXZ() * 1000) / 1000,
          x: Math.round(pos[0] * 100) / 100,
          y: Math.round(pos[1] * 100) / 100,
          z: Math.round(pos[2] * 100) / 100,
        });
      }
      const knockdowns = [];
      for (const inst of this.knockdowns.values()) {
        const pos = inst.getRootWorldPos();
        knockdowns.push({
          actorId: inst.actorId,
          mode: "knockdown",
          eventKey: inst.eventKey,
          phase: inst.phase,
          blendAlpha: Math.round(inst.blendAlpha * 100) / 100,
          settled: inst.settled,
          wallSlammed: inst.wallSlammed,
          bodies: inst.simBodies.length,
          impactForce: Math.round(inst.impactForce * 100) / 100,
          displacementXZ: Math.round(inst.getDisplacementXZ() * 1000) / 1000,
          x: Math.round(pos[0] * 100) / 100,
          y: Math.round(pos[1] * 100) / 100,
          z: Math.round(pos[2] * 100) / 100,
        });
      }
      return {
        engine: "cannon-es",
        available: !!CANNON,
        totalCorpses: corpses.length,
        totalKnockdowns: knockdowns.length,
        activeRagdolls: corpses.filter((c) => !c.settled).length + knockdowns.filter((k) => !k.settled).length,
        corpses,
        knockdowns,
      };
    }

    _publishStatus() {
      if (typeof window !== "undefined") {
        window.__RAGDOLL_STATUS = this.getStatus();
      }
    }
  }

  const manager = new RagdollManager();

  if (typeof window !== "undefined") {
    window.RagdollPhysics = manager;
    window.__RAGDOLL_STATUS = manager.getStatus();
  }
  if (typeof module !== "undefined" && module.exports) {
    module.exports = {
      RagdollManager,
      RagdollInstance,
      mat4InvertAffine,
      mat4Mul,
      mat4FromPosQuat,
      mat4Identity,
    };
  }
})();

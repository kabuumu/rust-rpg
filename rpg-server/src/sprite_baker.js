(() => {
  "use strict";

  const CLASS_INFLATION = {
    padded: 0.045,
    leather: 0.060,
    mail: 0.080,
    plate: 0.120,
  };

  const VIRTUAL_W = 428;
  const VIRTUAL_H = 240;
  const RENDER_W = 856;
  const RENDER_H = 480;

  const ZOOM_PRESETS = {
    Close: { orthoH: 9.2 },
    Medium: { orthoH: 11.4 },
    Wide: { orthoH: 15.2 },
  };

  const SCENE_PITCH_RAD = 30 * (Math.PI / 180);
  const SCENE_YAW_RAD = -45 * (Math.PI / 180);
  const PAPERDOLL_PITCH_RAD = 36 * (Math.PI / 180);

  // Surface classes packed into aMatProps.z (0=Env, 1=Prop, 2=Actor, 3=Emissive)
  const SURF_ENV = 0;
  const SURF_PROP = 1;
  const SURF_ACTOR = 2;
  const SURF_EMISSIVE = 3;

  // Procedural world-space GLSL texture IDs packed into aMatProps.w
  const TEX_NONE = 0;
  const TEX_BRICK = 1;
  const TEX_WOOD = 2;
  const TEX_COBBLE = 3;
  const TEX_FLAGSTONE = 4;
  const TEX_PLASTER = 5;
  const TEX_GRASS = 6;
  const TEX_DIRT = 7;
  const TEX_SHINGLE = 8;
  const TEX_BARK = 9;
  const TEX_FOLIAGE = 10;
  const TEX_METAL = 11;
  const TEX_DITHER_OVERLAY = 12;

  const TEX_NAME_TO_ID = {
    brick: TEX_BRICK,
    wood: TEX_WOOD,
    cobble: TEX_COBBLE,
    flagstone: TEX_FLAGSTONE,
    plaster: TEX_PLASTER,
    grass: TEX_GRASS,
    dirt: TEX_DIRT,
    shingle: TEX_SHINGLE,
    bark: TEX_BARK,
    foliage: TEX_FOLIAGE,
    metal: TEX_METAL,
  };

  function resolveTexId(texName) {
    if (!texName) return TEX_NONE;
    return TEX_NAME_TO_ID[texName] || TEX_NONE;
  }

  // --- Lightweight 4x4 Matrix Math ---
  function mat4Identity() {
    return new Float32Array([
      1, 0, 0, 0,
      0, 1, 0, 0,
      0, 0, 1, 0,
      0, 0, 0, 1,
    ]);
  }

  function mat4Mul(a, b) {
    const out = new Float32Array(16);
    for (let c = 0; c < 4; c++) {
      for (let r = 0; r < 4; r++) {
        out[c * 4 + r] =
          a[0 * 4 + r] * b[c * 4 + 0] +
          a[1 * 4 + r] * b[c * 4 + 1] +
          a[2 * 4 + r] * b[c * 4 + 2] +
          a[3 * 4 + r] * b[c * 4 + 3];
      }
    }
    return out;
  }

  function mat4Translate(m, x, y, z) {
    const t = mat4Identity();
    t[12] = x;
    t[13] = y;
    t[14] = z;
    return mat4Mul(m, t);
  }

  function mat4Scale(m, sx, sy, sz) {
    const s = mat4Identity();
    s[0] = sx;
    s[5] = sy;
    s[10] = sz;
    return mat4Mul(m, s);
  }

  function mat4RotateX(m, rad) {
    const c = Math.cos(rad);
    const s = Math.sin(rad);
    const r = new Float32Array([
      1, 0, 0, 0,
      0, c, s, 0,
      0, -s, c, 0,
      0, 0, 0, 1,
    ]);
    return mat4Mul(m, r);
  }

  function mat4RotateY(m, rad) {
    const c = Math.cos(rad);
    const s = Math.sin(rad);
    const r = new Float32Array([
      c, 0, -s, 0,
      0, 1, 0, 0,
      s, 0, c, 0,
      0, 0, 0, 1,
    ]);
    return mat4Mul(m, r);
  }

  function mat4RotateZ(m, rad) {
    const c = Math.cos(rad);
    const s = Math.sin(rad);
    const r = new Float32Array([
      c, s, 0, 0,
      -s, c, 0, 0,
      0, 0, 1, 0,
      0, 0, 0, 1,
    ]);
    return mat4Mul(m, r);
  }

  function mat4Ortho(l, r, b, t, n, f) {
    const out = new Float32Array(16);
    out[0] = 2 / (r - l);
    out[5] = 2 / (t - b);
    out[10] = -2 / (f - n);
    out[12] = -(r + l) / (r - l);
    out[13] = -(t + b) / (t - b);
    out[14] = -(f + n) / (f - n);
    out[15] = 1;
    return out;
  }

  function transformVec3(m, x, y, z) {
    return [
      m[0] * x + m[4] * y + m[8] * z + m[12],
      m[1] * x + m[5] * y + m[9] * z + m[13],
      m[2] * x + m[6] * y + m[10] * z + m[14],
    ];
  }

  function tileHash(x, y) {
    let h = (x * 374761393 + y * 668265263) | 0;
    h = ((h ^ (h >> 13)) * 1274126177) | 0;
    return ((h ^ (h >> 16)) >>> 0) / 4294967295;
  }

  // --- Second-Order Damped Spring Stepper ---
  function evalSpring(target, freqHz, zeta, rInit, tSec) {
    if (tSec <= 0) return 0;
    const w = 2 * Math.PI * freqHz;
    const exp = Math.exp(-zeta * w * tSec);
    if (zeta < 1.0) {
      const wd = w * Math.sqrt(1.0 - zeta * zeta);
      const osc = Math.cos(wd * tSec) + ((zeta * w + rInit) / wd) * Math.sin(wd * tSec);
      return target * (1.0 - exp * osc);
    }
    return target * (1.0 - exp);
  }

  // --- Flat-Shaded 13-Float Procedural Mesh Builder ---
  // Vertex format: x, y, z, nx, ny, nz, r, g, b, metalness, visState, surfaceClass, texId
  class MeshBuilder {
    constructor() {
      this.verts = [];
      this.visState = 1.0;
      this.surfaceClass = SURF_ENV;
      this.texId = TEX_NONE;
    }

    pushTri(p0, p1, p2, rgb, metalness) {
      const ux = p1[0] - p0[0], uy = p1[1] - p0[1], uz = p1[2] - p0[2];
      const vx = p2[0] - p0[0], vy = p2[1] - p0[1], vz = p2[2] - p0[2];
      let nx = uy * vz - uz * vy;
      let ny = uz * vx - ux * vz;
      let nz = ux * vy - uy * vx;
      const len = Math.hypot(nx, ny, nz) || 1;
      nx /= len; ny /= len; nz /= len;
      const r = (rgb[0] ?? 150) / 255;
      const g = (rgb[1] ?? 150) / 255;
      const b = (rgb[2] ?? 150) / 255;
      const m = metalness || 0;
      const v = this.visState;
      const sc = this.surfaceClass;
      const tid = this.texId || 0;
      this.verts.push(
        p0[0], p0[1], p0[2], nx, ny, nz, r, g, b, m, v, sc, tid,
        p1[0], p1[1], p1[2], nx, ny, nz, r, g, b, m, v, sc, tid,
        p2[0], p2[1], p2[2], nx, ny, nz, r, g, b, m, v, sc, tid
      );
    }

    pushQuad(p0, p1, p2, p3, rgb, metalness) {
      this.pushTri(p0, p1, p2, rgb, metalness);
      this.pushTri(p0, p2, p3, rgb, metalness);
    }

    addTaperedBox(mat, wTop, dTop, wBot, dBot, h, yOffset, rgb, metalness) {
      const hxT = wTop * 0.5, hzT = dTop * 0.5;
      const hxB = wBot * 0.5, hzB = dBot * 0.5;
      const y0 = yOffset;
      const y1 = yOffset + h;
      const b0 = transformVec3(mat, -hxB, y0, -hzB);
      const b1 = transformVec3(mat, hxB, y0, -hzB);
      const b2 = transformVec3(mat, hxB, y0, hzB);
      const b3 = transformVec3(mat, -hxB, y0, hzB);
      const t0 = transformVec3(mat, -hxT, y1, -hzT);
      const t1 = transformVec3(mat, hxT, y1, -hzT);
      const t2 = transformVec3(mat, hxT, y1, hzT);
      const t3 = transformVec3(mat, -hxT, y1, hzT);

      this.pushQuad(b3, b2, t2, t3, rgb, metalness);
      this.pushQuad(b1, b0, t0, t1, rgb, metalness);
      this.pushQuad(b2, b1, t1, t2, rgb, metalness);
      this.pushQuad(b0, b3, t3, t0, rgb, metalness);
      this.pushQuad(t3, t2, t1, t0, rgb, metalness);
      this.pushQuad(b0, b1, b2, b3, rgb, metalness);
    }

    addBeveledOctaBox(mat, w, h, d, yOffset, bevel, rgb, metalness) {
      const hx = w * 0.5, hz = d * 0.5;
      const bx = Math.max(0.01, hx - bevel);
      const bz = Math.max(0.01, hz - bevel);
      const y0 = yOffset, y1 = yOffset + h;
      const ym0 = y0 + bevel, ym1 = y1 - bevel;
      this.addTaperedBox(mat, bx * 2, bz * 2, w, d, Math.max(0.02, y1 - ym1), ym1, rgb, metalness);
      this.addTaperedBox(mat, w, d, w, d, Math.max(0.02, ym1 - ym0), ym0, rgb, metalness);
      this.addTaperedBox(mat, w, d, bx * 2, bz * 2, Math.max(0.02, ym0 - y0), y0, rgb, metalness);
    }

    addHorn(mat, baseR, len, rgb, metalness) {
      this.addTaperedBox(mat, baseR * 0.3, baseR * 0.3, baseR, baseR, len, 0, rgb, metalness);
    }

    addFlatRect(x0, y, z0, x1, z1, rgb, metalness = 0.0) {
      const p0 = [x0, y, z1];
      const p1 = [x1, y, z1];
      const p2 = [x1, y, z0];
      const p3 = [x0, y, z0];
      this.pushQuad(p0, p1, p2, p3, rgb, metalness);
    }

    addFrustum(mat, bw, bd, tw, td, h, sides, rgb, metalness) {
      if (sides === 4) {
        this.addTaperedBox(mat, tw, td, bw, bd, h, 0, rgb, metalness);
        return;
      }
      const n = Math.max(4, sides | 0);
      const bPts = [];
      const tPts = [];
      const brx = bw * 0.5, brz = bd * 0.5;
      const trx = tw * 0.5, trz = td * 0.5;
      for (let i = 0; i < n; i++) {
        const a = (i / n) * Math.PI * 2 + Math.PI / n;
        const sa = Math.sin(a), ca = Math.cos(a);
        bPts.push(transformVec3(mat, brx * sa, 0, brz * ca));
        tPts.push(transformVec3(mat, trx * sa, h, trz * ca));
      }
      const bCenter = transformVec3(mat, 0, 0, 0);
      const tCenter = transformVec3(mat, 0, h, 0);
      for (let i = 0; i < n; i++) {
        const j = (i + 1) % n;
        this.pushQuad(bPts[i], bPts[j], tPts[j], tPts[i], rgb, metalness);
        this.pushTri(tCenter, tPts[i], tPts[j], rgb, metalness);
        this.pushTri(bCenter, bPts[j], bPts[i], rgb, metalness);
      }
    }

    addCone(mat, bw, bd, h, sides, rgb, metalness) {
      const n = Math.max(4, sides | 0);
      const bPts = [];
      const brx = bw * 0.5, brz = bd * 0.5;
      const offsetA = n === 4 ? Math.PI / 4 : Math.PI / n;
      for (let i = 0; i < n; i++) {
        const a = (i / n) * Math.PI * 2 + offsetA;
        bPts.push(transformVec3(mat, brx * Math.sin(a), 0, brz * Math.cos(a)));
      }
      const apex = transformVec3(mat, 0, h, 0);
      const bCenter = transformVec3(mat, 0, 0, 0);
      for (let i = 0; i < n; i++) {
        const j = (i + 1) % n;
        this.pushTri(bPts[i], bPts[j], apex, rgb, metalness);
        this.pushTri(bCenter, bPts[j], bPts[i], rgb, metalness);
      }
    }

    addEllipsoid(mat, rx, ry, rz, segments, rgb, metalness) {
      const segs = Math.max(4, Math.min(12, segments | 0));
      const rings = Math.max(3, Math.ceil(segs * 0.75));
      const ringPts = [];
      for (let r = 1; r < rings; r++) {
        const phi = (r / rings) * Math.PI;
        const sp = Math.sin(phi), cp = Math.cos(phi);
        const ring = [];
        for (let s = 0; s < segs; s++) {
          const th = (s / segs) * Math.PI * 2;
          ring.push(transformVec3(mat, rx * sp * Math.sin(th), ry * cp, rz * sp * Math.cos(th)));
        }
        ringPts.push(ring);
      }
      const north = transformVec3(mat, 0, ry, 0);
      const south = transformVec3(mat, 0, -ry, 0);
      const topRing = ringPts[0];
      for (let s = 0; s < segs; s++) {
        const ns = (s + 1) % segs;
        this.pushTri(north, topRing[s], topRing[ns], rgb, metalness);
      }
      for (let r = 0; r < ringPts.length - 1; r++) {
        const upper = ringPts[r];
        const lower = ringPts[r + 1];
        for (let s = 0; s < segs; s++) {
          const ns = (s + 1) % segs;
          this.pushQuad(lower[s], lower[ns], upper[ns], upper[s], rgb, metalness);
        }
      }
      const botRing = ringPts[ringPts.length - 1];
      for (let s = 0; s < segs; s++) {
        const ns = (s + 1) % segs;
        this.pushTri(south, botRing[ns], botRing[s], rgb, metalness);
      }
    }

    addChain(mat, segments, segLen, r0, r1, pitchDeg, yawDeg, sides, rgb, metalness) {
      const count = Math.max(1, segments | 0);
      const pRad = (pitchDeg || 0) * (Math.PI / 180);
      const yRad = (yawDeg || 0) * (Math.PI / 180);
      let curMat = mat;
      for (let i = 0; i < count; i++) {
        const t0 = i / count;
        const t1 = (i + 1) / count;
        const rad0 = r0 + (r1 - r0) * t0;
        const rad1 = Math.max(0.004, r0 + (r1 - r0) * t1);
        this.addFrustum(curMat, rad0 * 2, rad0 * 2, rad1 * 2, rad1 * 2, segLen, sides || 4, rgb, metalness);
        curMat = mat4Translate(curMat, 0, segLen, 0);
        if (yRad !== 0) curMat = mat4RotateY(curMat, yRad);
        if (pRad !== 0) curMat = mat4RotateX(curMat, pRad);
      }
    }
  }

  // --- Generic JSON Model Rig & KCD Armour Interpreter ---
  const DEG2RAD = Math.PI / 180;

  function applyLocalTransform(parentMat, offset, rotDeg, scaleVal = 1.0) {
    let m = parentMat;
    if (offset && (offset[0] !== 0 || offset[1] !== 0 || offset[2] !== 0)) {
      m = mat4Translate(m, offset[0], offset[1], offset[2]);
    }
    if (rotDeg) {
      if (rotDeg[1]) m = mat4RotateY(m, rotDeg[1] * DEG2RAD);
      if (rotDeg[0]) m = mat4RotateX(m, rotDeg[0] * DEG2RAD);
      if (rotDeg[2]) m = mat4RotateZ(m, rotDeg[2] * DEG2RAD);
    }
    if (scaleVal !== 1.0) {
      m = mat4Scale(m, scaleVal, scaleVal, scaleVal);
    }
    return m;
  }

  function applyOscillation(mat, osc, timeSec, phaseOffset = 0) {
    if (!osc || !osc.axis || !osc.amp || !osc.hz) return mat;
    const val = Math.sin(timeSec * Math.PI * 2 * osc.hz + (osc.phase || 0) + phaseOffset) * osc.amp;
    switch (osc.axis) {
      case "x": return mat4Translate(mat, val, 0, 0);
      case "y": return mat4Translate(mat, 0, val, 0);
      case "z": return mat4Translate(mat, 0, 0, val);
      case "rx": return mat4RotateX(mat, val * DEG2RAD);
      case "ry": return mat4RotateY(mat, val * DEG2RAD);
      case "rz": return mat4RotateZ(mat, val * DEG2RAD);
      case "scale_y": return mat4Scale(mat, 1.0, Math.max(0.1, 1.0 + val), 1.0);
      case "scale": {
        const s = Math.max(0.1, 1.0 + val);
        return mat4Scale(mat, s, s, s);
      }
      default: return mat;
    }
  }

  function resolveMaterialColorAndClass(matDef, overrideRgb, defaultClass, timeSec = 0, phaseOffset = 0) {
    const baseRgb = overrideRgb || (matDef && matDef.rgb) || [180, 180, 180];
    const metal = (matDef && matDef.metalness) || 0.0;
    const emissive = (matDef && matDef.emissive) || 0.0;
    if (emissive >= 0.5) {
      let mult = 1.0;
      const flick = (matDef && matDef.flicker) || 0.0;
      const hz = (matDef && matDef.pulse_hz) || 0.0;
      if (flick > 0 && hz > 0) {
        mult = 1.0 + Math.sin(timeSec * Math.PI * 2 * hz + phaseOffset) * flick;
      } else if (hz > 0) {
        mult = 0.88 + 0.12 * Math.sin(timeSec * Math.PI * 2 * hz + phaseOffset);
      }
      const rgb = [
        Math.min(255, Math.max(0, Math.round(baseRgb[0] * mult))),
        Math.min(255, Math.max(0, Math.round(baseRgb[1] * mult))),
        Math.min(255, Math.max(0, Math.round(baseRgb[2] * mult))),
      ];
      return { rgb, metal: 0.0, surfClass: SURF_EMISSIVE };
    }
    return { rgb: baseRgb, metal, surfClass: defaultClass };
  }

  function emitPartPrimitive(mb, pMat, part, rgb, metal) {
    if (part.kind === "frustum") {
      mb.addFrustum(pMat, part.bottom[0], part.bottom[1], part.top[0], part.top[1], part.height, part.sides || 4, rgb, metal);
    } else if (part.kind === "ellipsoid") {
      mb.addEllipsoid(pMat, part.radii[0], part.radii[1], part.radii[2], part.segments || 6, rgb, metal);
    } else if (part.kind === "cone") {
      mb.addCone(pMat, part.base[0], part.base[1], part.height, part.sides || 4, rgb, metal);
    } else if (part.kind === "chain") {
      mb.addChain(pMat, part.segments, part.seg_length, part.start_radius, part.end_radius, part.pitch_deg_per_seg || 0, part.yaw_deg_per_seg || 0, part.sides || 4, rgb, metal);
    }
  }

  function compileBlueprint(raw) {
    const mirroredOrigins = new Set();
    for (const b of (raw.bones || [])) {
      if (b.mirror_x && b.id.endsWith("_l")) mirroredOrigins.add(b.id);
    }
    const expandedBones = [];
    for (const b of (raw.bones || [])) {
      expandedBones.push({ ...b, mirror_x: false });
      if (b.mirror_x && b.id.endsWith("_l")) {
        const prefix = b.id.slice(0, -2);
        const mParent = (b.parent && mirroredOrigins.has(b.parent) && b.parent.endsWith("_l"))
          ? `${b.parent.slice(0, -2)}_r`
          : b.parent;
        const off = b.offset || [0, 0, 0];
        const rot = b.rot_deg || [0, 0, 0];
        const aOff = b.armour_offset || [0, 0, 0];
        const sOff = b.socket_offset || [0, 0, 0];
        const sRot = b.socket_rot_deg || [0, 0, 0];
        expandedBones.push({
          id: `${prefix}_r`,
          parent: mParent || null,
          offset: [-off[0], off[1], off[2]],
          rot_deg: [rot[0], -rot[1], -rot[2]],
          joint: b.joint || { type: "fixed" },
          mirror_x: false,
          armour_zone: b.armour_zone || null,
          armour_attach: b.armour_attach || "primary",
          armour_segment: b.armour_segment || null,
          armour_bounds: b.armour_bounds || null,
          armour_offset: [-aOff[0], aOff[1], aOff[2]],
          socket: b.mirror_socket || null,
          socket_offset: b.mirror_socket_offset || [-sOff[0], sOff[1], sOff[2]],
          socket_rot_deg: b.mirror_socket_rot_deg || [sRot[0], -sRot[1], -sRot[2]],
        });
      }
    }

    // Topological sort (parents before children)
    const boneById = new Map(expandedBones.map((b) => [b.id, b]));
    const visited = new Set();
    const sortedBones = [];
    const visit = (b) => {
      if (!b || visited.has(b.id)) return;
      if (b.parent && boneById.has(b.parent)) visit(boneById.get(b.parent));
      visited.add(b.id);
      sortedBones.push(b);
    };
    for (const b of expandedBones) visit(b);

    // Expand mirror_x parts
    const expandedParts = [];
    for (const p of (raw.parts || [])) {
      expandedParts.push({ ...p, mirror_x: false });
      if (p.mirror_x) {
        const off = p.offset || [0, 0, 0];
        const rot = p.rot_deg || [0, 0, 0];
        const targetBone = (p.bone.endsWith("_l") && mirroredOrigins.has(p.bone))
          ? `${p.bone.slice(0, -2)}_r`
          : p.bone;
        const mirrorOff = targetBone !== p.bone ? off : [-off[0], off[1], off[2]];
        const mirrorRot = [rot[0], -rot[1], -rot[2]];
        const copy = { ...p, bone: targetBone, offset: mirrorOff, rot_deg: mirrorRot, mirror_x: false };
        if (copy.kind === "chain" && typeof copy.yaw_deg_per_seg === "number") {
          copy.yaw_deg_per_seg = -copy.yaw_deg_per_seg;
        }
        expandedParts.push(copy);
      }
    }

    const compiled = {
      ...raw,
      sortedBones,
      boneById,
      expandedParts,
      idleHeight: 1.5,
      idleWidth: 1.0,
    };

    // Estimate idle bounding height/width for framing & HP bars
    const idlePose = (raw.poses && raw.poses.idle) || { bones: {} };
    const mats = evaluateBoneMatrices(
      compiled,
      { rootOffset: idlePose.root_offset || [0, 0, 0], bones: idlePose.bones || {} },
      mat4Identity()
    );
    let minY = 0, maxY = 0.4, maxR = 0.35;
    for (const b of sortedBones) {
      const m = mats.get(b.id);
      if (!m) continue;
      maxY = Math.max(maxY, m[13] + 0.35);
      minY = Math.min(minY, m[13]);
      maxR = Math.max(maxR, Math.abs(m[12]) + 0.25, Math.abs(m[14]) + 0.25);
    }
    compiled.idleHeight = Math.max(0.45, (maxY - minY) * (raw.scale || 1.0));
    compiled.idleWidth = Math.max(0.5, maxR * 2.0 * (raw.scale || 1.0));
    compiled.rigProfile = analyzeRig(compiled);
    return compiled;
  }

  function analyzeRig(bp) {
    const bones = bp.sortedBones || [];
    const byId = new Map();
    const children = new Map();
    for (const b of bones) {
      byId.set(b.id, b);
      children.set(b.id, []);
    }
    for (const b of bones) {
      if (b.parent && children.has(b.parent)) {
        children.get(b.parent).push(b);
      }
    }
    const rootBone = bones.find((b) => !b.parent) || bones[0];
    const ikChains = (bp.ik_chains || []).map((chain) => ({
      ...chain,
      rootBone: byId.get(chain.root),
      midBone: byId.get(chain.mid),
      tipBone: byId.get(chain.tip),
    })).filter((chain) => chain.rootBone && chain.midBone && chain.tipBone);
    const limbBones = new Set(ikChains.flatMap((chain) => [chain.root, chain.mid, chain.tip]));
    const spineChain = [];
    let spineNode = rootBone;
    while (spineNode) {
      spineChain.push(spineNode.id);
      const candidates = (children.get(spineNode.id) || []).filter((child) => !limbBones.has(child.id));
      if (candidates.length === 0) break;
      const descendantCount = (node) => {
        const pending = [...(children.get(node.id) || [])];
        let count = 0;
        while (pending.length) {
          const current = pending.pop();
          if (limbBones.has(current.id)) continue;
          count++;
          pending.push(...(children.get(current.id) || []));
        }
        return count;
      };
      spineNode = candidates.sort((a, b) => descendantCount(b) - descendantCount(a))[0];
    }

    const mainArmChain = ikChains.find((chain) => chain.socket_role === "MainHand") || null;
    const offArmChain = ikChains.find((chain) => chain.socket_role === "OffHand") || null;
    const legChains = ikChains.filter((chain) => chain.role === "leg");
    const mainHandBone = bones.find((bone) => bone.socket === "MainHand");
    const offHandBone = bones.find((bone) => bone.socket === "OffHand");

    return {
      rootBone: rootBone ? rootBone.id : null,
      spineChain,
      mainArmChain,
      offArmChain,
      ikChains,
      legChains,
      hasMainHand: Boolean(mainHandBone),
      hasOffHand: Boolean(offHandBone),
      legCount: legChains.length,
      isQuadruped: legChains.length === 4,
      isArachnid: legChains.length >= 6,
      isSerpentine: legChains.length === 0,
    };
  }

  function smoothstep(edge0, edge1, x) {
    const t = Math.max(0, Math.min(1, (x - edge0) / Math.max(1e-5, edge1 - edge0)));
    return t * t * (3 - 2 * t);
  }

  function blendPoses(bp, poseA, poseB, t, stanceOverride) {
    const roA = (poseA && poseA.root_offset) || [0, 0, 0];
    const roB = (poseB && poseB.root_offset) || [0, 0, 0];
    const rootOffset = [
      roA[0] + (roB[0] - roA[0]) * t,
      roA[1] + (roB[1] - roA[1]) * t,
      roA[2] + (roB[2] - roA[2]) * t,
    ];
    const bonesA = (poseA && poseA.bones) || {};
    const bonesB = (poseB && poseB.bones) || {};
    const stanceBones = (stanceOverride && stanceOverride.bones) || {};
    const blended = {};
    for (const b of bp.sortedBones) {
      const rA = bonesA[b.id] || stanceBones[b.id] || b.rot_deg || [0, 0, 0];
      const rB = bonesB[b.id] || stanceBones[b.id] || b.rot_deg || [0, 0, 0];
      blended[b.id] = [
        rA[0] + (rB[0] - rA[0]) * t,
        rA[1] + (rB[1] - rA[1]) * t,
        rA[2] + (rB[2] - rA[2]) * t,
      ];
    }
    return { rootOffset, bones: blended };
  }

  function clampJointRotation(bone, rotation) {
    const rest = bone.rot_deg || [0, 0, 0];
    const delta = rotation.map((value, index) => value - rest[index]);
    const joint = bone.joint || { type: "fixed" };
    if (joint.type === "hinge") {
      const axis = joint.axis || [1, 0, 0];
      const length = Math.hypot(axis[0], axis[1], axis[2]) || 1;
      const unit = axis.map((value) => value / length);
      const angle = Math.max(joint.min_deg, Math.min(joint.max_deg,
        delta[0] * unit[0] + delta[1] * unit[1] + delta[2] * unit[2]));
      return rest.map((value, index) => value + unit[index] * angle);
    }
    if (joint.type === "ball") {
      const bounds = [joint.swing_x || [-180, 180], joint.twist_y || [-180, 180], joint.swing_z || [-180, 180]];
      return rest.map((value, index) => value + Math.max(bounds[index][0], Math.min(bounds[index][1], delta[index])));
    }
    return rest.slice();
  }

  function buildBoneMatrices(bp, poseEval, baseRoot, timeSec = 0, phaseOffset = 0) {
    const mats = new Map();
    const poseBones = (poseEval && poseEval.bones) || {};
    for (const bone of bp.sortedBones) {
      const parentMat = bone.parent && mats.has(bone.parent) ? mats.get(bone.parent) : baseRoot;
      const rotation = clampJointRotation(bone, poseBones[bone.id] || bone.rot_deg || [0, 0, 0]);
      let matrix = applyLocalTransform(parentMat, bone.offset, rotation);
      if (bone.oscillate) matrix = applyOscillation(matrix, bone.oscillate, timeSec, phaseOffset);
      mats.set(bone.id, matrix);
    }
    return mats;
  }

  function vecLength(v) {
    return Math.hypot(v[0], v[1], v[2]);
  }

  function vecNormalize(v) {
    const length = vecLength(v);
    return length > 1e-8 ? v.map((value) => value / length) : [0, 1, 0];
  }

  function vecDot(a, b) {
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  }

  function inverseDirection(matrix, vector) {
    const axes = [
      [matrix[0], matrix[1], matrix[2]],
      [matrix[4], matrix[5], matrix[6]],
      [matrix[8], matrix[9], matrix[10]],
    ];
    return axes.map((axis) => {
      const length = vecLength(axis) || 1;
      return vecDot(vector, axis.map((value) => value / length));
    });
  }

  function inversePoint(matrix, point) {
    const scale = vecLength([matrix[0], matrix[1], matrix[2]]) || 1;
    return inverseDirection(matrix, [
      point[0] - matrix[12],
      point[1] - matrix[13],
      point[2] - matrix[14],
    ]).map((value) => value / scale);
  }

  function solveTwoBoneChain(bp, chain, target, poseEval, matrices, baseRoot, timeSec, phaseOffset) {
    const rootBone = bp.boneById.get(chain.root);
    const midBone = bp.boneById.get(chain.mid);
    const tipBone = bp.boneById.get(chain.tip);
    const rootMat = matrices.get(chain.root);
    const midMat = matrices.get(chain.mid);
    const tipMat = matrices.get(chain.tip);
    if (!rootBone || !midBone || !tipBone || !rootMat || !midMat || !tipMat) return;

    const rootPos = [rootMat[12], rootMat[13], rootMat[14]];
    const midPos = [midMat[12], midMat[13], midMat[14]];
    const tipPos = [tipMat[12], tipMat[13], tipMat[14]];
    const upper = midPos.map((value, index) => value - rootPos[index]);
    const lower = tipPos.map((value, index) => value - midPos[index]);
    const length1 = vecLength(upper);
    const length2 = vecLength(lower);
    if (length1 < 1e-5 || length2 < 1e-5) return;

    const targetWorld = transformVec3(baseRoot, target[0], target[1], target[2]);
    const toTarget = targetWorld.map((value, index) => value - rootPos[index]);
    const rawDistance = vecLength(toTarget);
    const distance = Math.max(Math.abs(length1 - length2) + 1e-4,
      Math.min(length1 + length2 - 1e-4, rawDistance));
    const worldDirection = vecNormalize(toTarget);
    const parentMat = rootBone.parent ? matrices.get(rootBone.parent) : baseRoot;
    const targetDirection = vecNormalize(inverseDirection(parentMat, worldDirection));
    const currentDirection = vecNormalize(inverseDirection(parentMat, upper));

    const hinge = midBone.joint || { type: "fixed" };
    const minAngle = hinge.type === "hinge" ? hinge.min_deg : 0;
    const maxAngle = hinge.type === "hinge" ? hinge.max_deg : 0;
    const flexSign = minAngle <= 0 && maxAngle >= 0
      ? (Math.abs(minAngle) >= Math.abs(maxAngle) ? -1 : 1)
      : (minAngle < 0 ? -1 : 1);
    const cosine = Math.max(-1, Math.min(1,
      (length1 * length1 + length2 * length2 - distance * distance) / (2 * length1 * length2)));
    const interiorDeg = Math.acos(cosine) / DEG2RAD;
    let desiredFlex = flexSign * (180 - interiorDeg);
    if (hinge.type === "hinge" && minAngle < 0 && maxAngle > 0) {
      const axis = hinge.axis || [1, 0, 0];
      const axisEnd = transformVec3(midMat, ...axis);
      const axisWorld = axisEnd.map((value, i) => value - midPos[i]);
      const cross = [
        upper[1] * lower[2] - upper[2] * lower[1],
        upper[2] * lower[0] - upper[0] * lower[2],
        upper[0] * lower[1] - upper[1] * lower[0],
      ];
      const signedBend = vecDot(cross, axisWorld);
      const currentBend = Math.acos(Math.max(-1, Math.min(1,
        vecDot(upper, lower) / (length1 * length2)))) / DEG2RAD;
      if (Math.abs(signedBend) > 1e-6 && currentBend > 5) {
        desiredFlex = Math.sign(signedBend) * (180 - interiorDeg - currentBend);
      }
    } else if (hinge.type === "hinge") {
      // One-sided hinge: the mid rotation accumulates, so only add the flex still missing beyond the rest bend.
      const currentBend = Math.acos(Math.max(-1, Math.min(1,
        vecDot(upper, lower) / (length1 * length2)))) / DEG2RAD;
      desiredFlex = flexSign * (180 - interiorDeg - currentBend);
    }
    desiredFlex = Math.max(minAngle, Math.min(maxAngle, desiredFlex));

    const shoulderCos = Math.max(-1, Math.min(1,
      (length1 * length1 + distance * distance - length2 * length2) / (2 * length1 * distance)));
    const shoulderSin = Math.sqrt(Math.max(0, 1 - shoulderCos * shoulderCos));
    const poleHint = chain.pole_hint || [0, 0, 1];
    const poleWorldOrigin = transformVec3(baseRoot, 0, 0, 0);
    const poleWorldTip = transformVec3(baseRoot, poleHint[0], poleHint[1], poleHint[2]);
    let pole = inverseDirection(parentMat, poleWorldTip.map((value, index) => value - poleWorldOrigin[index]));
    const poleAlongTarget = vecDot(pole, targetDirection);
    pole = pole.map((value, index) => value - targetDirection[index] * poleAlongTarget);
    if (vecLength(pole) < 1e-5) {
      const fallback = Math.abs(targetDirection[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0];
      const projection = vecDot(fallback, targetDirection);
      pole = fallback.map((value, index) => value - targetDirection[index] * projection);
    }
    pole = vecNormalize(pole);
    const desiredDirection = vecNormalize(targetDirection.map((value, index) =>
      value * shoulderCos + pole[index] * shoulderSin));
    const directionAngles = (v) => {
      const ySign = currentDirection[1] < 0 ? -1 : 1;
      return ySign < 0
        ? [Math.atan2(-v[2], -v[1]) / DEG2RAD, Math.atan2(v[0], -v[1]) / DEG2RAD]
        : [Math.atan2(v[2], v[1]) / DEG2RAD, Math.atan2(-v[0], v[1]) / DEG2RAD];
    };
    const currentAngles = directionAngles(currentDirection);
    const desiredAngles = directionAngles(desiredDirection);
    const rootRotation = (poseEval.bones[chain.root] || rootBone.rot_deg || [0, 0, 0]).slice();
    rootRotation[0] += desiredAngles[0] - currentAngles[0];
    rootRotation[2] += desiredAngles[1] - currentAngles[1];
    poseEval.bones[chain.root] = clampJointRotation(rootBone, rootRotation);

    const axis = hinge.axis || [1, 0, 0];
    const axisLength = vecLength(axis) || 1;
    poseEval.bones[chain.mid] = clampJointRotation(midBone,
      (poseEval.bones[chain.mid] || midBone.rot_deg || [0, 0, 0]).map((value, index) =>
        value + axis[index] / axisLength * desiredFlex));

    // Refine against the actual FK chain, including rest rotations and joint limits.
    const tipOffset = tipBone.socket_offset || [0, 0, 0];
    const tipPosition = () => {
      const root = applyLocalTransform(parentMat, rootBone.offset, poseEval.bones[chain.root]);
      const mid = applyLocalTransform(root, midBone.offset, poseEval.bones[chain.mid]);
      const tip = applyLocalTransform(mid, tipBone.offset, poseEval.bones[chain.tip] || tipBone.rot_deg);
      return transformVec3(tip, ...tipOffset);
    };
    const error = () => {
      const point = tipPosition();
      return point.reduce((sum, value, i) => sum + (value - targetWorld[i]) ** 2, 0);
    };
    const refine = () => {
      let best = error();
      for (const step of [24, 12, 6, 3, 1.5, 0.75]) {
        for (let pass = 0; pass < 5; pass++) {
          const previousBest = best;
          for (const [bone, id, index] of [
            [rootBone, chain.root, 0], [rootBone, chain.root, 1], [rootBone, chain.root, 2],
            [midBone, chain.mid, null],
          ]) {
            const original = poseEval.bones[id].slice();
            let selected = original;
            for (const sign of [-1, 1]) {
              const candidate = original.slice();
              if (index === null) {
                for (let i = 0; i < 3; i++) candidate[i] += sign * step * axis[i] / axisLength;
              } else {
                candidate[index] += sign * step;
              }
              poseEval.bones[id] = clampJointRotation(bone, candidate);
              const score = error();
              if (score < best) {
                best = score;
                selected = poseEval.bones[id];
              }
            }
            poseEval.bones[id] = selected;
          }
          if (previousBest - best < 1e-10 || best < 1e-8) break;
        }
      }
      return best;
    };
    let best = refine();
    let bestRoot = poseEval.bones[chain.root].slice();
    let bestMid = poseEval.bones[chain.mid].slice();
    if ((chain.role === "leg" || chain.socket_role === "OffHand")
        && best > ((length1 + length2) * 0.08) ** 2) {
      const rest = rootBone.rot_deg || [0, 0, 0];
      for (const offset of [[-60, 0, 0], [60, 0, 0], [0, -60, 0], [0, 60, 0], [0, 0, -60], [0, 0, 60]]) {
        poseEval.bones[chain.root] = clampJointRotation(rootBone, rest.map((value, i) => value + offset[i]));
        poseEval.bones[chain.mid] = bestMid.slice();
        const score = refine();
        if (score < best) {
          best = score;
          bestRoot = poseEval.bones[chain.root].slice();
          bestMid = poseEval.bones[chain.mid].slice();
        }
        if (best < 1e-8) break;
      }
    }
    poseEval.bones[chain.root] = bestRoot;
    poseEval.bones[chain.mid] = bestMid;
  }

  function alignTipToGround(bp, chain, pose, matrices) {
    const tip = bp.boneById.get(chain.tip);
    const parent = tip && matrices.get(tip.parent);
    if (!tip || !parent || !tip.joint || tip.joint.type === "fixed") return;
    if (tip.joint.type === "ball") {
      let rotation = clampJointRotation(tip, pose.bones[chain.tip] || tip.rot_deg || [0, 0, 0]);
      const score = (candidate) => {
        const matrix = applyLocalTransform(parent, tip.offset, candidate);
        return matrix[5] / (Math.hypot(matrix[4], matrix[5], matrix[6]) || 1);
      };
      let best = score(rotation);
      for (const step of [45, 22.5, 11.25, 5.625, 2.8125, 1.40625]) {
        for (const index of [0, 2]) {
          for (const sign of [-1, 1]) {
            const candidate = rotation.slice();
            candidate[index] += sign * step;
            const limited = clampJointRotation(tip, candidate);
            const value = score(limited);
            if (value > best) {
              rotation = limited;
              best = value;
            }
          }
        }
      }
      pose.bones[chain.tip] = rotation;
      return;
    }
    if (tip.joint.type !== "hinge") return;
    const axis = vecNormalize(tip.joint.axis || [1, 0, 0]);
    const rest = tip.rot_deg || [0, 0, 0];
    let bestAngle = 0;
    let bestScore = -Infinity;
    const scoreAngle = (angle) => {
      const rotation = rest.map((value, i) => value + axis[i] * angle);
      const matrix = applyLocalTransform(parent, tip.offset, rotation);
      return matrix[5] / (Math.hypot(matrix[4], matrix[5], matrix[6]) || 1);
    };
    const min = tip.joint.min_deg;
    const max = tip.joint.max_deg;
    for (let i = 0; i <= 24; i++) {
      const angle = min + (max - min) * i / 24;
      const score = scoreAngle(angle);
      if (score > bestScore) {
        bestScore = score;
        bestAngle = angle;
      }
    }
    let step = (max - min) / 24;
    for (let i = 0; i < 8; i++) {
      step *= 0.5;
      for (const angle of [Math.max(min, bestAngle - step), Math.min(max, bestAngle + step)]) {
        const score = scoreAngle(angle);
        if (score > bestScore) {
          bestScore = score;
          bestAngle = angle;
        }
      }
    }
    pose.bones[chain.tip] = clampJointRotation(tip, rest.map((value, i) => value + axis[i] * bestAngle));
  }

  // --- Declarative Weapon attack_style Profiles ---
  // Keys over attack progress u (F3 contact = 0.42). `hand`: mount-hand IK offset from its guard target in
  // units of the rig's arm length (x mirrored toward the mount-hand side). `aim`: desired grip->tip direction
  // in model space (x mirrored toward the mount-hand side). `torso`: [pitch, coil] degrees (positive coil turns
  // the main-hand shoulder back). `lunge`/`step`: root and lead-foot travel in arm lengths. `draw`: bow draw 0..1.
  const ATTACK_STYLE_PROFILES = {
    slash_1h: [
      { t: 0.00, hand: [0, 0, 0], aim: [-0.15, 0.80, 0.58], torso: [0, 0] },
      { t: 0.16, hand: [0.30, 0.75, -0.30], aim: [0.45, 0.70, -0.55], torso: [-6, 22], lunge: -0.05 },
      { t: 0.28, hand: [0.32, 0.82, -0.26], aim: [0.55, 0.62, -0.55], torso: [-8, 28], lunge: -0.06 },
      { t: 0.42, hand: [-0.25, 0.42, 0.80], aim: [-0.40, 0.08, 0.91], torso: [10, -24], lunge: 0.22, step: 0.35 },
      { t: 0.54, hand: [-0.55, 0.25, 0.55], aim: [-0.80, -0.05, 0.60], torso: [12, -30], lunge: 0.22, step: 0.35 },
      { t: 0.70, hand: [-0.50, 0.10, 0.35], aim: [-0.75, -0.30, 0.45], torso: [8, -22], lunge: 0.15, step: 0.30 },
      { t: 0.85, hand: [-0.15, 0.05, 0.12], aim: [-0.30, 0.60, 0.50], torso: [3, -6], lunge: 0.05, step: 0.10 },
      { t: 1.00, hand: [0, 0, 0], aim: [-0.15, 0.80, 0.58], torso: [0, 0] },
    ],
    thrust_1h: [
      { t: 0.00, hand: [0, 0, 0], aim: [0, 0.35, 0.94], torso: [0, 0] },
      { t: 0.16, hand: [0.15, 0.12, -0.35], aim: [0.05, 0.15, 0.99], torso: [-4, 18], lunge: -0.06 },
      { t: 0.30, hand: [0.18, 0.15, -0.40], aim: [0.05, 0.15, 0.99], torso: [-5, 22], lunge: -0.06 },
      { t: 0.42, hand: [-0.05, 0.38, 0.85], aim: [-0.05, 0.02, 1.0], torso: [12, -22], lunge: 0.30, step: 0.45 },
      { t: 0.54, hand: [-0.03, 0.36, 0.80], aim: [-0.05, 0.02, 1.0], torso: [10, -18], lunge: 0.28, step: 0.45 },
      { t: 0.70, hand: [0, 0.12, 0.25], aim: [0, 0.20, 0.98], torso: [4, -6], lunge: 0.10, step: 0.20 },
      { t: 1.00, hand: [0, 0, 0], aim: [0, 0.35, 0.94], torso: [0, 0] },
    ],
    bludgeon_1h: [
      { t: 0.00, hand: [0, 0, 0], aim: [-0.10, 0.85, 0.50], torso: [0, 0] },
      { t: 0.16, hand: [0.15, 0.95, -0.25], aim: [0.15, 0.55, -0.82], torso: [-12, 14], lunge: -0.05 },
      { t: 0.30, hand: [0.18, 1.05, -0.30], aim: [0.15, 0.40, -0.90], torso: [-14, 16], lunge: -0.05 },
      { t: 0.42, hand: [-0.05, 0.35, 0.75], aim: [-0.08, -0.22, 0.97], torso: [16, -14], lunge: 0.25, step: 0.35 },
      { t: 0.54, hand: [-0.05, 0.10, 0.62], aim: [-0.05, -0.55, 0.83], torso: [18, -12], lunge: 0.25, step: 0.35 },
      { t: 0.70, hand: [-0.02, 0.02, 0.40], aim: [0, -0.60, 0.80], torso: [12, -6], lunge: 0.16, step: 0.30 },
      { t: 0.85, hand: [0, 0, 0.12], aim: [-0.05, 0.40, 0.90], torso: [4, -2], lunge: 0.05 },
      { t: 1.00, hand: [0, 0, 0], aim: [-0.10, 0.85, 0.50], torso: [0, 0] },
    ],
    slash_2h: [
      { t: 0.00, hand: [0, 0, 0], aim: [-0.25, 0.75, 0.62], torso: [0, 0] },
      { t: 0.16, hand: [0.45, 0.35, -0.15], aim: [0.75, 0.45, -0.48], torso: [-4, 30], lunge: -0.05 },
      { t: 0.30, hand: [0.50, 0.40, -0.18], aim: [0.80, 0.45, -0.40], torso: [-6, 36], lunge: -0.05 },
      { t: 0.42, hand: [-0.05, 0.35, 0.72], aim: [-0.30, 0.05, 0.95], torso: [10, -26], lunge: 0.25, step: 0.40 },
      { t: 0.54, hand: [-0.35, 0.25, 0.55], aim: [-0.75, -0.05, 0.65], torso: [12, -34], lunge: 0.25, step: 0.40 },
      { t: 0.70, hand: [-0.40, 0.05, 0.35], aim: [-0.85, -0.25, 0.45], torso: [8, -30], lunge: 0.18, step: 0.30 },
      { t: 0.85, hand: [-0.15, 0, 0.10], aim: [-0.40, 0.50, 0.60], torso: [3, -10], lunge: 0.05 },
      { t: 1.00, hand: [0, 0, 0], aim: [-0.25, 0.75, 0.62], torso: [0, 0] },
    ],
    thrust_2h: [
      { t: 0.00, hand: [0.05, 0, 0], aim: [-0.22, 0.10, 0.97], torso: [0, 8] },
      { t: 0.16, hand: [0.20, -0.08, -0.30], aim: [-0.15, 0.08, 0.98], torso: [-3, 20], lunge: -0.06 },
      { t: 0.30, hand: [0.22, -0.08, -0.34], aim: [-0.12, 0.06, 0.99], torso: [-4, 22], lunge: -0.06 },
      { t: 0.42, hand: [0, 0.25, 0.75], aim: [-0.04, 0, 1.0], torso: [10, -12], lunge: 0.35, step: 0.50 },
      { t: 0.54, hand: [0, 0.24, 0.70], aim: [-0.04, 0, 1.0], torso: [9, -10], lunge: 0.33, step: 0.50 },
      { t: 0.70, hand: [0.05, 0.05, 0.25], aim: [-0.15, 0.06, 0.98], torso: [4, 2], lunge: 0.12, step: 0.20 },
      { t: 1.00, hand: [0.05, 0, 0], aim: [-0.22, 0.10, 0.97], torso: [0, 8] },
    ],
    bludgeon_2h: [
      { t: 0.00, hand: [0, 0, 0], aim: [-0.20, 0.85, 0.45], torso: [0, 0] },
      { t: 0.16, hand: [0.10, 1.00, -0.20], aim: [0.05, 0.45, -0.89], torso: [-14, 10], lunge: -0.05 },
      { t: 0.30, hand: [0.10, 1.10, -0.25], aim: [0.05, 0.30, -0.95], torso: [-16, 12], lunge: -0.05 },
      { t: 0.42, hand: [0, 0.40, 0.70], aim: [-0.05, -0.30, 0.95], torso: [20, -8], lunge: 0.25, step: 0.40 },
      { t: 0.54, hand: [0, 0.12, 0.60], aim: [0, -0.60, 0.80], torso: [24, -6], lunge: 0.25, step: 0.40 },
      { t: 0.70, hand: [0, 0, 0.40], aim: [0, -0.70, 0.70], torso: [16, -4], lunge: 0.18, step: 0.30 },
      { t: 0.85, hand: [0, 0, 0.12], aim: [-0.10, 0.40, 0.90], torso: [6, 0], lunge: 0.05 },
      { t: 1.00, hand: [0, 0, 0], aim: [-0.20, 0.85, 0.45], torso: [0, 0] },
    ],
    bow_2h: [
      { t: 0.00, hand: [0, 0.10, 0.20], aim: [0.10, -0.30, 0.95], up: [0, 1, 0], torso: [0, 10], draw: 0.0 },
      { t: 0.16, hand: [-0.05, 0.45, 0.55], aim: [0, 0.05, 1.0], up: [0.2, 1, 0], torso: [0, 30], draw: 0.35 },
      { t: 0.30, hand: [-0.10, 0.50, 0.70], aim: [0, 0.02, 1.0], up: [0.2, 1, 0], torso: [0, 40], draw: 0.85 },
      { t: 0.42, hand: [-0.10, 0.50, 0.70], aim: [0, 0.02, 1.0], up: [0.2, 1, 0], torso: [2, 42], draw: 1.0 },
      { t: 0.50, hand: [-0.10, 0.52, 0.74], aim: [0, 0.04, 1.0], up: [0.2, 1, 0], torso: [2, 40], draw: 0.15 },
      { t: 0.70, hand: [-0.08, 0.45, 0.65], aim: [0, 0.02, 1.0], up: [0.2, 1, 0], torso: [1, 30], draw: 0.10 },
      { t: 0.85, hand: [0, 0.25, 0.40], aim: [0.05, -0.15, 0.98], up: [0.1, 1, 0], torso: [0, 16], draw: 0.05 },
      { t: 1.00, hand: [0, 0.10, 0.20], aim: [0.10, -0.30, 0.95], up: [0, 1, 0], torso: [0, 10], draw: 0.0 },
    ],
  };

  function sampleAttackStyle(style, u) {
    const keys = ATTACK_STYLE_PROFILES[style];
    if (!keys) return null;
    const t = Math.max(0, Math.min(1, u || 0));
    let i = 0;
    while (i < keys.length - 2 && t > keys[i + 1].t) i++;
    const a = keys[i];
    const b = keys[i + 1];
    const k = smoothstep(a.t, b.t, t);
    const mix = (x, y) => (x ?? 0) + ((y ?? 0) - (x ?? 0)) * k;
    const mixVec = (x, y) => (x || y) ? [0, 1, 2].map((j) => mix((x || y)[j], (y || x)[j])) : null;
    return {
      hand: mixVec(a.hand, b.hand),
      aim: vecNormalize(mixVec(a.aim, b.aim)),
      up: mixVec(a.up, b.up),
      torso: [mix(a.torso && a.torso[0], b.torso && b.torso[0]), mix(a.torso && a.torso[1], b.torso && b.torso[1])],
      lunge: mix(a.lunge, b.lunge),
      step: mix(a.step, b.step),
      draw: mix(a.draw, b.draw),
    };
  }

  function unitOf(bp, chain) {
    return chain ? chainLength(bp, chain) : (bp.idleHeight || 1) * 0.3;
  }

  function chainLength(bp, chain) {
    const mid = bp.boneById.get(chain.mid);
    const tip = bp.boneById.get(chain.tip);
    return (mid ? vecLength(mid.offset || [0, 0, 0]) : 0) + (tip ? vecLength(tip.offset || [0, 0, 0]) : 0);
  }

  // Nearest rotatable ancestor of a chain root (the torso/spine that twists a strike).
  function strikeSpineBone(bp, chain) {
    let bone = chain && bp.boneById.get(chain.root);
    bone = bone && bone.parent ? bp.boneById.get(bone.parent) : null;
    while (bone) {
      if (bone.joint && bone.joint.type && bone.joint.type !== "fixed") return bone.id;
      bone = bone.parent ? bp.boneById.get(bone.parent) : null;
    }
    return null;
  }

  function evaluateProceduralPose(bp, animType, u, opts = {}) {
    const idlePose = (bp.poses && bp.poses.idle) || { bones: {} };
    let basePose = idlePose;
    if (animType === "idle" && opts.poseName && bp.poses && bp.poses[opts.poseName]) {
      basePose = bp.poses[opts.poseName];
    } else if (animType === "dead" || animType === "stagger") {
      const targetPose = (bp.poses && bp.poses[animType]) || idlePose;
      const blend = animType === "dead" ? smoothstep(0, 0.55, u) : smoothstep(0, 0.28, u);
      const blended = blendPoses(bp, idlePose, targetPose, animType === "stagger" && u > 0.28
        ? 1 - smoothstep(0.28, 1, u)
        : blend, null);
      basePose = { root_offset: blended.rootOffset, bones: blended.bones };
    }
    const stanceName = opts.stancePose || "balanced";
    const stanceOverride = (bp.pose_overrides && bp.pose_overrides[stanceName]) || null;
    const rig = bp.rigProfile || analyzeRig(bp);
    const t = Math.max(0, Math.min(1, u || 0));
    const pose = blendPoses(bp, basePose, basePose, 0, stanceOverride);
    const initialRootY = pose.rootOffset[1];
    const initialRootZ = pose.rootOffset[2];
    pose.ikTargets = {};
    pose.twoHanded = Boolean(opts.twoHanded);
    const baseRoot = mat4Translate(mat4Identity(), ...pose.rootOffset);
    const matrices = buildBoneMatrices(bp, pose, baseRoot, opts.timeSec || 0, 0);
    const position = (id) => {
      const matrix = matrices.get(id);
      return matrix ? inversePoint(baseRoot, [matrix[12], matrix[13], matrix[14]]) : [0, 0, 0];
    };

    const mountRole = opts.mountSocket || "MainHand";
    const mountChain = rig.ikChains.find((chain) => chain.socket_role === mountRole) || null;
    const styleSample = opts.attackStyle && mountChain && ATTACK_STYLE_PROFILES[opts.attackStyle]
      ? sampleAttackStyle(opts.attackStyle, animType === "attack" ? t : 0)
      : null;
    const unit = mountChain ? chainLength(bp, mountChain)
      : (rig.legChains[0] ? chainLength(bp, rig.legChains[0]) : (bp.idleHeight || 1) * 0.3);
    const mainChain = rig.mainArmChain;
    const mainLat = mainChain ? Math.sign(position(mainChain.root)[0]) || 1 : 1;
    const mountLat = mountChain ? Math.sign(position(mountChain.root)[0]) || 1 : 1;
    // Pitch melee strikes toward the victim's body height (model space) so low or tall targets are met.
    let strikePitch = 0;
    if (styleSample && animType === "attack" && opts.strikeTarget && !(styleSample.draw > 0)) {
      const shoulder = position(mountChain.root);
      const shoulderY = shoulder[1] + initialRootY;
      const reach = Math.max(unitOf(bp, mountChain) * 0.9 + (opts.strikeTarget.weaponLength || 0) * 0.95,
        opts.strikeTarget.distance || 0);
      const angle = Math.atan2((opts.strikeTarget.height || shoulderY) - shoulderY, reach);
      const contact = sampleAttackStyle(opts.attackStyle, 0.42);
      const naturalPitch = Math.min(0, Math.atan2(contact.aim[1], Math.hypot(contact.aim[0], contact.aim[2])));
      const weight = smoothstep(0.08, 0.38, t) * (1 - smoothstep(0.62, 0.95, t));
      strikePitch = Math.max(-1.0, Math.min(0.35, Math.min(0, angle - naturalPitch) + Math.max(0, angle))) * weight;
    }
    const pitchAboutShoulder = (vec, origin) => {
      if (!strikePitch) return vec;
      const c = Math.cos(-strikePitch);
      const sn = Math.sin(-strikePitch);
      const y = vec[1] - origin[1];
      const z = vec[2] - origin[2];
      return [vec[0], origin[1] + y * c - z * sn, origin[2] + y * sn + z * c];
    };

    for (const chain of rig.ikChains) {
      const target = position(chain.tip);
      if (chain.role === "leg" && (animType === "idle" || animType === "walk")
          && (chain.tipBone.joint || { type: "fixed" }).type === "fixed") {
        target[1] = -initialRootY;
      }
      const phase = ((t + (chain.phase || 0)) % 1) * Math.PI * 2;
      if (chain.role === "leg" && animType === "walk") {
        const swing = Math.sin(phase);
        const root = position(chain.root);
        const mid = position(chain.mid);
        const length = vecLength(mid.map((value, i) => value - root[i]))
          + vecLength(target.map((value, i) => value - mid[i]));
        target[1] += Math.max(0, swing) ** 2 * length * 0.075 * (chain.lift_scale ?? 1);
        target[2] += swing * (swing > 0 ? 0.45 : 1.2) * length * 0.30 * (chain.stride_scale ?? 1);
      } else if (chain.role === "arm") {
        target[0] += chain.side === "left" ? 0.025 : chain.side === "right" ? -0.025 : 0;
        target[1] += 0.10;
        target[2] += 0.16;
        const otherChain = chain.socket_role === "MainHand" ? rig.offArmChain : rig.mainArmChain;
        if (opts.twoHanded && chain === mountChain && otherChain) {
          const mountShoulder = position(chain.root);
          const otherShoulder = position(otherChain.root);
          target[0] += (otherShoulder[0] - mountShoulder[0]) * 0.45;
        }
        if (animType === "walk" && chain !== mountChain && !(opts.twoHanded && chain === otherChain)) {
          target[2] += Math.sin(phase) * 0.06 * (chain.stride_scale || 1);
        }
        if (chain === mountChain && styleSample) {
          target[0] += styleSample.hand[0] * unit * mountLat;
          target[1] += styleSample.hand[1] * unit;
          target[2] += styleSample.hand[2] * unit;
          const pitched = pitchAboutShoulder(target, position(chain.root));
          target[1] = pitched[1];
          target[2] = pitched[2];
        } else if (chain.socket_role === "MainHand" && animType === "attack") {
          if (t < 0.30) {
            const progress = smoothstep(0, 0.30, t);
            target[1] += 0.38 * progress;
            target[2] -= 0.28 * progress;
          } else if (t < 0.52) {
            const progress = smoothstep(0.30, 0.52, t);
            target[1] += 0.38 * (1 - progress) - 0.12 * progress;
            target[2] += -0.28 * (1 - progress) + 0.48 * progress;
          } else if (t < 0.80) {
            const progress = smoothstep(0.52, 0.80, t);
            target[0] += (chain.side === "right" ? 1 : -1) * 0.24 * progress;
            target[1] -= 0.12 * (1 - progress) + 0.08 * progress;
            target[2] += 0.48 * (1 - progress) + 0.18 * progress;
          } else {
            const progress = smoothstep(0.80, 1, t);
            target[0] += (chain.side === "right" ? 1 : -1) * 0.24 * (1 - progress);
            target[1] -= 0.08 * (1 - progress);
            target[2] += 0.18 * (1 - progress);
          }
        }
      }
      pose.ikTargets[chain.id] = target;
    }

    if (styleSample) {
      pose.weaponAim = pitchAboutShoulder([styleSample.aim[0] * mountLat, styleSample.aim[1], styleSample.aim[2]], [0, 0, 0]);
      pose.weaponUp = styleSample.up ? [styleSample.up[0] * mountLat, styleSample.up[1], styleSample.up[2]] : null;
      pose.drawAmount = Math.max(0, Math.min(1, styleSample.draw));
    }

    const bodyBone = rig.spineChain[1] || rig.rootBone;
    if (animType === "walk") {
      pose.rootOffset[1] += Math.abs(Math.sin(t * Math.PI * 2)) * (rig.legCount >= 4 ? 0.025 : 0.04);
      let drop = 0;
      for (const chain of rig.legChains) {
        const swing = Math.sin(((t + (chain.phase || 0)) % 1) * Math.PI * 2);
        if (swing > 0) continue;
        const hip = position(chain.root);
        const knee = position(chain.mid);
        const foot = position(chain.tip);
        const target = pose.ikTargets[chain.id];
        const length = vecLength(knee.map((value, i) => value - hip[i]))
          + vecLength(foot.map((value, i) => value - knee[i]));
        const horizontal = Math.hypot(target[0] - hip[0], target[2] - hip[2]);
        const vertical = Math.sqrt(Math.max(0, length * length * 0.99 - horizontal * horizontal));
        drop = Math.max(drop, hip[1] + pose.rootOffset[1] - target[1] - initialRootY - vertical);
      }
      pose.rootOffset[1] -= drop;
      if (bodyBone && pose.bones[bodyBone]) pose.bones[bodyBone][0] += Math.sin(t * Math.PI * 2) * 3.0;
    } else if (animType === "attack" && styleSample) {
      const spine = strikeSpineBone(bp, mountChain) || bodyBone;
      if (spine && pose.bones[spine]) {
        pose.bones[spine][0] += styleSample.torso[0] - (strikePitch / DEG2RAD) * 0.35;
        pose.bones[spine][1] += styleSample.torso[1] * mainLat;
      }
      pose.rootOffset[2] += styleSample.lunge * unit;
      pose.rootOffset[1] -= Math.abs(styleSample.lunge) * unit * 0.18;
      const leadSide = rig.offArmChain ? rig.offArmChain.side : null;
      const leadLeg = rig.legChains.find((chain) => leadSide && chain.side === leadSide) || null;
      for (const chain of rig.legChains) {
        const target = pose.ikTargets[chain.id];
        target[1] -= pose.rootOffset[1] - initialRootY;
        target[2] -= pose.rootOffset[2] - initialRootZ;
        if (chain === leadLeg) {
          target[2] += styleSample.step * unit;
          target[1] += Math.sin(Math.PI * Math.max(0, Math.min(1, t / 0.42))) * styleSample.step * unit * 0.25
            * (t < 0.42 ? 1 : 0);
        }
      }
    } else if (animType === "attack" && bodyBone && pose.bones[bodyBone]) {
      const wind = 1 - smoothstep(0, 0.42, t);
      const strike = smoothstep(0.22, 0.42, t) * (1 - smoothstep(0.58, 0.82, t));
      pose.bones[bodyBone][0] += -10 * wind + 8 * strike;
      pose.rootOffset[2] += 0.10 * strike;
    } else if ((!animType || animType === "idle") && bodyBone && pose.bones[bodyBone]) {
      pose.bones[bodyBone][0] += Math.sin(t * Math.PI * 2) * 1.2;
    }
    if (styleSample && animType !== "attack") {
      const spine = strikeSpineBone(bp, mountChain);
      if (spine && pose.bones[spine]) pose.bones[spine][1] += styleSample.torso[1] * mainLat;
    }
    if (animType === "walk") {
      for (const chain of rig.legChains) {
        pose.ikTargets[chain.id][1] -= pose.rootOffset[1] - initialRootY;
      }
    }
    return pose;
  }

  function evaluateBoneMatrices(bp, poseEval, rootMat, timeSec = 0, phaseOffset = 0, out = null) {
    const rootOffset = (poseEval && poseEval.rootOffset) || [0, 0, 0];
    const workingPose = poseEval ? { ...poseEval, bones: { ...poseEval.bones } } : null;
    let baseRoot = rootMat;
    if (rootOffset[0] || rootOffset[1] || rootOffset[2]) {
      baseRoot = mat4Translate(baseRoot, rootOffset[0], rootOffset[1], rootOffset[2]);
    }
    let matrices = buildBoneMatrices(bp, workingPose, baseRoot, timeSec, phaseOffset);
    for (const chain of (bp.ik_chains || [])) {
      const target = workingPose && workingPose.ikTargets && workingPose.ikTargets[chain.id];
      if (!target) continue;
      solveTwoBoneChain(bp, chain, target, workingPose, matrices, baseRoot, timeSec, phaseOffset);
      matrices = buildBoneMatrices(bp, workingPose, baseRoot, timeSec, phaseOffset);
      if (chain.align_tip_to_ground ?? chain.role === "leg") {
        alignTipToGround(bp, chain, workingPose, matrices);
        matrices = buildBoneMatrices(bp, workingPose, baseRoot, timeSec, phaseOffset);
      }
    }
    if (out) {
      out.pose = workingPose;
      out.baseRoot = baseRoot;
    }
    return matrices;
  }

  // --- Held-Weapon Solve: wrist aim, grip pivot, secondary grip / bow draw ---
  function weaponAxes(weapon) {
    const grip = weapon.grip_anchor || [0, 0, 0];
    const tip = weapon.tip_anchor || [grip[0], grip[1] + 1, grip[2]];
    return { grip, tip, axis: vecNormalize(tip.map((value, i) => value - grip[i])) };
  }

  function secondaryGripAnchor(weapon, draw) {
    const anchor = weapon.offhand_grip_anchor;
    const string = weapon.bowstring;
    if (!anchor || !string || !draw) return anchor;
    const { axis } = weaponAxes(weapon);
    return anchor.map((value, i) => value - axis[i] * string.max_draw * draw);
  }

  function matrixDirection(matrix, v) {
    return vecNormalize([
      matrix[0] * v[0] + matrix[4] * v[1] + matrix[8] * v[2],
      matrix[1] * v[0] + matrix[5] * v[1] + matrix[9] * v[2],
      matrix[2] * v[0] + matrix[6] * v[1] + matrix[10] * v[2],
    ]);
  }

  function vecCross(a, b) {
    return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  }

  function rotateVec(v, axis, angle) {
    const c = Math.cos(angle), s = Math.sin(angle);
    const cross = vecCross(axis, v);
    const dot = vecDot(axis, v);
    return [0, 1, 2].map((i) => v[i] * c + cross[i] * s + axis[i] * dot * (1 - c));
  }

  // Rotates a matrix's basis and origin about a world pivot.
  function rotateMatrixAbout(matrix, axis, angle, pivot) {
    if (!(Math.abs(angle) > 1e-7)) return matrix;
    const out = Array.from(matrix);
    for (const base of [0, 4, 8]) {
      const r = rotateVec([matrix[base], matrix[base + 1], matrix[base + 2]], axis, angle);
      out[base] = r[0]; out[base + 1] = r[1]; out[base + 2] = r[2];
    }
    const p = rotateVec([0, 1, 2].map((i) => matrix[12 + i] - pivot[i]), axis, angle);
    out[12] = pivot[0] + p[0]; out[13] = pivot[1] + p[1]; out[14] = pivot[2] + p[2];
    return out;
  }

  function aimMountedWeapon(bp, working, baseRoot, bone, weapon, baker, aim, up, timeSec, phaseOffset) {
    let matrices = buildBoneMatrices(bp, working, baseRoot, timeSec, phaseOffset);
    const view = { icon_model_id: weapon.id };
    const { grip, tip } = weaponAxes(weapon);
    const parent = bone.parent ? matrices.get(bone.parent) : baseRoot;
    const socketOf = (rotation) => applyLocalTransform(
      applyLocalTransform(parent, bone.offset, rotation), bone.socket_offset, bone.socket_rot_deg);
    const directionOf = (socket) => {
      const mount = baker.getMountMatrix(socket, view, "hand");
      const a = transformVec3(mount, ...grip);
      const b = transformVec3(mount, ...tip);
      return vecNormalize(b.map((value, i) => value - a[i]));
    };
    let rotation = clampJointRotation(bone, working.bones[bone.id] || bone.rot_deg || [0, 0, 0]);
    let socket = socketOf(rotation);
    if (aim) {
      const desired = matrixDirection(baseRoot, aim);
      let best = vecDot(directionOf(socket), desired);
      for (const step of [32, 16, 8, 4, 2, 1]) {
        for (let index = 0; index < 3; index++) {
          for (const sign of [-1, 1]) {
            const candidate = rotation.slice();
            candidate[index] += sign * step;
            const limited = clampJointRotation(bone, candidate);
            const score = vecDot(directionOf(socketOf(limited)), desired);
            if (score > best + 1e-9) {
              best = score;
              rotation = limited;
            }
          }
        }
      }
      working.bones[bone.id] = rotation;
      matrices = buildBoneMatrices(bp, working, baseRoot, timeSec, phaseOffset);
      socket = socketOf(rotation);
      const pivot = transformVec3(baker.getMountMatrix(socket, view, "hand"), ...grip);
      const current = directionOf(socket);
      const cross = vecCross(current, desired);
      const crossLength = vecLength(cross);
      const angle = Math.atan2(crossLength, vecDot(current, desired));
      const axis = crossLength > 1e-8 ? cross.map((value) => value / crossLength)
        : vecNormalize(vecCross(current, Math.abs(current[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0]));
      socket = rotateMatrixAbout(socket, axis, angle, pivot);
      if (up) {
        const mount = baker.getMountMatrix(socket, view, "hand");
        const project = (v) => vecNormalize(v.map((value, i) => value - desired[i] * vecDot(v, desired)));
        const currentUp = project(matrixDirection(mount, [0, 1, 0]));
        const targetUp = project(matrixDirection(baseRoot, up));
        const rollAngle = Math.atan2(vecDot(vecCross(currentUp, targetUp), desired), vecDot(currentUp, targetUp));
        socket = rotateMatrixAbout(socket, desired, rollAngle, pivot);
      }
    }
    return { matrices, socket, mount: baker.getMountMatrix(socket, view, "hand") };
  }

  function solveWeaponRig(bp, poseEval, root, weapon, baker, timeSec = 0, phaseOffset = 0) {
    const out = {};
    let matrices = evaluateBoneMatrices(bp, poseEval, root, timeSec, phaseOffset, out);
    if (!weapon || !baker || !poseEval) return { matrices, weapon: null };
    const rig = bp.rigProfile || analyzeRig(bp);
    const mountRole = weapon.mount_socket || "MainHand";
    const secondaryRole = mountRole === "MainHand" ? "OffHand" : "MainHand";
    const mountBone = bp.sortedBones.find((bone) => bone.socket === mountRole);
    if (!mountBone) return { matrices, weapon: null };
    const mountChain = rig.ikChains.find((chain) => chain.socket_role === mountRole);
    const secondaryChain = rig.ikChains.find((chain) => chain.socket_role === secondaryRole);
    const useSecondary = Boolean(poseEval.twoHanded && weapon.offhand_grip_anchor && secondaryChain);
    const draw = poseEval.drawAmount || 0;
    const secondaryLocal = useSecondary ? secondaryGripAnchor(weapon, draw) : null;
    const pose = { ...poseEval, ikTargets: { ...(poseEval.ikTargets || {}) } };
    let state = null;
    let secondaryWorld = null;
    for (let attempt = 0; attempt < 10; attempt++) {
      state = aimMountedWeapon(bp, out.pose, out.baseRoot, mountBone, weapon, baker,
        poseEval.weaponAim, poseEval.weaponUp, timeSec, phaseOffset);
      matrices = state.matrices;
      if (!useSecondary || !mountChain) break;
      secondaryWorld = transformVec3(state.mount, ...secondaryLocal);
      const shoulder = matrices.get(secondaryChain.root);
      const elbow = matrices.get(secondaryChain.mid);
      const hand = matrices.get(secondaryChain.tip);
      const towardShoulder = [0, 1, 2].map((i) => shoulder[12 + i] - secondaryWorld[i]);
      const reach = vecLength(towardShoulder);
      const length = Math.hypot(...[0, 1, 2].map((i) => shoulder[12 + i] - elbow[12 + i]))
        + Math.hypot(...[0, 1, 2].map((i) => elbow[12 + i] - hand[12 + i]));
      if (reach <= length * 0.88 || attempt === 9) break;
      const scale = vecLength([out.baseRoot[0], out.baseRoot[1], out.baseRoot[2]]) || 1;
      const adjustment = inverseDirection(out.baseRoot, towardShoulder)
        .map((value) => value / reach * (reach - length * 0.88) * 1.2 / scale);
      pose.ikTargets[mountChain.id] = pose.ikTargets[mountChain.id].map((value, i) => value + adjustment[i]);
      matrices = evaluateBoneMatrices(bp, pose, root, timeSec, phaseOffset, out);
    }
    if (useSecondary) {
      if (!secondaryWorld) secondaryWorld = transformVec3(state.mount, ...secondaryLocal);
      const target = inversePoint(out.baseRoot, secondaryWorld);
      solveTwoBoneChain(bp, secondaryChain, target, out.pose, matrices, out.baseRoot, timeSec, phaseOffset);
      matrices = buildBoneMatrices(bp, out.pose, out.baseRoot, timeSec, phaseOffset);
    }
    const { grip, tip } = weaponAxes(weapon);
    return {
      matrices,
      weapon: {
        socket: state.socket,
        mount: state.mount,
        mountRole,
        secondaryRole: useSecondary ? secondaryRole : null,
        draw,
        gripWorld: transformVec3(state.mount, ...grip),
        tipWorld: transformVec3(state.mount, ...tip),
        secondaryWorld,
      },
    };
  }

  class ModelRegistry {
    constructor() {
      this.blueprints = new Map();
      this.armourShapes = new Map();
      this.armourByZoneClass = new Map();
      this.armourByZoneClassSil = new Map();
    }

    setBlueprints(modelsMap) {
      this.blueprints.clear();
      if (!modelsMap) return;
      for (const [id, raw] of Object.entries(modelsMap)) {
        this.blueprints.set(id, compileBlueprint(raw));
      }
    }

    setArmourShapes(shapesMap) {
      this.armourShapes.clear();
      this.armourByZoneClass.clear();
      this.armourByZoneClassSil.clear();
      if (!shapesMap) return;
      for (const [id, shape] of Object.entries(shapesMap)) {
        this.armourShapes.set(id, shape);
        const slotKey = shape.zone || shape.accessory;
        const zcKey = `${slotKey}:${shape.armour_class}`;
        if (!this.armourByZoneClass.has(zcKey)) {
          this.armourByZoneClass.set(zcKey, shape);
        }
        for (const sil of (shape.silhouettes || [])) {
          this.armourByZoneClassSil.set(`${zcKey}:${sil}`, shape);
        }
      }
    }

    resolveArmourShape(zone, armourClass, silhouette) {
      if (silhouette) {
        const exact = this.armourByZoneClassSil.get(`${zone}:${armourClass}:${silhouette}`);
        if (exact) return exact;
      }
      const direct = this.armourByZoneClass.get(`${zone}:${armourClass}`);
      if (direct) return direct;
      // Leather pieces without a dedicated shape borrow the padded silhouette of the same zone
      if (armourClass === "leather") return this.armourByZoneClass.get(`${zone}:padded`) || null;
      return null;
    }

    resolveCloakShape(silhouette) {
      return this.resolveArmourShape("Cloak", "padded", silhouette);
    }

    get(id) {
      return this.blueprints.get(id) || this.blueprints.values().next().value || null;
    }

    listIds() {
      return Array.from(this.blueprints.keys());
    }
  }

  const ModelEngine = new ModelRegistry();
  window.ModelEngine = ModelEngine;

  function facingToYaw(facing) {
    if (!facing) return 0;
    const fx = facing[0] || 0;
    const fy = facing[1] || 0;
    if (fx === 0 && fy === 0) return 0;
    return Math.atan2(fx, fy);
  }

  function resolveArmourMaterial(piece, role) {
    const base = piece.color_rgb || [160, 165, 175];
    const trim = piece.trim_rgb || [210, 178, 98];
    const met = piece.metalness || 0.0;
    if (role === "trim") {
      return { rgb: trim, metalness: Math.max(0.35, met) };
    }
    if (role === "accent") {
      return {
        rgb: [Math.round(base[0] * 0.52), Math.round(base[1] * 0.52), Math.round(base[2] * 0.52)],
        metalness: met * 0.4,
      };
    }
    if (role === "highlight") {
      return {
        rgb: [
          Math.min(255, Math.round(base[0] * 1.18 + 14)),
          Math.min(255, Math.round(base[1] * 1.18 + 14)),
          Math.min(255, Math.round(base[2] * 1.18 + 14)),
        ],
        metalness: Math.min(1.0, met + 0.08),
      };
    }
    return { rgb: base, metalness: met };
  }

  function renderShapeBlueprint(mb, baseMat, bounds, piece, shape, isRightBone, scaleRef, attach = "primary", segment = null) {
    if (!shape || !shape.parts) return;
    const [bw, bh, bd] = bounds;
    const inf = (CLASS_INFLATION[piece.armour_class] || 0.045) * (shape.inflate_scale ?? 1.0) * scaleRef;

    const emitPart = (part, flipX) => {
      const sx = part.inflate_radial === false ? bw : bw + inf;
      const sy = bh;
      const sz = part.inflate_radial === false ? bd : bd + inf;
      const off = part.offset || [0, 0, 0];
      const rot = part.rot_deg || [0, 0, 0];
      const finalOff = [
        (flipX ? -off[0] : off[0]) * sx,
        off[1] * sy,
        off[2] * sz,
      ];
      const finalRot = flipX ? [rot[0], -rot[1], -rot[2]] : rot;
      const pMat = applyLocalTransform(baseMat, finalOff, finalRot);
      const { rgb, metalness } = resolveArmourMaterial(piece, part.material_role);

      if (part.kind === "frustum") {
        mb.addFrustum(
          pMat,
          part.bottom[0] * sx, part.bottom[1] * sz,
          part.top[0] * sx, part.top[1] * sz,
          part.height * sy, part.sides || 4, rgb, metalness
        );
      } else if (part.kind === "ellipsoid") {
        mb.addEllipsoid(
          pMat,
          part.radii[0] * sx, part.radii[1] * sy, part.radii[2] * sz,
          part.segments || 6, rgb, metalness
        );
      } else if (part.kind === "cone") {
        mb.addCone(
          pMat,
          part.base[0] * sx, part.base[1] * sz,
          part.height * sy, part.sides || 4, rgb, metalness
        );
      } else if (part.kind === "chain") {
        const yaw = flipX ? -(part.yaw_deg_per_seg || 0) : (part.yaw_deg_per_seg || 0);
        mb.addChain(
          pMat,
          part.segments, part.seg_length * sy,
          part.start_radius * sx, part.end_radius * sx,
          part.pitch_deg_per_seg || 0, yaw, part.sides || 4, rgb, metalness
        );
      }
    };

    for (const part of shape.parts) {
      if ((part.attach || "primary") !== attach) continue;
      if (part.armour_segment && segment && part.armour_segment !== segment) continue;
      const boneFlip = !!(part.mirror_on_right_bone && isRightBone);
      emitPart(part, boneFlip);
      if (part.mirror_x) {
        emitPart(part, !boneFlip);
      }
    }
  }

  function appendArmourOnBone(mb, boneMat, bone, pieces, scaleRef) {
    const bounds = bone.armour_bounds || [0.3, 0.3, 0.3];
    const [ox, oy, oz] = bone.armour_offset || [0, 0, 0];
    const zoneMat = mat4Translate(boneMat, ox, oy, oz);
    const zone = bone.armour_zone;
    const attach = bone.armour_attach || "primary";
    const isRightBone = bone.id.endsWith("_r");

    for (const p of pieces) {
      const shape = ModelEngine.resolveArmourShape(zone, p.armour_class, p.silhouette);
      if (!shape) continue;
      renderShapeBlueprint(mb, zoneMat, bounds, p, shape, isRightBone, scaleRef, attach, bone.armour_segment);
    }
  }

  // Fallback strike anchor for weaponless rigs: the forward-most bone (snout/fist) in model space.
  function forwardStrikeAnchor(bp, matrices, rootMat) {
    let best = null;
    let bestZ = -Infinity;
    for (const bone of bp.sortedBones) {
      const matrix = matrices.get(bone.id);
      if (!matrix) continue;
      const local = inversePoint(rootMat, [matrix[12], matrix[13], matrix[14]]);
      if (local[2] > bestZ) {
        bestZ = local[2];
        best = [matrix[12], matrix[13], matrix[14]];
      }
    }
    return best;
  }

  // Tip-anchored swing trail + impact burst. Returns the world-space impact anchor (or null).
  function appendCombatVfx(mb, animType, u, strike) {
    if (animType !== "attack" || !strike || !strike.anchor) return null;
    const prevClass = mb.surfaceClass;
    const prevVis = mb.visState;
    mb.visState = 1.0;
    mb.surfaceClass = SURF_EMISSIVE;
    const anchor = strike.anchor;
    const size = Math.max(0.04, strike.size || 0.1);

    if (u >= 0.30 && u <= 0.58 && Array.isArray(strike.trail) && strike.trail.length > 0) {
      const points = [...strike.trail, anchor];
      for (let i = 0; i < points.length - 1; i++) {
        const a = points[i];
        const b = points[i + 1];
        const d = b.map((value, j) => value - a[j]);
        const length = vecLength(d);
        if (length < 1e-4) continue;
        const y = d.map((value) => value / length);
        const xRef = Math.abs(y[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0];
        const x = vecNormalize(vecCross(xRef, y));
        const z = vecCross(x, y);
        const m = [x[0], x[1], x[2], 0, y[0], y[1], y[2], 0, z[0], z[1], z[2], 0, a[0], a[1], a[2], 1];
        const w = size * (0.35 + 0.65 * (i + 1) / points.length);
        const col = i >= points.length - 2 ? [255, 246, 205] : [238, 165, 82];
        mb.addFrustum(m, w * 0.5, w * 0.5, w, w, length, 4, col, 0.0);
      }
    }

    if (strike.release && u >= 0.42 && u <= 0.62) {
      const p = (u - 0.42) / 0.20;
      const dir = strike.release.dir;
      const start = strike.release.from.map((value, i) => value + dir[i] * p * 1.6);
      const xRef = Math.abs(dir[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0];
      const x = vecNormalize(vecCross(xRef, dir));
      const z = vecCross(x, dir);
      const m = [x[0], x[1], x[2], 0, dir[0], dir[1], dir[2], 0, z[0], z[1], z[2], 0, start[0], start[1], start[2], 1];
      mb.addFrustum(m, size * 0.25, size * 0.25, size * 0.6, size * 0.6, size * 9, 4, [255, 240, 190], 0.0);
    }

    if (u >= 0.40 && u <= 0.64) {
      const p = (u - 0.40) / 0.24;
      const spread = size * (0.6 + p * 2.6);
      const sz = Math.max(0.025, size * 0.95 * (1.0 - p * 0.65));
      const dirs = [
        [1, 0.5, 0.4], [-1, 0.4, 0.3], [0.5, 1.0, -0.2], [-0.6, -0.4, 0.6],
        [0.8, -0.3, -0.4], [-0.4, 0.8, 0.5], [0.1, 0.2, 1.0],
      ];
      mb.addEllipsoid(mat4Translate(mat4Identity(), ...anchor), sz * 1.3, sz * 1.3, sz * 1.3, 6, [255, 250, 220], 0.0);
      for (let i = 0; i < dirs.length; i++) {
        const d = dirs[i];
        const col = i % 2 === 0 ? [255, 236, 150] : [228, 68, 52];
        const pm = mat4Translate(mat4Identity(), anchor[0] + d[0] * spread, anchor[1] + d[1] * spread, anchor[2] + d[2] * spread);
        mb.addEllipsoid(pm, sz, sz, sz, 4, col, 0.0);
      }
    }

    mb.surfaceClass = prevClass;
    mb.visState = prevVis;
    return anchor;
  }

  function heldWeaponLength(blueprint) {
    if (!blueprint || !blueprint.tip_anchor) return 0;
    const grip = blueprint.grip_anchor || [0, 0, 0];
    const span = vecLength(blueprint.tip_anchor.map((value, i) => value - grip[i]));
    return span * (blueprint.hand_scale || 1) * (blueprint.scale || 1);
  }

  function resolveActorWeapon(actor, baker) {
    const view = actor.visual_main_hand || null;
    const blueprint = view && baker ? baker.getItemBlueprint(view) : null;
    return {
      view,
      blueprint,
      twoHanded: Boolean(blueprint && blueprint.offhand_grip_anchor && !actor.visual_off_hand),
      attackStyle: (view && view.attack_style) || actor.attack_style || null,
    };
  }

  // Shared actor rig solve used by rendering, VFX and tests.
  function solveActorPose(bp, actor, animType, animProgress, root, baker, opts = {}) {
    const held = resolveActorWeapon(actor, baker);
    const stanceName = actor.stance_pose || "balanced";
    const poseOpts = {
      stancePose: stanceName,
      twoHanded: held.twoHanded,
      attackStyle: held.attackStyle,
      mountSocket: held.blueprint && held.blueprint.mount_socket,
      strikeTarget: opts.strikeTarget ? { ...opts.strikeTarget, weaponLength: heldWeaponLength(held.blueprint) } : null,
    };
    let poseEval;
    if (animType && animType !== "static") {
      poseEval = evaluateProceduralPose(bp, animType, animProgress || 0, poseOpts);
    } else {
      const animRaw = actor.anim_state || "idle";
      const animMap = { staggered: "stagger", walk: "walk" };
      const poseName = opts.poseOverride || animMap[animRaw] || animRaw;
      const proceduralType = ["idle", "walk", "attack", "windup", "stagger", "dead"].includes(poseName)
        ? poseName
        : (poseName === "walk_a" || poseName === "walk_b" ? "walk" : "idle");
      poseEval = evaluateProceduralPose(bp, proceduralType, animProgress || ((opts.frameIdx || 0) % 2) * 0.5,
        { ...poseOpts, poseName });
    }
    const solved = solveWeaponRig(bp, poseEval, root, held.blueprint, baker, opts.timeSec || 0, opts.phaseOffset || 0);
    return { ...solved, poseEval, held };
  }

  function appendBlueprintMesh(mb, actor, frameIdx, rootMat, visState, opts = {}) {
    const isCorpse = !!opts.isCorpse;
    const defaultSurf = isCorpse ? SURF_PROP : SURF_ACTOR;
    mb.visState = visState;
    mb.surfaceClass = defaultSurf;

    const bp = ModelEngine.get(actor.model_id);
    if (!bp) return;

    const modelScale = (bp.scale || 1.0) * (actor.model_scale || 1.0);
    const bodyYaw = opts.yawOverride !== undefined ? opts.yawOverride : facingToYaw(actor.facing);
    let root = mat4RotateY(rootMat, bodyYaw);
    root = mat4Scale(root, modelScale, modelScale, modelScale);

    const animType = isCorpse ? "idle" : (opts.animType || null);
    const timeSec = opts.timeSec || 0;
    const baker = window.ItemIconBaker || null;
    const solveAt = (progress) => solveActorPose(bp, actor, animType, progress, root, baker, {
      poseOverride: isCorpse ? "idle" : opts.poseOverride,
      frameIdx,
      timeSec: isCorpse ? 0 : timeSec,
      phaseOffset: opts.phaseOffset || 0,
      strikeTarget: opts.strikeTarget
        ? { height: opts.strikeTarget.height / modelScale, distance: opts.strikeTarget.distance / modelScale }
        : null,
    });
    const ragEngine = (typeof window !== "undefined" && window.RagdollPhysics && window.RagdollPhysics.isAvailable())
      ? window.RagdollPhysics
      : null;
    let ragInst = (isCorpse && ragEngine) ? ragEngine.get(actor.id) : null;
    let boneMats;
    let heldWeapon = null;
    let solved = null;
    if (ragInst) {
      boneMats = ragInst.worldMatsById;
    } else {
      solved = solveAt(isCorpse ? 0 : (opts.animProgress || 0));
      boneMats = solved.matrices;
      heldWeapon = isCorpse ? null : solved.weapon;
      if (isCorpse && ragEngine) {
        ragInst = ragEngine.ensureForBlueprint(actor, bp, boneMats, opts.sceneState, {
          fastForward: !!opts.fastForwardCorpse,
        });
        if (ragInst) boneMats = ragInst.worldMatsById;
      }
    }

    const palOverrides = actor.palette_overrides || {};
    const muteRgb = (rgb) => isCorpse
      ? [Math.round(rgb[0] * 0.86), Math.round(rgb[1] * 0.86), Math.round(rgb[2] * 0.86)]
      : rgb;
    for (const part of bp.expandedParts) {
      const bMat = boneMats.get(part.bone);
      if (!bMat) continue;
      const matDef = (bp.materials && bp.materials[part.material]) || { rgb: [180, 180, 180], metalness: 0.0 };
      const resolved = resolveMaterialColorAndClass(matDef, palOverrides[part.material], defaultSurf, timeSec, opts.phaseOffset || 0);
      mb.surfaceClass = isCorpse ? SURF_PROP : resolved.surfClass;
      const pMat = applyLocalTransform(bMat, part.offset, part.rot_deg);
      emitPartPrimitive(mb, pMat, part, muteRgb(resolved.rgb), resolved.metal);
    }
    mb.surfaceClass = defaultSurf;

    const armourByZone = {};
    for (const piece of (actor.visual_armour || [])) {
      if (!armourByZone[piece.zone]) armourByZone[piece.zone] = [];
      armourByZone[piece.zone].push(piece);
    }

    if (!isCorpse && heldWeapon && actor.visual_main_hand && baker) {
      baker.appendItemBlueprintMesh(mb, heldWeapon.socket, actor.visual_main_hand, "hand", {
        visState,
        timeSec,
        lights: opts.lights,
        draw: heldWeapon.draw,
      });
    }
    let mainSocketMat = null;
    for (const b of bp.sortedBones) {
      const bMat = boneMats.get(b.id);
      if (!bMat) continue;
      if (b.armour_zone && armourByZone[b.armour_zone]) {
        appendArmourOnBone(mb, bMat, b, armourByZone[b.armour_zone], 1.0);
      }
      if (b.socket === "Cloak" && actor.visual_cloak) {
        const c = actor.visual_cloak;
        const cloakSwing = (animType === "walk") ? (-0.14 - Math.abs(Math.sin((opts.animProgress || 0) * Math.PI * 2)) * 0.08) : -0.10;
        const cloakMat = mat4RotateX(applyLocalTransform(bMat, b.socket_offset, b.socket_rot_deg), cloakSwing);
        const cloakShape = ModelEngine.resolveCloakShape(c.silhouette);
        if (cloakShape) {
          renderShapeBlueprint(mb, cloakMat, [1.0, 1.0, 1.0], c, cloakShape, false, 1.0);
        }
      }
      if (b.socket === "MainHand") {
        mainSocketMat = applyLocalTransform(bMat, b.socket_offset, b.socket_rot_deg);
      }
      if (!isCorpse && b.socket === "MainHand" && actor.visual_main_hand && !heldWeapon) {
        const sockMat = applyLocalTransform(bMat, b.socket_offset, b.socket_rot_deg);
        if (window.ItemIconBaker) {
          window.ItemIconBaker.appendItemBlueprintMesh(mb, sockMat, actor.visual_main_hand, "hand", {
            visState,
            timeSec,
            lights: opts.lights,
          });
        }
      }
      if (!isCorpse && b.socket === "OffHand" && actor.visual_off_hand && !(heldWeapon && heldWeapon.mountRole === "OffHand")) {
        const sockMat = applyLocalTransform(bMat, b.socket_offset, b.socket_rot_deg);
        if (window.ItemIconBaker) {
          window.ItemIconBaker.appendItemBlueprintMesh(mb, sockMat, actor.visual_off_hand, "hand", {
            visState,
            timeSec,
            lights: opts.lights,
          });
        }
      }
    }
    if (opts.debugJoints) {
      const previousSurface = mb.surfaceClass;
      mb.surfaceClass = SURF_EMISSIVE;
      for (const bone of bp.sortedBones) {
        const matrix = boneMats.get(bone.id);
        if (!matrix) continue;
        const jointType = (bone.joint && bone.joint.type) || "fixed";
        if (jointType === "fixed" && !bone.socket) continue;
        const color = bone.socket === "MainHand" ? [80, 255, 120]
          : bone.socket === "OffHand" ? [80, 180, 255]
            : jointType === "hinge" ? [255, 150, 48] : [255, 220, 64];
        const markerMatrix = bone.socket
          ? applyLocalTransform(matrix, bone.socket_offset, bone.socket_rot_deg) : matrix;
        const marker = mat4Translate(mat4Identity(), markerMatrix[12], markerMatrix[13], markerMatrix[14]);
        mb.addEllipsoid(marker, 0.025, 0.025, 0.025, 4, color, 0.0);
        if (jointType === "hinge") {
          mb.addFrustum(mat4Translate(marker, 0, 0.025, 0), 0.012, 0.012, 0.008, 0.008, 0.055, 4, color, 0.0);
        }
      }
      mb.surfaceClass = previousSurface;
    }

    if (bp.light_emitter && Array.isArray(opts.lights)) {
      const le = bp.light_emitter;
      const off = le.offset || [0, 1.0, 0];
      const wPos = transformVec3(rootMat, off[0], off[1], off[2]);
      opts.lights.push({
        x: wPos[0], y: wPos[1], z: wPos[2],
        radius: le.radius,
        rgb: le.rgb || [255, 212, 160],
        flicker: le.flicker || 0,
        pulse_hz: le.pulse_hz || 0,
        phase: opts.phaseOffset || 0,
      });
    }

    if (!isCorpse && animType === "attack") {
      const u = opts.animProgress || 0;
      const scaleRef = modelScale * Math.max(0.6, (bp.idleHeight || 1.4) / Math.max(0.1, bp.scale || 1));
      let anchor = heldWeapon ? heldWeapon.tipWorld : null;
      if (!anchor && mainSocketMat) anchor = [mainSocketMat[12], mainSocketMat[13], mainSocketMat[14]];
      if (!anchor) anchor = forwardStrikeAnchor(bp, boneMats, root);
      const trail = [];
      const ranged = Boolean(solved.held.blueprint && solved.held.blueprint.bowstring);
      if (heldWeapon && !ranged && u >= 0.34 && u <= 0.58) {
        for (const back of [0.06, 0.04, 0.02]) {
          if (u - back < 0.32) continue;
          const previous = solveAt(u - back).weapon;
          if (previous) trail.push(previous.tipWorld);
        }
      }
      const release = ranged && heldWeapon
        ? { from: heldWeapon.tipWorld, dir: vecNormalize(heldWeapon.tipWorld.map((v, i) => v - heldWeapon.gripWorld[i])) }
        : null;
      appendCombatVfx(mb, animType, u, { anchor, trail, size: (ranged ? 0.035 : 0.07) * scaleRef, release });
    }
  }

  class TileModelRegistry {
    constructor() {
      this.blueprints = new Map();
      this.theme = null;
      this.tilesGroup = [];
      this.weirdPropsGroup = [];
      this.allIds = [];
    }

    register(tileModelsMap, theme, tilesGroup, weirdPropsGroup, allIds) {
      this.blueprints.clear();
      if (tileModelsMap) {
        for (const [id, raw] of Object.entries(tileModelsMap)) {
          this.blueprints.set(id, compileBlueprint(raw));
        }
      }
      this.theme = theme || null;
      this.tilesGroup = tilesGroup || [];
      this.weirdPropsGroup = weirdPropsGroup || [];
      this.allIds = allIds || Array.from(this.blueprints.keys()).sort();
    }

    get(id) {
      return this.blueprints.get(id) || null;
    }

    resolveMapping(logicalKind) {
      if (this.theme && this.theme.tiles && this.theme.tiles[logicalKind]) {
        return this.theme.tiles[logicalKind];
      }
      return null;
    }

    hasOscillation(bp) {
      if (!bp) return false;
      if (bp.light_emitter) return true;
      if ((bp.bones || []).some((b) => !!b.oscillate)) return true;
      return Object.values(bp.materials || {}).some((m) => (m.emissive || 0) >= 0.5 && (m.flicker > 0 || m.pulse_hz > 0));
    }
  }

  const TileModelEngine = new TileModelRegistry();
  window.TileModelEngine = TileModelEngine;

  function applyShadeVariation(rgb, sv, th, wallNeighbors) {
    if (!sv) return rgb;
    const ao = Math.max(sv.min_ao ?? 0.75, 1.0 - (wallNeighbors || 0) * (sv.ao_per_wall ?? 0.09));
    const delta = Math.floor((th || 0) * (sv.amount || 0));
    return [
      Math.min(255, Math.round((rgb[0] + delta) * ao)),
      Math.min(255, Math.round((rgb[1] + delta) * ao)),
      Math.min(255, Math.round((rgb[2] + delta) * ao)),
    ];
  }

  function appendCulledBox(mb, mat, w, d, h, sideRgb, topRgb, metal, neighborHeights, sideTexId, topTexId) {
    const hx = w * 0.5, hz = d * 0.5;
    const x0 = -hx, x1 = hx, z0 = -hz, z1 = hz;
    const b0 = transformVec3(mat, x0, 0, z0);
    const b1 = transformVec3(mat, x1, 0, z0);
    const b2 = transformVec3(mat, x1, 0, z1);
    const b3 = transformVec3(mat, x0, 0, z1);
    const t0 = transformVec3(mat, x0, h, z0);
    const t1 = transformVec3(mat, x1, h, z0);
    const t2 = transformVec3(mat, x1, h, z1);
    const t3 = transformVec3(mat, x0, h, z1);

    const prevTex = mb.texId;
    // Top face
    mb.texId = topTexId || TEX_NONE;
    mb.pushQuad(t3, t2, t1, t0, topRgb, metal);
    // South (+z), North (-z), East (+x), West (-x)
    mb.texId = sideTexId || TEX_NONE;
    if (!neighborHeights || neighborHeights.s < h) mb.pushQuad(b3, b2, t2, t3, sideRgb, metal);
    if (!neighborHeights || neighborHeights.n < h) mb.pushQuad(b1, b0, t0, t1, sideRgb, metal);
    if (!neighborHeights || neighborHeights.e < h) mb.pushQuad(b2, b1, t1, t2, sideRgb, metal);
    if (!neighborHeights || neighborHeights.w < h) mb.pushQuad(b0, b3, t3, t0, sideRgb, metal);
    mb.texId = prevTex;
  }

  function appendTileBlueprintMesh(mb, bp, rootMat, visState, opts = {}) {
    if (!bp) return null;
    mb.visState = visState;
    const defaultSurf = bp.surface_class === "prop" ? SURF_PROP : SURF_ENV;
    const stateName = opts.stateName || bp.default_state || null;
    const stateSpec = (stateName && bp.states && bp.states[stateName]) || null;
    const matOverrides = (stateSpec && stateSpec.material_overrides) || {};
    const palOverrides = opts.paletteOverrides || {};
    const texOverrides = opts.textureOverrides || {};
    const timeSec = opts.timeSec || 0;
    const phaseOffset = opts.phaseOffset || 0;

    let poseEval = { rootOffset: [0, 0, 0], bones: {} };
    const statePose = (name) => {
      const spec = name && bp.states && bp.states[name];
      return spec && spec.pose && bp.poses ? bp.poses[spec.pose] || null : null;
    };
    const blend = opts.stateBlend;
    if (blend && statePose(blend.from) && statePose(blend.to)) {
      poseEval = blendPoses(bp, statePose(blend.from), statePose(blend.to), smoothstep(0, 1, blend.t), null);
    } else if (stateSpec && stateSpec.pose && bp.poses && bp.poses[stateSpec.pose]) {
      poseEval = blendPoses(bp, bp.poses[stateSpec.pose], bp.poses[stateSpec.pose], 0, null);
    }

    let root = rootMat;
    if (bp.scale && bp.scale !== 1.0) {
      root = mat4Scale(root, bp.scale, bp.scale, bp.scale);
    }
    const boneMats = evaluateBoneMatrices(bp, poseEval, root, timeSec, phaseOffset);

    const resolveTileMat = (matKey) => {
      const mappedKey = matOverrides[matKey] || matKey;
      const matDef = (bp.materials && bp.materials[mappedKey]) || { rgb: [140, 145, 155], metalness: 0.0 };
      const ovRgb = palOverrides[mappedKey] || palOverrides[matKey];
      const res = resolveMaterialColorAndClass(matDef, ovRgb, defaultSurf, timeSec, phaseOffset);
      res.texId = resolveTexId(texOverrides[mappedKey] || texOverrides[matKey] || matDef.texture);
      if (res.surfClass !== SURF_EMISSIVE && bp.shade_variation) {
        res.rgb = applyShadeVariation(res.rgb, bp.shade_variation, opts.tileHashVal || 0, opts.wallNeighbors || 0);
      }
      if (opts.shadowTile && res.surfClass !== SURF_EMISSIVE) {
        res.rgb = [
          Math.max(14, Math.round(res.rgb[0] * 0.50)),
          Math.max(18, Math.round(res.rgb[1] * 0.56)),
          Math.max(30, Math.round(res.rgb[2] * 0.78)),
        ];
      }
      return res;
    };

    const heightScale = (stateSpec && typeof stateSpec.height === "number") ? stateSpec.height : 1.0;
    const extinguished = Boolean(opts.extinguished);
    const savedTexId = mb.texId;

    const isMatEmissive = (matKey) => {
      if (!matKey) return false;
      const mappedKey = matOverrides[matKey] || matKey;
      const matDef = bp.materials && bp.materials[mappedKey];
      return Boolean(matDef && (matDef.emissive || 0) >= 0.5);
    };

    for (const part of bp.expandedParts) {
      if (extinguished && isMatEmissive(part.material)) continue;
      const bMat = boneMats.get(part.bone);
      if (!bMat) continue;
      const sideMat = resolveTileMat(part.material);
      const topMat = (part.top_material && !(extinguished && isMatEmissive(part.top_material)))
        ? resolveTileMat(part.top_material)
        : sideMat;
      const pMat = applyLocalTransform(bMat, part.offset, part.rot_deg);

      if (bp.cull_adjacent_same_state && part.kind === "frustum" && (part.sides || 4) === 4) {
        mb.surfaceClass = sideMat.surfClass;
        appendCulledBox(
          mb, pMat,
          part.bottom[0], part.bottom[1], part.height * heightScale,
          sideMat.rgb, topMat.rgb, sideMat.metal, opts.neighborHeights || null,
          sideMat.texId, topMat.texId
        );
      } else {
        mb.surfaceClass = sideMat.surfClass;
        mb.texId = sideMat.texId || TEX_NONE;
        if (heightScale !== 1.0 && part.kind === "frustum") {
          mb.addFrustum(pMat, part.bottom[0], part.bottom[1], part.top[0], part.top[1], part.height * heightScale, part.sides || 4, sideMat.rgb, sideMat.metal);
        } else {
          emitPartPrimitive(mb, pMat, part, sideMat.rgb, sideMat.metal);
        }
      }
    }
    mb.texId = savedTexId;

    if (bp.light_emitter && !extinguished) {
      const le = bp.light_emitter;
      const off = le.offset || [0, 1.0, 0];
      const wPos = transformVec3(root, off[0], off[1], off[2]);
      return {
        x: wPos[0], y: wPos[1], z: wPos[2],
        radius: le.radius,
        rgb: le.rgb || [255, 212, 160],
        flicker: le.flicker || 0,
        pulse_hz: le.pulse_hz || 0,
        phase: phaseOffset,
      };
    }
    return null;
  }

  // --- 3D Dungeon Environment Builder (Exact 1.000 Lattice, Zero Z-Fighting, Symmetrical Double Doors) ---
  function isNonWallTile(tile) {
    return tile && tile !== "Wall";
  }

  function doorIdOf(tile) {
    return tile && typeof tile === "object" && tile.LinkedDoor ? tile.LinkedDoor.door_id : null;
  }

  function buildStaticEnvironment(state) {
    const mb = new MeshBuilder();
    const w = state.width;
    const h = state.height;
    const tiles = state.tiles;
    const visible = state.visible;
    const explored = state.explored;
    const dynamicProps = [];
    const staticLights = [];
    const hingedDoors = [];

    const tileAt = (x, y) => {
      if (x < 0 || y < 0 || x >= w || y >= h) return null;
      return tiles[y * w + x];
    };
    const isExpOrVis = (x, y) => {
      if (x < 0 || y < 0 || x >= w || y >= h) return false;
      const i = y * w + x;
      return !!(visible[i] || explored[i]);
    };
    const wallMap = TileModelEngine.resolveMapping("Wall");
    const wallBp = wallMap ? TileModelEngine.get(wallMap.tile_model_id) : null;
    const plasterWallMap = TileModelEngine.resolveMapping("PlasterWall");
    const plasterWallBp = plasterWallMap ? TileModelEngine.get(plasterWallMap.tile_model_id) : null;
    const fullWallH = (wallBp && wallBp.states && wallBp.states.full && wallBp.states.full.height) || 1.65;
    const cutWallH = (wallBp && wallBp.states && wallBp.states.cutaway && wallBp.states.cutaway.height) || 0.36;
    const buildingIds = Array.isArray(state.building_ids) ? state.building_ids : [];
    const playerActor = (state.actors || []).find((a) => a.is_player);
    let activeBuildingId = null;
    if (playerActor && buildingIds.length > 0) {
      for (let dy = 0; dy < playerActor.h && activeBuildingId === null; dy++) {
        for (let dx = 0; dx < playerActor.w && activeBuildingId === null; dx++) {
          const bid = buildingIds[(playerActor.y + dy) * w + (playerActor.x + dx)];
          if (bid !== null && bid !== undefined) activeBuildingId = bid;
        }
      }
    }

    const wallStateAt = (x, y) => {
      if (!isExpOrVis(x, y) || tileAt(x, y) !== "Wall") return null;
      const bid = buildingIds[y * w + x];
      if (bid !== null && bid !== undefined && activeBuildingId !== bid) {
        return "full";
      }
      const north1 = isExpOrVis(x, y - 1) && isNonWallTile(tileAt(x, y - 1));
      const north2 = isExpOrVis(x, y - 2) && isNonWallTile(tileAt(x, y - 2));
      const west1 = isExpOrVis(x - 1, y) && isNonWallTile(tileAt(x - 1, y));
      const west2 = isExpOrVis(x - 2, y) && isNonWallTile(tileAt(x - 2, y));
      const nw1 = isExpOrVis(x - 1, y - 1) && isNonWallTile(tileAt(x - 1, y - 1));
      return (north1 || north2 || west1 || west2 || nw1) ? "cutaway" : "full";
    };
    const wallHeightAt = (x, y) => {
      const st = wallStateAt(x, y);
      if (!st) return 0;
      return st === "cutaway" ? cutWallH : fullWallH;
    };

    const canPlaceBrazier = (bx, bz) =>
      dynamicProps.every((b) => {
        const dx = b.x - bx;
        const dz = b.z - bz;
        return dx * dx + dz * dz >= 25.0;
      });
    const isDoorTile = (t) => typeof t === "object" && t !== null && !!t.LinkedDoor;

    const floorMap = TileModelEngine.resolveMapping("Floor");
    const floorBp = floorMap ? TileModelEngine.get(floorMap.tile_model_id) : null;
    const brazierMap = TileModelEngine.resolveMapping("Brazier");

    const renderedDoors = new Set();
    const surfaces = state.surface_tags || [];
    const isFrontier = state.zone_id === "Frontier" || state.zone_id === "World" || state.zone_id === "Village";

    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) {
        const idx = y * w + x;
        const vis = visible[idx];
        const exp = explored[idx];
        if (!exp && !vis) continue;

        const visVal = vis ? 1.0 : 0.45;
        const tile = tiles[idx];
        const th = tileHash(x, y);
        const cx = x + 0.5;
        const cz = y + 0.5;
        const surf = surfaces[idx] || 0;

        if (tile === "Wall") {
          if (surf === 7) {
            // Flowing river / water channel (impassable tile rendered as recessed water surface)
            mb.visState = visVal;
            mb.surfaceClass = SURF_ENV;
            mb.texId = TEX_NONE;
            const wave = Math.round(Math.sin(x * 1.15 + y * 0.7) * 8 + (th - 0.5) * 10);
            const waterCol = [48 + wave, 82 + wave, 102 + wave];
            mb.addFlatRect(x, -0.14, y, x + 1, y + 1, waterCol);
            // Subtle sunlit current streak
            if (((x + y) & 1) === 0) {
              const streakCol = [74 + wave, 114 + wave, 134 + wave];
              mb.addFlatRect(x + 0.14, -0.12, y + 0.42, x + 0.86, y + 0.56, streakCol);
            }
            continue;
          }
          const stName = wallStateAt(x, y);
          const usePlaster = surf === 6 && plasterWallBp;
          const activeWallBp = usePlaster ? plasterWallBp : wallBp;
          const activeWallMap = usePlaster ? plasterWallMap : wallMap;
          if (activeWallBp) {
            appendTileBlueprintMesh(mb, activeWallBp, mat4Translate(mat4Identity(), cx, 0, cz), visVal, {
              stateName: stName,
              tileHashVal: th,
              paletteOverrides: activeWallMap.palette_overrides,
              neighborHeights: {
                s: wallHeightAt(x, y + 1),
                n: wallHeightAt(x, y - 1),
                e: wallHeightAt(x + 1, y),
                w: wallHeightAt(x - 1, y),
              },
            });
          }
          continue;
        }

        let wallNeighbors = 0;
        if (tileAt(x - 1, y) === "Wall" || tileAt(x - 1, y) === "Pillar") wallNeighbors++;
        if (tileAt(x + 1, y) === "Wall" || tileAt(x + 1, y) === "Pillar") wallNeighbors++;
        if (tileAt(x, y - 1) === "Wall" || tileAt(x, y - 1) === "Pillar") wallNeighbors++;
        if (tileAt(x, y + 1) === "Wall" || tileAt(x, y + 1) === "Pillar") wallNeighbors++;

        const isShadowFloor = Boolean(
          Array.isArray(state.shadow_tiles)
          && state.shadow_tiles.length > idx
          && state.shadow_tiles[idx]
        );
        const hasCustomSurface = surf !== 0 && surf !== 5 && surf !== 6;
        if (hasCustomSurface) {
          mb.visState = visVal;
          mb.surfaceClass = SURF_ENV;
          const jit = Math.round((th - 0.5) * 10);
          let baseCol;
          if (surf === 1) {
            mb.texId = TEX_COBBLE;
            baseCol = [118 + jit, 114 + jit, 108 + jit];
          } else if (surf === 3) {
            mb.texId = TEX_DIRT;
            baseCol = [112 + jit, 92 + jit, 68 + jit];
          } else if (surf === 4) {
            mb.texId = TEX_WOOD;
            baseCol = [126 + jit, 90 + jit, 58 + jit];
          } else if (surf === 7) {
            mb.texId = TEX_NONE;
            baseCol = [50 + jit, 84 + jit, 104 + jit];
          } else {
            mb.texId = TEX_GRASS;
            baseCol = [74 + jit, 102 + jit, 58 + jit];
          }
          if (isShadowFloor) {
            baseCol = [
              Math.max(14, Math.round(baseCol[0] * 0.44)),
              Math.max(16, Math.round(baseCol[1] * 0.48)),
              Math.max(22, Math.round(baseCol[2] * 0.64)),
            ];
          }
          mb.addFlatRect(x, 0.0, y, x + 1, y + 1, baseCol);
          mb.texId = TEX_NONE;
        } else if (floorBp) {
          appendTileBlueprintMesh(mb, floorBp, mat4Translate(mat4Identity(), cx, 0, cz), visVal, {
            tileHashVal: th,
            wallNeighbors,
            paletteOverrides: floorMap.palette_overrides,
            shadowTile: isShadowFloor,
          });
        }

        // Doorway-flank & room-corner torch braziers (min spacing 5 tiles; indoor stone only)
        const allowAutoBrazier = state.zone_id !== "Village" && !hasCustomSurface && (!isFrontier || surf === 0 || surf === 5);
        const nearDoorJamb =
          (isDoorTile(tileAt(x - 1, y)) || isDoorTile(tileAt(x + 1, y)) || isDoorTile(tileAt(x, y - 1)) || isDoorTile(tileAt(x, y + 1))) &&
          wallNeighbors >= 1;
        const isCorner = tileAt(x - 1, y) === "Wall" && tileAt(x, y - 1) === "Wall";
        if (allowAutoBrazier && tile === "Floor" && brazierMap && (nearDoorJamb || isCorner) && canPlaceBrazier(x + 0.45, y + 0.45)) {
          dynamicProps.push({
            x: x + 0.45,
            z: y + 0.45,
            vis: visVal,
            tileModelId: brazierMap.tile_model_id,
            yawDeg: 0,
            paletteOverrides: brazierMap.palette_overrides,
            phaseOffset: idx * 0.73,
          });
        }

        if (tile === "Pillar") {
          const pMap = TileModelEngine.resolveMapping("Pillar");
          const pBp = pMap ? TileModelEngine.get(pMap.tile_model_id) : null;
          if (pBp) {
            appendTileBlueprintMesh(mb, pBp, mat4Translate(mat4Identity(), cx, 0, cz), visVal, {
              paletteOverrides: pMap.palette_overrides,
            });
          }
          if (brazierMap && ((x + y) & 1) === 0 && isNonWallTile(tileAt(x, y + 1))) {
            dynamicProps.push({
              x: cx,
              z: cz + 0.62,
              vis: visVal,
              tileModelId: brazierMap.tile_model_id,
              yawDeg: 0,
              paletteOverrides: brazierMap.palette_overrides,
              phaseOffset: idx * 0.73,
            });
          }
        } else if (tile === "Rubble" || tile === "Grate1x1") {
          const tMap = TileModelEngine.resolveMapping(tile);
          const tBp = tMap ? TileModelEngine.get(tMap.tile_model_id) : null;
          if (tBp) {
            const yaw = tile === "Rubble" ? th * Math.PI : 0;
            const tMat = yaw ? mat4RotateY(mat4Translate(mat4Identity(), cx, 0, cz), yaw) : mat4Translate(mat4Identity(), cx, 0, cz);
            appendTileBlueprintMesh(mb, tBp, tMat, visVal, {
              tileHashVal: th,
              paletteOverrides: tMap.palette_overrides,
            });
          }
        } else if (typeof tile === "object" && tile.LinkedDoor) {
          const did = tile.LinkedDoor.door_id;
          if (!renderedDoors.has(did)) {
            renderedDoors.add(did);
            const open = tile.LinkedDoor.open;
            const sameE = doorIdOf(tileAt(x + 1, y)) === did;
            const sameS = doorIdOf(tileAt(x, y + 1)) === did;
            const dMap = TileModelEngine.resolveMapping("LinkedDoor");
            const dBp = dMap ? TileModelEngine.get(dMap.tile_model_id) : null;
            if (dBp) {
              const midX = sameE ? x + 1.0 : x + 0.5;
              const midZ = sameS ? y + 1.0 : y + 0.5;
              let dMat = mat4Translate(mat4Identity(), midX, 0, midZ);
              if (sameS) {
                dMat = mat4RotateY(dMat, Math.PI * 0.5);
              }
              const dInfo = Array.isArray(state.doors)
                ? state.doors.find((d) => d.door_id === did)
                : null;
              const isBroken = Boolean(dInfo && dInfo.broken);
              const isLocked = Boolean(dInfo && dInfo.locked && !dInfo.broken && !open);
              const isReinforced = Boolean(dInfo && (dInfo.key_tag || dInfo.max_hp >= 50));
              const doorPal = isReinforced
                ? { ...(dMap.palette_overrides || {}), iron: [118, 126, 140], brass: [188, 158, 92] }
                : dMap.palette_overrides;
              const doorTex = null;
              hingedDoors.push({
                doorId: did,
                tileModelId: dMap.tile_model_id,
                mat: dMat,
                vis: visVal,
                open,
                broken: isBroken,
                locked: isLocked,
                paletteOverrides: doorPal,
                textureOverrides: doorTex,
              });
            }
          }
        }
      }
    }

    // Decals (Blood & Scorch)
    for (const dec of (state.decals || [])) {
      if (!isExpOrVis(dec.x, dec.y)) continue;
      const dMap = TileModelEngine.resolveMapping(dec.kind);
      const dBp = dMap ? TileModelEngine.get(dMap.tile_model_id) : null;
      if (dBp) {
        const visVal = visible[dec.y * w + dec.x] ? 1.0 : 0.45;
        appendTileBlueprintMesh(mb, dBp, mat4Translate(mat4Identity(), dec.x + 0.5, 0, dec.y + 0.5), visVal, {
          paletteOverrides: dMap.palette_overrides,
        });
      }
    }

    // Precompute per-building max visibility and footprint bounds so unified building roofs scale cleanly
    const buildingVisMap = new Map();
    const buildingBounds = new Map();
    if (buildingIds.length > 0) {
      for (let i = 0; i < buildingIds.length; i++) {
        const bid = buildingIds[i];
        if (bid === null || bid === undefined) continue;
        const bx = i % w;
        const by = (i - bx) / w;
        let bnd = buildingBounds.get(bid);
        if (!bnd) {
          bnd = { minX: bx, maxX: bx, minY: by, maxY: by };
          buildingBounds.set(bid, bnd);
        } else {
          if (bx < bnd.minX) bnd.minX = bx;
          if (bx > bnd.maxX) bnd.maxX = bx;
          if (by < bnd.minY) bnd.minY = by;
          if (by > bnd.maxY) bnd.maxY = by;
        }
        if (!visible[i] && !explored[i]) continue;
        const v = visible[i] ? 1.0 : 0.45;
        const prev = buildingVisMap.get(bid) || 0;
        if (v > prev) buildingVisMap.set(bid, v);
      }
    }

    // Decorative & structural procedural props (supports roof cutaway & footprint scaling by building_id)
    for (const prop of (state.props || [])) {
      const hasCutaway = prop.building_id !== null && prop.building_id !== undefined && !!prop.cutaway_role;
      let visVal = 0;
      if (hasCutaway && prop.cutaway_role === "roof") {
        visVal = buildingVisMap.get(prop.building_id) || 0;
        if (visVal <= 0) continue;
      } else {
        if (!isExpOrVis(prop.x, prop.y)) continue;
        visVal = visible[prop.y * w + prop.x] ? 1.0 : 0.45;
      }
      const pBp = TileModelEngine.get(prop.tile_model_id);
      if (!pBp) continue;
      let ox = pBp.footprint && pBp.footprint[0] > 1 ? prop.x + pBp.footprint[0] * 0.5 : prop.x + 0.5;
      let oz = pBp.footprint && pBp.footprint[1] > 1 ? prop.y + pBp.footprint[1] * 0.5 : prop.y + 0.5;
      let scaleX = 1.0;
      let scaleZ = 1.0;
      if (hasCutaway && prop.cutaway_role === "roof") {
        const bnd = buildingBounds.get(prop.building_id);
        if (bnd) {
          const bw = bnd.maxX - bnd.minX + 1;
          const bh = bnd.maxY - bnd.minY + 1;
          ox = (bnd.minX + bnd.maxX + 1) * 0.5;
          oz = (bnd.minY + bnd.maxY + 1) * 0.5;
          const baseW = (pBp.footprint && pBp.footprint[0]) ? pBp.footprint[0] : 1;
          const baseH = (pBp.footprint && pBp.footprint[1]) ? pBp.footprint[1] : 1;
          scaleX = Math.max(0.85, (bw - 0.55) / Math.max(1, baseW));
          scaleZ = Math.max(0.85, (bh - 0.55) / Math.max(1, baseH));
        }
      }
      const extinguished = Boolean(prop.extinguished);
      const propLightRadius = (typeof prop.light_radius === "number" && prop.light_radius > 0) ? prop.light_radius : 0;
      if (TileModelEngine.hasOscillation(pBp) || hasCutaway || prop.extinguishable || prop.distractible || propLightRadius > 0) {
        dynamicProps.push({
          x: ox,
          z: oz,
          vis: visVal,
          tileModelId: prop.tile_model_id,
          yawDeg: prop.yaw_deg || 0,
          paletteOverrides: prop.palette_overrides || {},
          phaseOffset: (prop.x * 13 + prop.y * 7) * 0.31,
          buildingId: prop.building_id ?? null,
          cutawayRole: prop.cutaway_role || null,
          extinguished,
          lightRadius: propLightRadius,
          scaleX,
          scaleZ,
        });
      } else {
        const pMat = mat4RotateY(mat4Translate(mat4Identity(), ox, 0, oz), (prop.yaw_deg || 0) * DEG2RAD);
        const le = appendTileBlueprintMesh(mb, pBp, pMat, visVal, {
          paletteOverrides: prop.palette_overrides || {},
          extinguished,
        });
        if (le && !extinguished) staticLights.push(le);
      }
    }

    // Highlight road / zone exit portals cleanly on the ground (strictly gated by visibility/exploration)
    if ((state.zone_id === "World" || state.zone_id === "Village" || state.zone_id === "Dungeon") && Array.isArray(state.portals)) {
      for (const pt of state.portals) {
        let anySeen = false;
        for (let py = pt.y; py < pt.y + pt.h && !anySeen; py++) {
          for (let px = pt.x; px < pt.x + pt.w; px++) {
            if (isExpOrVis(px, py)) {
              anySeen = true;
              break;
            }
          }
        }
        if (!anySeen) continue;
        mb.visState = 1.0;
        mb.surfaceClass = SURF_ENV;
        mb.texId = TEX_NONE;
        mb.addFlatRect(pt.x + 0.08, 0.016, pt.y + 0.08, pt.x + pt.w - 0.08, pt.y + pt.h - 0.08, [196, 158, 78]);
        mb.addFlatRect(pt.x + 0.24, 0.022, pt.y + 0.24, pt.x + pt.w - 0.24, pt.y + pt.h - 0.24, [238, 202, 114]);
      }
    }

    // 3D Floor Loot Props (single-source ItemModelBlueprint or Quaternius 3D weapon)
    const groundGltfDraws = [];
    for (const g of (state.ground_items || [])) {
      if (!isExpOrVis(g.x, g.y)) continue;
      const visVal = visible[g.y * w + g.x] ? 1.0 : 0.45;
      const mat = mat4RotateY(mat4Translate(mat4Identity(), g.x + 0.5, 0.08, g.y + 0.5), tileHash(g.x, g.y) * 2.5);
      if (window.QuaterniusAssets && window.QuaterniusAssets.hasWeaponModel(g.item)) {
        const wDraws = window.QuaterniusAssets.buildWeaponDraw(g.item, mat, "ground", visVal);
        if (wDraws) groundGltfDraws.push(...wDraws);
      } else if (window.ItemIconBaker) {
        window.ItemIconBaker.appendItemBlueprintMesh(mb, mat, g.item, "ground", {
          visState: visVal,
          lights: staticLights,
        });
      }
    }

    return { verts: new Float32Array(mb.verts), dynamicProps, staticLights, hingedDoors, groundGltfDraws };
  }

  // Per-door swing tracker (presentation only; passability follows the core `open` flag immediately).
  const DoorSwing = {
    durationMs: 420,
    zoneKey: "",
    doors: new Map(),
    syncZone(key) {
      if (key !== this.zoneKey) {
        this.zoneKey = key;
        this.doors.clear();
      }
    },
    progress(doorId, open, nowMs) {
      const target = open ? 1 : 0;
      let entry = this.doors.get(doorId);
      if (!entry) {
        entry = { value: target, target, lastMs: nowMs };
        this.doors.set(doorId, entry);
      }
      const dt = Math.max(0, Math.min(100, nowMs - entry.lastMs));
      entry.lastMs = nowMs;
      entry.target = target;
      const stepAmount = dt / this.durationMs;
      entry.value = entry.value < target
        ? Math.min(target, entry.value + stepAmount)
        : Math.max(target, entry.value - stepAmount);
      return entry.value;
    },

    isAnimating() {
      for (const entry of this.doors.values()) {
        if (entry.value !== entry.target) return true;
      }
      return false;
    },
  };

  // Topology-driven eligibility & weapon metrics for integrating SwordplaySolver into the main 3D game
  function resolveActorSwordplaySpec(actor, qAssets, solver, idleHeight) {
    if (!actor || !qAssets || !solver) return null;
    const entry = qAssets.getActorEntry(actor);
    const gltfModel = qAssets.getActorModel(actor);
    if (!entry || !entry.attach_weapons || !gltfModel || !gltfModel.skin) return null;
    const rig = solver.analyzeSkinnedRig(gltfModel);
    if (!rig || !rig.spine || !rig.mainArm || !rig.offArm || !rig.mainLeg || !rig.leadLeg) return null;

    const mh = actor.visual_main_hand || null;
    const oh = actor.visual_off_hand || null;
    const attackStyle = (mh && mh.attack_style) || actor.attack_style || "unarmed";
    const isArchery = attackStyle === "bow_2h";
    const baker = (typeof window !== "undefined" && window.ItemIconBaker) ? window.ItemIconBaker : null;
    const mhBp = (mh && baker) ? baker.getItemBlueprint(mh) : null;
    const bowstring = (mhBp && mhBp.bowstring) ? mhBp.bowstring : null;
    const bowRestNockZ = (mhBp && Array.isArray(mhBp.offhand_grip_anchor)) ? mhBp.offhand_grip_anchor[2] : undefined;
    const bowMaxDraw = (bowstring && typeof bowstring.max_draw === "number") ? bowstring.max_draw : undefined;

    const baseH = idleHeight || 1.7;
    const scale = entry.use_native_scale
      ? (actor.model_scale || 1.0) * (entry.scale_mult || 1.0)
      : (baseH * (actor.model_scale || 1.0) * (entry.scale_mult || 1.0)) / Math.max(0.1, gltfModel.height || 1.7);

    const isThrust = attackStyle === "thrust_1h" || attackStyle === "thrust_2h";
    const isBludgeon = attackStyle === "bludgeon_1h" || attackStyle === "bludgeon_2h";
    const vLen = (mh && typeof mh.visual_length === "number" && mh.visual_length > 0.05) ? mh.visual_length : 0;
    const tipY = isArchery
      ? ((mhBp && Array.isArray(mhBp.tip_anchor)) ? mhBp.tip_anchor[2] : 0.42)
      : (vLen > 0 ? vLen : (attackStyle === "unarmed" ? 0.12 : 0.85));
    const contactY = vLen > 0
      ? vLen * (isThrust ? 0.92 : isBludgeon ? 0.78 : 0.74)
      : (attackStyle === "unarmed" ? 0.06 : 0.64);
    const hasOffhand = Boolean(oh);
    const offhandIsShield = Boolean(oh && oh.hand_slot === "OffHand");
    const hasCloak = Boolean(actor.visual_cloak);

    return {
      entry,
      gltfModel,
      rig,
      scale,
      attackStyle,
      tipY,
      contactY,
      hasOffhand,
      offhandIsShield,
      hasCloak,
      isArchery,
      bowstring,
      bowRestNockZ,
      bowMaxDraw,
    };
  }

  // Dynamic V-shaped bowstring + nocked arrow rendered directly from blueprint geometry & live solver pose
  function appendArcheryProps(mb, modelMat, pose, itemView, visState) {
    if (!pose || !pose.archery) return;
    const arch = pose.archery;
    const baker = (typeof window !== "undefined" && window.ItemIconBaker) ? window.ItemIconBaker : null;
    const bp = (itemView && baker) ? baker.getItemBlueprint(itemView) : null;
    const stringSpec = (bp && bp.bowstring) ? bp.bowstring : {
      top: [0, 0.56, -0.18],
      bottom: [0, -0.56, -0.18],
      radius: 0.012,
      max_draw: 0.52,
      material_role: "trim",
    };
    const restNock = (bp && Array.isArray(bp.offhand_grip_anchor)) ? bp.offhand_grip_anchor : [0, 0, -0.18];
    const maxDraw = typeof stringSpec.max_draw === "number" ? stringSpec.max_draw : 0.52;
    const draw = typeof arch.draw === "number" ? arch.draw : 0;
    const bowWorld = mat4Mul(modelMat, arch.bowMat);
    const scaleNorm = vecLength([bowWorld[0], bowWorld[1], bowWorld[2]]) || 1;
    const nockLocalBow = [restNock[0], restNock[1], restNock[2] - maxDraw * draw];
    const nockW = transformVec3(bowWorld, nockLocalBow[0], nockLocalBow[1], nockLocalBow[2]);
    const stringMat = (bp && baker)
      ? baker.resolvePartMaterial(bp, { material_role: stringSpec.material_role || "trim" }, itemView, false, 0)
      : { rgb: [222, 214, 194], metal: 0.05, surfClass: SURF_PROP };

    const prevSurf = mb.surfaceClass;
    const prevVis = mb.visState;
    mb.visState = visState;
    mb.surfaceClass = stringMat.surfClass !== undefined ? stringMat.surfClass : SURF_PROP;

    const addSeg = (pA, pB, r, col, metal) => {
      const d = [pB[0] - pA[0], pB[1] - pA[1], pB[2] - pA[2]];
      const len = vecLength(d);
      if (len < 1e-5) return;
      const y = [d[0] / len, d[1] / len, d[2] / len];
      const upRef = Math.abs(y[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0];
      const x = vecNormalize(vecCross(upRef, y));
      const z = vecCross(x, y);
      const m = [x[0], x[1], x[2], 0, y[0], y[1], y[2], 0, z[0], z[1], z[2], 0, pA[0], pA[1], pA[2], 1];
      mb.addFrustum(m, r * 2, r * 2, r * 2, r * 2, len, 4, col, metal);
    };

    const strR = Math.max(0.008, (stringSpec.radius || 0.012) * scaleNorm);
    for (const endLocal of [stringSpec.top, stringSpec.bottom]) {
      const endW = transformVec3(bowWorld, endLocal[0], endLocal[1], endLocal[2]);
      addSeg(nockW, endW, strR, stringMat.rgb, stringMat.metal || 0.0);
    }

    if (arch.arrowVisible) {
      const fwdW = vecNormalize([bowWorld[8], bowWorld[9], bowWorld[10]]);
      const upRef = Math.abs(fwdW[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0];
      const rightW = vecNormalize(vecCross(upRef, fwdW));
      const upW = vecCross(fwdW, rightW);
      const arrowLen = Math.max(0.68, Math.abs(restNock[2]) + maxDraw + 0.24) * scaleNorm;
      const shaftR = 0.018 * scaleNorm;
      const arrowMat = [
        rightW[0], rightW[1], rightW[2], 0,
        fwdW[0], fwdW[1], fwdW[2], 0,
        upW[0], upW[1], upW[2], 0,
        nockW[0], nockW[1], nockW[2], 1,
      ];
      mb.surfaceClass = SURF_PROP;
      // Shaft
      mb.addFrustum(arrowMat, shaftR * 2, shaftR * 2, shaftR * 2, shaftR * 2, arrowLen * 0.86, 4, [156, 118, 74], 0.0);
      // Bodkin arrowhead protruding past grip
      mb.addCone(mat4Translate(arrowMat, 0, arrowLen * 0.86, 0), shaftR * 2.5, shaftR * 1.9, arrowLen * 0.16, 4, [215, 224, 238], 0.72);
      // Pale fletching at nock
      mb.addFrustum(mat4Translate(arrowMat, 0, arrowLen * 0.03, 0), shaftR * 3.4, shaftR * 0.8, shaftR * 1.6, shaftR * 0.7, arrowLen * 0.16, 4, [242, 236, 214], 0.0);
    }

    mb.surfaceClass = prevSurf;
    mb.visState = prevVis;
  }

  function resolveVictimZoneTargetY(victim, zone, qAssets, solver, attackerModel, attackerScale) {
    if (!victim || !attackerModel) return undefined;
    const zKey = zone === "high" || zone === "low" ? zone : "mid";
    const vbp = ModelEngine.get(victim.model_id);
    const vIdleH = vbp ? vbp.idleHeight : 1.7;
    let oppWorldY;

    if (qAssets && qAssets.isReady()) {
      const vEntry = qAssets.getActorEntry(victim);
      const vModel = qAssets.getActorModel(victim);
      if (vEntry && vModel) {
        const vScale = vEntry.use_native_scale
          ? (victim.model_scale || 1.0) * (vEntry.scale_mult || 1.0)
          : (vIdleH * (victim.model_scale || 1.0) * (vEntry.scale_mult || 1.0)) / Math.max(0.1, vModel.height || 1.7);
        if (vEntry.attach_weapons && vModel.skin && solver) {
          const vRig = solver.analyzeSkinnedRig(vModel);
          if (vRig && vRig.bodyZones && vRig.bodyZones[zKey]) {
            oppWorldY = (vRig.bodyZones[zKey].y - (vModel.minY || 0)) * vScale;
          }
        }
        if (oppWorldY === undefined) {
          const vWorldH = Math.max(0.32, (vModel.height || vIdleH) * vScale);
          const ratio = zKey === "high" ? 0.84 : zKey === "low" ? 0.28 : 0.56;
          oppWorldY = vWorldH * ratio;
        }
      }
    }

    if (oppWorldY === undefined) {
      const vWorldH = Math.max(0.32, vIdleH * (victim.model_scale || 1.0));
      const ratio = zKey === "high" ? 0.84 : zKey === "low" ? 0.28 : 0.56;
      oppWorldY = vWorldH * ratio;
    }

    return oppWorldY / Math.max(0.2, attackerScale) + (attackerModel.minY || 0);
  }

  function appendMainGameSwordplayVfx(mb, solver, gltfModel, modelMat, pose, poseOpts, visState) {
    if (!pose || !solver || !poseOpts || poseOpts.mode !== "attack") return;
    if (poseOpts.attackStyle === "bow_2h") return;
    const u = poseOpts.progress || 0;
    const hitT = pose.hitT || 0.46;
    const style = poseOpts.attackStyle || "slash_1h";
    const isThrust = style === "thrust_1h" || style === "thrust_2h" || style === "unarmed";
    const sweepStart = isThrust ? (hitT - 0.16) : (hitT - 0.12);

    if (u >= sweepStart && u <= hitT + 0.20) {
      mb.visState = visState;
      mb.surfaceClass = SURF_EMISSIVE;
      if (isThrust && pose.weaponTipLocal && pose.weaponGripLocal) {
        const tipW = transformVec3(modelMat, ...pose.weaponTipLocal);
        const gripW = transformVec3(modelMat, ...pose.weaponGripLocal);
        const axis = vecNormalize([tipW[0] - gripW[0], tipW[1] - gripW[1], tipW[2] - gripW[2]]);
        const streakLen = style === "thrust_2h" ? 0.50 : 0.28;
        const segs = 5;
        for (let i = 0; i < segs; i++) {
          const f0 = i / segs;
          const f1 = (i + 1) / segs;
          const c0 = [tipW[0] - axis[0] * (1 - f0) * streakLen, tipW[1] - axis[1] * (1 - f0) * streakLen, tipW[2] - axis[2] * (1 - f0) * streakLen];
          const c1 = [tipW[0] - axis[0] * (1 - f1) * streakLen, tipW[1] - axis[1] * (1 - f1) * streakLen, tipW[2] - axis[2] * (1 - f1) * streakLen];
          const h0 = 0.020 + f0 * 0.032;
          const h1 = 0.020 + f1 * 0.032;
          const col = f1 > 0.72 ? [255, 248, 210] : f1 > 0.40 ? [250, 192, 96] : [198, 114, 58];
          mb.pushQuad([c0[0], c0[1] - h0, c0[2]], [c1[0], c1[1] - h1, c1[2]], [c1[0], c1[1] + h1, c1[2]], [c0[0], c0[1] + h0, c0[2]], col, 0.0);
          mb.pushQuad([c0[0], c0[1] + h0, c0[2]], [c1[0], c1[1] + h1, c1[2]], [c1[0], c1[1] - h1, c1[2]], [c0[0], c0[1] - h0, c0[2]], col, 0.0);
          mb.pushQuad([c0[0], c0[1], c0[2] - h0], [c1[0], c1[1], c1[2] - h1], [c1[0], c1[1], c1[2] + h1], [c0[0], c0[1], c0[2] + h0], col, 0.0);
          mb.pushQuad([c0[0], c0[1], c0[2] + h0], [c1[0], c1[1], c1[2] + h1], [c1[0], c1[1], c1[2] - h1], [c0[0], c0[1], c0[2] - h0], col, 0.0);
        }
      } else {
        const trailTips = [];
        const trailInner = [];
        const samples = 10;
        const span = 0.095;
        for (let s = samples; s >= 0; s--) {
          const su = Math.max(sweepStart, u - (s / samples) * span);
          const sp = solver.evaluateFighterPose(gltfModel, { ...poseOpts, progress: su });
          if (sp && sp.weaponTipLocal && sp.weaponContactLocal) {
            const tipW = transformVec3(modelMat, ...sp.weaponTipLocal);
            const midBlade = [
              sp.weaponContactLocal[0] * 0.55 + sp.weaponTipLocal[0] * 0.45,
              sp.weaponContactLocal[1] * 0.55 + sp.weaponTipLocal[1] * 0.45,
              sp.weaponContactLocal[2] * 0.55 + sp.weaponTipLocal[2] * 0.45,
            ];
            trailTips.push(tipW);
            trailInner.push(transformVec3(modelMat, ...midBlade));
          }
        }
        if (trailTips.length >= 2) {
          for (let i = 0; i < trailTips.length - 1; i++) {
            const fade = (i + 1) / (trailTips.length - 1);
            const col = fade > 0.72 ? [255, 246, 206] : fade > 0.40 ? [248, 186, 92] : [192, 108, 56];
            mb.pushQuad(trailInner[i], trailInner[i + 1], trailTips[i + 1], trailTips[i], col, 0.0);
            mb.pushQuad(trailTips[i], trailTips[i + 1], trailInner[i + 1], trailInner[i], col, 0.0);
          }
        }
      }
    }

    if (u >= hitT - 0.04 && u <= hitT + 0.16 && pose.weaponContactLocal) {
      const contactW = transformVec3(modelMat, ...pose.weaponContactLocal);
      const isBlock = Boolean(poseOpts.targetBlocked);
      const p = (u - (hitT - 0.04)) / 0.20;
      const spread = 0.05 + p * (isBlock ? 0.22 : 0.14);
      const sz = Math.max(0.018, 0.046 * (1.0 - p * 0.58));
      mb.visState = visState;
      mb.surfaceClass = SURF_EMISSIVE;
      const coreCol = isBlock ? [188, 232, 255] : [255, 246, 205];
      mb.addEllipsoid(mat4Translate(mat4Identity(), ...contactW), sz * 1.3, sz * 1.3, sz * 1.3, 5, coreCol, 0.0);
      const dirs = [
        [1, 0.5, 0.4], [-1, 0.4, 0.3], [0.4, 1.0, -0.3], [-0.5, -0.4, 0.7],
        [0.7, -0.4, -0.5], [-0.4, 0.8, 0.5],
      ];
      for (let i = 0; i < dirs.length; i++) {
        const d = dirs[i];
        const col = isBlock
          ? (i % 2 === 0 ? [176, 224, 255] : [255, 245, 196])
          : (i % 2 === 0 ? [255, 226, 134] : [235, 76, 56]);
        mb.addEllipsoid(
          mat4Translate(mat4Identity(), contactW[0] + d[0] * spread, contactW[1] + d[1] * spread, contactW[2] + d[2] * spread),
          sz * 0.75, sz * 0.75, sz * 0.75, 4, col, 0.0
        );
      }
    }
  }

  function drawFlyingArrow(mb, sx, sy, sz, ex, ey, ez, ft, visState) {
    const px = sx + (ex - sx) * ft;
    const py = sy + (ey - sy) * ft + Math.sin(ft * Math.PI) * 0.25;
    const pz = sz + (ez - sz) * ft;
    const vdx = ex - sx;
    const vdy = (ey - sy) + Math.cos(ft * Math.PI) * Math.PI * 0.25;
    const vdz = ez - sz;
    const vlen = Math.hypot(vdx, vdy, vdz) || 1;
    const fwd = [vdx / vlen, vdy / vlen, vdz / vlen];
    const upRef = Math.abs(fwd[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0];
    const right = vecNormalize(vecCross(upRef, fwd));
    const up = vecCross(fwd, right);
    const arrowMat = [
      right[0], right[1], right[2], 0,
      fwd[0], fwd[1], fwd[2], 0,
      up[0], up[1], up[2], 0,
      px, py, pz, 1,
    ];
    mb.visState = visState;
    mb.surfaceClass = SURF_EMISSIVE;
    mb.texId = TEX_NONE;
    // Shaft
    mb.addFrustum(mat4Translate(arrowMat, 0, -0.35, 0), 0.022, 0.022, 0.022, 0.022, 0.62, 4, [156, 118, 74], 0.0);
    // Tip
    mb.addCone(mat4Translate(arrowMat, 0, 0.27, 0), 0.052, 0.038, 0.16, 4, [215, 224, 238], 0.0);
    // Fletching
    mb.addFrustum(mat4Translate(arrowMat, 0, -0.44, 0), 0.068, 0.018, 0.028, 0.016, 0.14, 4, [242, 236, 214], 0.0);
    // Motion tracer
    mb.addFrustum(mat4Translate(arrowMat, 0, -0.92, 0), 0.012, 0.012, 0.03, 0.03, 0.5, 4, [255, 240, 180], 0.0);
  }

  function buildDynamicScene(state, envData, hoverTile, displayTick, animOverrides, mouseIntent, liveDeathIds, showVisionCones, activeNoiseWaves, waveNowMs, activeProjectiles, spellPreviewTiles, spellPreviewOverchannel, channelHoverMode, spellOrigin, spellForce, spellMaxReach, spellOutOfReach, spellUnformed, spellKineticPreview) {
    const mb = new MeshBuilder();
    const w = state.width;
    const h = state.height;
    const tiles = state.tiles;
    const visible = state.visible;
    const explored = state.explored || [];
    const p = state.actors.find((a) => a.is_player);
    const curTick = (displayTick !== undefined && displayTick !== null) ? displayTick : (state.world_tick || 0);
    const timeSec = curTick * 0.01;
    const overrides = animOverrides || {};
    const collectedLights = [...((envData && envData.staticLights) || [])];
    if (window.RagdollPhysics) {
      window.RagdollPhysics.syncZone(state);
    }

    const isSolidAt = (tx, ty) => {
      if (tx < 0 || ty < 0 || tx >= w || ty >= h) return true;
      const t = tiles[ty * w + tx];
      return t === "Wall" || t === "Pillar" || t === "PropSolid" || (typeof t === "object" && t.LinkedDoor && !t.LinkedDoor.open);
    };

    let activeBuildingId = null;
    if (p && Array.isArray(state.building_ids)) {
      for (let dy = 0; dy < p.h && activeBuildingId === null; dy++) {
        for (let dx = 0; dx < p.w && activeBuildingId === null; dx++) {
          const bid = state.building_ids[(p.y + dy) * w + (p.x + dx)];
          if (bid !== null && bid !== undefined) activeBuildingId = bid;
        }
      }
    }

    // Smooth daylight fill when outdoors in the Frontier/World village/road, fading into torchlight inside dungeons
    if (state.zone_id === "World" && p && state.is_outdoor && activeBuildingId === null) {
      collectedLights.push({
        x: p.x + p.w * 0.5,
        y: 5.5,
        z: p.y + p.h * 0.5,
        radius: 22.0,
        rgb: [255, 242, 210],
        flicker: 0.0,
        pulse_hz: 0.0,
        phase: 0.0,
      });
    } else if (state.zone_id === "Frontier" && p && p.y >= 32 && activeBuildingId === null) {
      const outdoorBlend = Math.min(1.0, Math.max(0.0, (p.y - 31) / 4.0));
      if (outdoorBlend > 0.05) {
        collectedLights.push({
          x: p.x + p.w * 0.5,
          y: 4.5,
          z: p.y + p.h * 0.5,
          radius: 13.0 + outdoorBlend * 8.0,
          rgb: [255, 240, 206],
          flicker: 0.0,
          pulse_hz: 0.0,
          phase: 0.0,
        });
      }
    }

    // Foreground roof cutaway set: hides the roof of any building the player is inside
    // OR any foreground building roof occluding the player or active combat behind it.
    const cutawayRoofIds = new Set();
    if (activeBuildingId !== null) cutawayRoofIds.add(activeBuildingId);
    const focusActors = [];
    if (p && p.alive) focusActors.push(p);
    for (const a of (state.actors || [])) {
      if (!a.is_player && a.alive && a.disposition === "Hostile" && a.alert_state === "Alerted") {
        focusActors.push(a);
      }
    }
    for (const dp of ((envData && envData.dynamicProps) || [])) {
      if (dp.cutawayRole !== "roof" || dp.buildingId === null || dp.buildingId === undefined) continue;
      for (const fa of focusActors) {
        const fcx = fa.x + fa.w * 0.5;
        const fcz = fa.y + fa.h * 0.5;
        const dist = Math.hypot(dp.x - fcx, dp.z - fcz);
        // Isometric camera sits at (+X, +Z), so roofs with dp.x/dp.z >= actor sit in foreground
        if (dist <= 7.0 && dp.x + 2.5 >= fcx && dp.z + 2.5 >= fcz) {
          cutawayRoofIds.add(dp.buildingId);
          break;
        }
      }
    }

    // 1. Dynamic / Oscillating / Building-Cutaway Procedural Props
    for (const dp of ((envData && envData.dynamicProps) || [])) {
      if (dp.cutawayRole === "roof" && dp.buildingId !== null && cutawayRoofIds.has(dp.buildingId)) {
        continue;
      }
      const bp = TileModelEngine.get(dp.tileModelId);
      if (!bp) continue;
      let dpMat = mat4Translate(mat4Identity(), dp.x, 0, dp.z);
      if (dp.yawDeg) dpMat = mat4RotateY(dpMat, dp.yawDeg * DEG2RAD);
      if ((dp.scaleX && dp.scaleX !== 1.0) || (dp.scaleZ && dp.scaleZ !== 1.0)) {
        dpMat = mat4Scale(dpMat, dp.scaleX || 1.0, 1.0, dp.scaleZ || 1.0);
      }
      const le = appendTileBlueprintMesh(mb, bp, dpMat, dp.vis, {
        timeSec,
        phaseOffset: dp.phaseOffset || 0,
        paletteOverrides: dp.paletteOverrides,
        extinguished: Boolean(dp.extinguished),
      });
      if (!dp.extinguished && dp.vis >= 0.7) {
        if (le) {
          if (dp.lightRadius > 0) le.radius = dp.lightRadius;
          collectedLights.push(le);
        } else if (dp.lightRadius > 0) {
          collectedLights.push({
            x: dp.x,
            y: 1.45,
            z: dp.z,
            radius: dp.lightRadius,
            rgb: [255, 214, 148],
            flicker: 0.06,
            pulse_hz: 2.2,
            phase: dp.phaseOffset || 0,
          });
        }
      }
    }

    // 1b. Hinged doors ease between closed/open poses; destroyed doors render as broken frames + splintered rubble
    const nowMs = (typeof performance !== "undefined" && performance.now) ? performance.now() : Date.now();
    const macroKey = state.world_map ? `${state.world_map.current_x},${state.world_map.current_y}` : "";
    DoorSwing.syncZone(`${state.seed}:${state.zone_id}:${macroKey}:${w}x${h}`);
    for (const door of ((envData && envData.hingedDoors) || [])) {
      const bp = TileModelEngine.get(door.tileModelId);
      if (!bp) continue;
      if (door.broken) {
        const mats = bp.materials || {};
        const jambCol = (mats.jamb && mats.jamb.rgb) || [88, 94, 108];
        const woodCol = (mats.wood && mats.wood.rgb) || [142, 92, 52];
        const ironCol = (mats.iron && mats.iron.rgb) || [152, 160, 174];
        mb.visState = door.vis;
        mb.surfaceClass = SURF_ENV;
        mb.texId = TEX_NONE;
        // Left & right standing jamb posts (intact frame, no swung leaves)
        for (const sx of [-0.96, 0.96]) {
          const jMat = mat4Mul(door.mat, mat4Translate(mat4Identity(), sx, 0.0, 0.0));
          mb.addTaperedBox(jMat, 0.12, 0.26, 0.10, 0.24, 1.38, 0.0, jambCol, 0.05);
          // Jagged splinter stub clinging to the hinge post
          const stubX = sx < 0 ? sx + 0.11 : sx - 0.11;
          const stubRot = sx < 0 ? 0.14 : -0.18;
          const sMat = mat4Mul(door.mat, mat4RotateZ(mat4Translate(mat4Identity(), stubX, 0.02, 0.02), stubRot));
          mb.addTaperedBox(sMat, 0.18, 0.12, 0.09, 0.08, 0.42, 0.0, woodCol, 0.0);
        }
        // Fallen splintered planks & bent iron strap on the threshold floor
        const debris = [
          [-0.44, 0.03, 0.28, 0.35, 0.62, 0.12, 0.04, woodCol, 0.0],
          [0.36, 0.03, -0.24, -0.48, 0.54, 0.11, 0.04, woodCol, 0.0],
          [0.08, 0.035, 0.42, 0.92, 0.40, 0.08, 0.035, woodCol, 0.0],
          [-0.18, 0.04, -0.36, -1.15, 0.36, 0.09, 0.03, ironCol, 0.7],
        ];
        for (const [dx, dy, dz, yaw, lw, ld, lh, col, metal] of debris) {
          const dMat = mat4Mul(door.mat, mat4RotateY(mat4Translate(mat4Identity(), dx, dy, dz), yaw));
          mb.addTaperedBox(dMat, lw, ld, lw * 0.92, ld * 0.92, lh, 0.0, col, metal);
        }
        continue;
      }
      const t = DoorSwing.progress(door.doorId, door.open, nowMs);
      appendTileBlueprintMesh(mb, bp, door.mat, door.vis, {
        stateName: door.open ? "open" : "closed",
        stateBlend: { from: "closed", to: "open", t },
        paletteOverrides: door.paletteOverrides,
        textureOverrides: door.textureOverrides,
      });
      if (door.locked && !door.open && door.vis >= 0.7) {
        const pulse = 0.75 + 0.25 * Math.sin(nowMs * 0.005 + door.doorId);
        collectedLights.push({
          x: door.mat[12],
          y: 0.92,
          z: door.mat[14],
          rgb: [Math.round(242 * pulse), Math.round(184 * pulse), Math.round(64 * pulse)],
          radius: 1.35,
          flicker: 0.0,
        });
      }
    }

    // 1c. Static Quaternius .gltf Architecture, Props & Nature (only when procedural props are absent)
    const staticGltfDraws = [];
    if (
      Array.isArray(state.static_meshes)
      && state.static_meshes.length > 0
      && !(Array.isArray(state.props) && state.props.length > 0)
      && window.QuaterniusAssets
    ) {
      const doorOpenMap = new Map();
      for (let i = 0; i < tiles.length; i++) {
        const t = tiles[i];
        if (t && typeof t === "object" && t.LinkedDoor) {
          doorOpenMap.set(t.LinkedDoor.door_id, !!t.LinkedDoor.open);
        }
      }
      const exploredArr = state.explored || [];
      for (const m of state.static_meshes) {
        const tx = Math.max(0, Math.min(w - 1, Math.floor(m.x)));
        const tz = Math.max(0, Math.min(h - 1, Math.floor(m.z)));
        const tidx = tz * w + tx;
        const isVis = !!visible[tidx];
        const isExp = !!exploredArr[tidx];
        if (!isVis && !isExp) continue;
        const visVal = isVis ? 1.0 : 0.45;

        if (m.light_rgb && m.light_radius && visVal >= 0.7) {
          const off = m.light_offset || [0, 0.4, 0.5];
          collectedLights.push({
            x: m.x + off[0],
            y: m.y + off[1],
            z: m.z + off[2],
            radius: m.light_radius,
            rgb: m.light_rgb,
            flicker: 0.08,
            pulse_hz: 2.2,
            phase: (m.x * 0.7 + m.z * 0.3),
          });
        }

        let scaleYMult = 1.0;
        if (activeBuildingId !== null && m.building_id === activeBuildingId) {
          if (m.cutaway_role === "roof") continue;
          if (m.cutaway_role === "front_wall") {
            if (m.light_rgb) continue;
            scaleYMult = 0.11;
          }
        }

        let extraRotYDeg = 0;
        if (m.cutaway_role === "door_leaf" && m.door_id !== null && m.door_id !== undefined) {
          const isOpen = !!doorOpenMap.get(m.door_id);
          const swingT = DoorSwing.progress(m.door_id, isOpen, nowMs);
          extraRotYDeg = swingT * (m.hinge_swing_deg || 0);
        }

        const draws = window.QuaterniusAssets.buildStaticMeshDraws(m, visVal, {
          scaleYMult,
          extraRotYDeg,
          allowOcclusion: true,
        });
        if (draws && draws.length > 0) {
          staticGltfDraws.push(...draws);
        }
      }
    }

    // 1b. Dynamic point lights from glowing tile hazards and active channeling casters
    if (Array.isArray(state.tile_hazards)) {
      for (const hz of state.tile_hazards) {
        if (!hz || !(hz.light_radius > 0)) continue;
        const hIdx = hz.y * w + hz.x;
        if (visible && !visible[hIdx]) continue;
        const hex = String(hz.color_hex || "#ff6b2b").replace("#", "");
        const cr = parseInt(hex.slice(0, 2), 16) || 255;
        const cg = parseInt(hex.slice(2, 4), 16) || 115;
        const cb = parseInt(hex.slice(4, 6), 16) || 42;
        collectedLights.push({
          x: hz.x + 0.5,
          y: 0.45,
          z: hz.y + 0.5,
          radius: hz.light_radius,
          rgb: [cr, cg, cb],
          flicker: 0.16,
          pulse_hz: 6.5,
          phase: hz.x * 1.13 + hz.y * 0.77,
        });
      }
    }
    if (Array.isArray(state.actors)) {
      for (const a of state.actors) {
        if (!a || !a.alive || !a.channeling) continue;
        const hex = String(a.channeling_color || "#ffae42").replace("#", "");
        const cr = parseInt(hex.slice(0, 2), 16) || 255;
        const cg = parseInt(hex.slice(2, 4), 16) || 170;
        const cb = parseInt(hex.slice(4, 6), 16) || 66;
        const tier = Math.max(1, a.channeling_tier || 1);
        collectedLights.push({
          x: a.x + a.w * 0.5,
          y: 1.15,
          z: a.y + a.h * 0.5,
          radius: 4.5 + tier * 1.4,
          rgb: [cr, cg, cb],
          flicker: 0.14 + tier * 0.03,
          pulse_hz: 5.0 + tier * 1.5,
          phase: a.id * 0.9,
        });
      }
    }

    // 2. Soft Guard Vision Cones (gated by Sneak or Shift/Alt) & Telegraph Danger Zones
    // Natural shadow tiles are rendered directly as cool, darkened flagstones in buildStaticEnvironment.
    const addFloorBrackets = (fx, fz, fw, fh, col, b = 0.06, leg = 0.28, yOff = 0.03) => {
      const x0 = fx + 0.05, x1 = fx + fw - 0.05;
      const z0 = fz + 0.05, z1 = fz + fh - 0.05;
      const t = Math.min(leg, (x1 - x0) * 0.36, (z1 - z0) * 0.36);
      mb.addFlatRect(x0, yOff, z0, x0 + t, z0 + b, col);
      mb.addFlatRect(x0, yOff, z0, x0 + b, z0 + t, col);
      mb.addFlatRect(x1 - t, yOff, z0, x1, z0 + b, col);
      mb.addFlatRect(x1 - b, yOff, z0, x1, z0 + t, col);
      mb.addFlatRect(x0, yOff, z1 - b, x0 + t, z1, col);
      mb.addFlatRect(x0, yOff, z1 - t, x0 + b, z1, col);
      mb.addFlatRect(x1 - t, yOff, z1 - b, x1, z1, col);
      mb.addFlatRect(x1 - b, yOff, z1 - t, x1, z1, col);
    };

    mb.visState = 1.0;
    mb.surfaceClass = SURF_EMISSIVE;
    if (
      hoverTile
      && Array.isArray(state.shadow_tiles)
      && state.visible
      && hoverTile.x >= 0 && hoverTile.y >= 0
      && hoverTile.x < w && hoverTile.y < h
    ) {
      const hIdx = hoverTile.y * w + hoverTile.x;
      if (state.shadow_tiles[hIdx] && state.visible[hIdx]) {
        addFloorBrackets(hoverTile.x, hoverTile.y, 1, 1, [118, 138, 214], 0.055, 0.28, 0.026);
      }
    }

    const pForCones = state.actors.find((a) => a.is_player);
    const isStealth = Boolean(pForCones && pForCones.stealth_active);
    const waves = Array.isArray(activeNoiseWaves) ? activeNoiseWaves : [];
    const curNowMs = (waveNowMs !== undefined && waveNowMs !== null) ? waveNowMs : nowMs;
    const hasActiveWaves = waves.length > 0;
    const hasDistractionWave = waves.some((wv) => Boolean(wv.isDistraction));
    const showNoise = Boolean(isStealth || hasDistractionWave || waves.some((wv) => wv.triggeredStealthBreak));
    const shouldShowCones = Boolean(showVisionCones || showNoise);
    if (shouldShowCones) {
      const edgeW = 0.05;
      const coneFillCol = [212, 162, 66];
      const coneEdgeCol = [232, 182, 82];
      const hearEdgeCol = [156, 174, 198];
      const visionSet = new Set();
      const visionTiles = [];
      const hearingSet = new Set();
      const hearingTiles = [];
      for (const a of state.actors) {
        if (!a.alive) continue;
        // Hide amber stealth vision cone once an actor is ALERT (!) so red telegraphs own the floor in combat
        if (a.alert_state !== "Alerted" && Array.isArray(a.vision_cone_tiles)) {
          for (const [tx, ty] of a.vision_cone_tiles) {
            if (state.visible && !state.visible[ty * w + tx]) continue;
            const key = `${tx},${ty}`;
            if (!visionSet.has(key)) {
              visionSet.add(key);
              visionTiles.push([tx, ty]);
            }
          }
        }
        if (showNoise && Array.isArray(a.hearing_range_tiles)) {
          for (const [tx, ty] of a.hearing_range_tiles) {
            if (state.visible && !state.visible[ty * w + tx]) continue;
            const key = `${tx},${ty}`;
            if (!hearingSet.has(key)) {
              hearingSet.add(key);
              hearingTiles.push([tx, ty]);
            }
          }
        }
      }
      if (visionTiles.length > 0) {
        // Directional sight cones: soft Bayer-dithered amber fill + crisp amber outer perimeter
        mb.texId = TEX_DITHER_OVERLAY;
        for (const [tx, ty] of visionTiles) {
          mb.addFlatRect(tx + 0.02, 0.016, ty + 0.02, tx + 0.98, ty + 0.98, coneFillCol);
        }
        mb.texId = TEX_NONE;
        for (const [tx, ty] of visionTiles) {
          if (!visionSet.has(`${tx},${ty - 1}`)) {
            mb.addFlatRect(tx + 0.02, 0.020, ty + 0.02, tx + 0.98, ty + 0.02 + edgeW, coneEdgeCol);
          }
          if (!visionSet.has(`${tx},${ty + 1}`)) {
            mb.addFlatRect(tx + 0.02, 0.020, ty + 0.98 - edgeW, tx + 0.98, ty + 0.98, coneEdgeCol);
          }
          if (!visionSet.has(`${tx - 1},${ty}`)) {
            mb.addFlatRect(tx + 0.02, 0.020, ty + 0.02, tx + 0.02 + edgeW, ty + 0.98, coneEdgeCol);
          }
          if (!visionSet.has(`${tx + 1},${ty}`)) {
            mb.addFlatRect(tx + 0.98 - edgeW, 0.020, ty + 0.02, tx + 0.98, ty + 0.98, coneEdgeCol);
          }
        }
      }
      if (hearingTiles.length > 0) {
        // Separate subtle cool-grey hearing/proximity perimeter ring (never merged into amber sight cone)
        const hearEdgeW = 0.032;
        mb.texId = TEX_DITHER_OVERLAY;
        for (const [tx, ty] of hearingTiles) {
          if (!hearingSet.has(`${tx},${ty - 1}`) && !visionSet.has(`${tx},${ty - 1}`)) {
            mb.addFlatRect(tx + 0.04, 0.015, ty + 0.04, tx + 0.96, ty + 0.04 + hearEdgeW, hearEdgeCol);
          }
          if (!hearingSet.has(`${tx},${ty + 1}`) && !visionSet.has(`${tx},${ty + 1}`)) {
            mb.addFlatRect(tx + 0.04, 0.015, ty + 0.96 - hearEdgeW, tx + 0.96, ty + 0.96, hearEdgeCol);
          }
          if (!hearingSet.has(`${tx - 1},${ty}`) && !visionSet.has(`${tx - 1},${ty}`)) {
            mb.addFlatRect(tx + 0.04, 0.015, ty + 0.04, tx + 0.04 + hearEdgeW, ty + 0.96, hearEdgeCol);
          }
          if (!hearingSet.has(`${tx + 1},${ty}`) && !visionSet.has(`${tx + 1},${ty}`)) {
            mb.addFlatRect(tx + 0.96 - hearEdgeW, 0.015, ty + 0.04, tx + 0.96, ty + 0.96, hearEdgeCol);
          }
        }
        mb.texId = TEX_NONE;
      }
    }
    // Subtle directional floor wedge/chevron for unaware patrolling actors when full cones are off,
    // plus faint dotted patrol route markers when Shift/Alt is held or a patrolling actor is hovered.
    {
      const addFloorTriUp = (ax, az, bx, bz, cx, cz, y, col) => {
        const crossY = (bx - ax) * (cz - az) - (bz - az) * (cx - ax);
        if (crossY <= 0) {
          mb.pushTri([ax, y, az], [bx, y, bz], [cx, y, cz], col, 0.0);
        } else {
          mb.pushTri([ax, y, az], [cx, y, cz], [bx, y, bz], col, 0.0);
        }
      };
      const addFloorBar = (x0, z0, x1, z1, halfW, y, col) => {
        const dx = x1 - x0;
        const dz = z1 - z0;
        const len = Math.hypot(dx, dz);
        if (len < 0.001) return;
        const nx = (-dz / len) * halfW;
        const nz = (dx / len) * halfW;
        addFloorTriUp(x0 + nx, z0 + nz, x1 + nx, z1 + nz, x1 - nx, z1 - nz, y, col);
        addFloorTriUp(x0 + nx, z0 + nz, x1 - nx, z1 - nz, x0 - nx, z0 - nz, y, col);
      };
      const isTileSeen = (tx, ty) => {
        if (tx < 0 || ty < 0 || tx >= w || ty >= h) return false;
        if (!state.visible && (!state.explored || state.explored.length === 0)) return true;
        const idx = ty * w + tx;
        return Boolean((state.visible && state.visible[idx]) || (state.explored && state.explored[idx]));
      };
      const isActorVisible = (a) => {
        if (!state.visible) return true;
        return Boolean(
          state.visible[a.y * w + a.x]
          || state.visible[(a.y + a.h - 1) * w + (a.x + a.w - 1)]
          || state.visible[a.y * w + (a.x + a.w - 1)]
          || state.visible[(a.y + a.h - 1) * w + a.x]
        );
      };

      const prevVis = mb.visState;
      const prevSurf = mb.surfaceClass;
      mb.visState = 1.0;
      mb.surfaceClass = SURF_EMISSIVE;

      const wedgeCol = [196, 152, 72];
      const chevronCol = [226, 184, 92];
      const routeDotCol = [202, 174, 110];
      const routePipCol = [232, 198, 120];

      for (const a of state.actors) {
        if (!a.alive || a.is_player) continue;
        const wps = Array.isArray(a.patrol_waypoints) ? a.patrol_waypoints : [];
        if (wps.length < 2) continue;

        const isHoveredActor = Boolean(
          (mouseIntent && (mouseIntent.kind === "attack" || mouseIntent.kind === "talk") && mouseIntent.target && mouseIntent.target.id === a.id)
          || (hoverTile && hoverTile.x >= a.x && hoverTile.x < a.x + a.w && hoverTile.y >= a.y && hoverTile.y < a.y + a.h)
        );
        const actorVis = isActorVisible(a);

        // Subtle directional facing wedge + leading chevron for unaware patrolling actors
        if (!shouldShowCones && actorVis && a.alert_state === "Unaware") {
          const ov = overrides[a.id] || {};
          const acx = (ov.drawX !== undefined ? ov.drawX : a.x) + a.w * 0.5;
          const acz = (ov.drawY !== undefined ? ov.drawY : a.y) + a.h * 0.5;
          const yaw = ov.yawOverride !== undefined ? ov.yawOverride : facingToYaw(ov.facing || a.facing);
          const halfSpan = Math.max(a.w, a.h) * 0.5;
          const rStart = halfSpan * 0.65;
          const rEnd = halfSpan + 1.95;
          const halfAngle = 0.44;
          const segs = 3;
          mb.texId = TEX_DITHER_OVERLAY;
          for (let i = 0; i < segs; i++) {
            const a0 = yaw - halfAngle + (2 * halfAngle * i) / segs;
            const a1 = yaw - halfAngle + (2 * halfAngle * (i + 1)) / segs;
            const x0i = acx + Math.sin(a0) * rStart;
            const z0i = acz + Math.cos(a0) * rStart;
            const x1i = acx + Math.sin(a1) * rStart;
            const z1i = acz + Math.cos(a1) * rStart;
            const x0o = acx + Math.sin(a0) * rEnd;
            const z0o = acz + Math.cos(a0) * rEnd;
            const x1o = acx + Math.sin(a1) * rEnd;
            const z1o = acz + Math.cos(a1) * rEnd;
            addFloorTriUp(x0i, z0i, x0o, z0o, x1o, z1o, 0.017, wedgeCol);
            addFloorTriUp(x0i, z0i, x1o, z1o, x1i, z1i, 0.017, wedgeCol);
          }
          const tipX = acx + Math.sin(yaw) * (rEnd + 0.16);
          const tipZ = acz + Math.cos(yaw) * (rEnd + 0.16);
          const lX = acx + Math.sin(yaw - 0.34) * (rEnd - 0.24);
          const lZ = acz + Math.cos(yaw - 0.34) * (rEnd - 0.24);
          const rX = acx + Math.sin(yaw + 0.34) * (rEnd - 0.24);
          const rZ = acz + Math.cos(yaw + 0.34) * (rEnd - 0.24);
          addFloorBar(lX, lZ, tipX, tipZ, 0.045, 0.020, chevronCol);
          addFloorBar(tipX, tipZ, rX, rZ, 0.045, 0.020, chevronCol);
          mb.texId = TEX_NONE;
        }

        // Dotted patrol route preview when Shift/Alt held or hovering this patrolling actor
        if (showVisionCones || isHoveredActor) {
          mb.texId = TEX_DITHER_OVERLAY;
          for (let i = 0; i < wps.length - 1; i++) {
            const p0x = wps[i][0] + a.w * 0.5;
            const p0z = wps[i][1] + a.h * 0.5;
            const p1x = wps[i + 1][0] + a.w * 0.5;
            const p1z = wps[i + 1][1] + a.h * 0.5;
            const dist = Math.hypot(p1x - p0x, p1z - p0z);
            const steps = Math.max(1, Math.floor(dist / 0.65));
            for (let s = 1; s < steps; s++) {
              const t = s / steps;
              const mx = p0x + (p1x - p0x) * t;
              const mz = p0z + (p1z - p0z) * t;
              if (isTileSeen(Math.floor(mx), Math.floor(mz))) {
                mb.addFlatRect(mx - 0.065, 0.022, mz - 0.065, mx + 0.065, mz + 0.065, routeDotCol);
              }
            }
          }
          mb.texId = TEX_NONE;
          for (const [wx, wy] of wps) {
            const px = wx + a.w * 0.5;
            const pz = wy + a.h * 0.5;
            if (isTileSeen(Math.floor(px), Math.floor(pz))) {
              addFloorBrackets(px - 0.24, pz - 0.24, 0.48, 0.48, routePipCol, 0.024, 0.14, 0.042);
            }
          }
        }
      }

      mb.visState = prevVis;
      mb.surfaceClass = prevSurf;
    }
    if (showNoise && hasActiveWaves) {
      const pxSize = 0.20;
      const halfBand = pxSize * 0.62;
      for (const wave of waves) {
        if (curNowMs < wave.startMs) continue;
        const t = Math.max(0, Math.min(1, (curNowMs - wave.startMs) / Math.max(1, wave.durationMs)));
        if (t >= 1) continue;
        const progress = 1 - (1 - t) * (1 - t);
        const r = Math.max(0.35, progress * (wave.radius + 0.6));
        const rOuter = r + halfBand;
        const rInner = Math.max(0, r - halfBand);
        const rOuterSq = rOuter * rOuter;
        const rInnerSq = rInner * rInner;
        const ox = wave.originX;
        const oz = wave.originZ;
        const sy0 = Math.floor((oz - rOuter) / pxSize);
        const sy1 = Math.ceil((oz + rOuter) / pxSize);
        const sx0 = Math.floor((ox - rOuter) / pxSize);
        const sx1 = Math.ceil((ox + rOuter) / pxSize);
        const vol = typeof wave.volume === "number" ? wave.volume : 100;
        const isDistract = Boolean(wave.isDistraction);
        const isWhisper = !isDistract && vol <= 12;
        const isSoft = !isDistract && vol <= 35;
        const useDither = isWhisper || isSoft || t > 0.55;
        mb.texId = useDither ? TEX_DITHER_OVERLAY : TEX_NONE;
        const ringCol = isDistract
          ? (t > 0.55 ? [242, 162, 58] : [255, 224, 128])
          : isWhisper
            ? [168, 178, 198]
            : isSoft
              ? [214, 206, 168]
              : (t > 0.55 ? [228, 206, 140] : [248, 236, 186]);
        for (let sy = sy0; sy <= sy1; sy++) {
          const cz = sy * pxSize + pxSize * 0.5;
          const dz = cz - oz;
          const dzSq = dz * dz;
          if (dzSq > rOuterSq) continue;
          for (let sx = sx0; sx <= sx1; sx++) {
            const cx = sx * pxSize + pxSize * 0.5;
            const dx = cx - ox;
            const dSq = dx * dx + dzSq;
            if (dSq > rOuterSq || dSq < rInnerSq) continue;
            const tx = Math.floor(cx);
            const ty = Math.floor(cz);
            if (tx < 0 || ty < 0 || tx >= w || ty >= h) continue;
            if (wave.tileSet && !wave.tileSet.has(`${tx},${ty}`)) continue;
            if (visible && !visible[ty * w + tx]) continue;
            mb.addFlatRect(
              sx * pxSize,
              0.028,
              sy * pxSize,
              (sx + 1) * pxSize,
              (sy + 1) * pxSize,
              ringCol
            );
          }
        }
        mb.texId = TEX_NONE;
      }
    }
    // High-contrast floor cue brackets on visible distractible props when sneaking or inspecting cones
    if ((isStealth || showVisionCones) && Array.isArray(state.props)) {
      const hoveredPropId = (mouseIntent && mouseIntent.kind === "distract" && mouseIntent.target) ? mouseIntent.target.id : -1;
      mb.visState = 1.0;
      mb.surfaceClass = SURF_EMISSIVE;
      mb.texId = TEX_NONE;
      for (const prop of state.props) {
        if (!prop.distractible || !prop.id) continue;
        if (prop.id === hoveredPropId) continue;
        if (prop.x < 0 || prop.y < 0 || prop.x >= w || prop.y >= h) continue;
        if (visible && !visible[prop.y * w + prop.x]) continue;
        const isLit = Boolean(prop.extinguishable && !prop.extinguished);
        // Dark contrast backing keeps brackets legible inside warm torchlight pools and cool shadows alike
        addFloorBrackets(prop.x, prop.y, 1, 1, [16, 22, 30], 0.092, 0.31, 0.031);
        const col = isLit ? [102, 232, 238] : [132, 198, 192];
        addFloorBrackets(prop.x + 0.015, prop.y + 0.015, 0.97, 0.97, col, 0.056, 0.27, 0.035);
      }
      mb.texId = TEX_NONE;
    }

    // Weapon-shaped ground telegraphs (dithered hatching + directional border cues + overlap counting)
    // Only render telegraph tiles within player's active FOV so hidden monsters never leak through fog.
    const tileHeat = new Map();
    for (const a of state.actors) {
      if (!a.alive || !a.telegraph_tiles || a.telegraph_tiles.length === 0) continue;
      for (const [tx, ty] of a.telegraph_tiles) {
        if (visible && !visible[ty * w + tx]) continue;
        const k = `${tx},${ty}`;
        tileHeat.set(k, (tileHeat.get(k) || 0) + 1);
      }
    }
    const pulseOn = (Math.floor(curTick / 16) % 2 === 0);
    for (const a of state.actors) {
      if (!a.alive || !a.telegraph_tiles || a.telegraph_tiles.length === 0) continue;
      const visTiles = visible
        ? a.telegraph_tiles.filter(([tx, ty]) => visible[ty * w + tx])
        : a.telegraph_tiles;
      if (visTiles.length === 0) continue;
      const shape = a.telegraph_shape || "slam";
      const ticksUntil = typeof a.telegraph_ticks_until === "number" ? a.telegraph_ticks_until : 0;
      const dim = ticksUntil > 180 ? 0.68 : 0.92;
      for (const [tx, ty] of visTiles) {
        const stacked = (tileHeat.get(`${tx},${ty}`) || 1) > 1;
        let fillCol;
        let edgeCol;
        if (stacked) {
          fillCol = pulseOn ? [214, 52, 42] : [224, 108, 46];
          edgeCol = [255, 198, 102];
        } else if (shape === "line") {
          fillCol = pulseOn ? [188, 92, 42] : [214, 140, 56];
          edgeCol = [245, 208, 118];
        } else if (shape === "arc") {
          fillCol = pulseOn ? [196, 68, 42] : [218, 122, 52];
          edgeCol = [245, 184, 106];
        } else if (shape === "front") {
          fillCol = pulseOn ? [188, 58, 46] : [208, 98, 56];
          edgeCol = [242, 168, 98];
        } else {
          fillCol = pulseOn ? [198, 52, 40] : [218, 112, 48];
          edgeCol = [248, 192, 108];
        }
        fillCol = [Math.round(fillCol[0] * dim), Math.round(fillCol[1] * dim), Math.round(fillCol[2] * dim)];
        mb.texId = TEX_DITHER_OVERLAY;
        const pad = shape === "line" ? 0.14 : (shape === "front" ? 0.09 : 0.06);
        mb.addFlatRect(tx + pad, 0.025, ty + pad, tx + 1 - pad, ty + 1 - pad, fillCol);
        mb.texId = TEX_NONE;
        addFloorBrackets(tx + 0.04, ty + 0.04, 0.92, 0.92, edgeCol, 0.036, 0.22, 0.03);
      }
      if (a.telegraph_push_tiles > 0 && Array.isArray(a.telegraph_push_dir) && visTiles.length > 0) {
        const [pdx, pdy] = a.telegraph_push_dir;
        let sumX = 0, sumY = 0;
        for (const [tx, ty] of visTiles) { sumX += tx + 0.5; sumY += ty + 0.5; }
        const cx = sumX / visTiles.length;
        const cz = sumY / visTiles.length;
        const yaw = Math.atan2(pdx, pdy);
        const base = mat4RotateY(mat4Translate(mat4Identity(), cx, 0.045, cz), yaw);
        const tipMat = mat4RotateX(mat4Translate(base, 0, 0.015, 0.12), Math.PI * 0.5);
        mb.addCone(tipMat, 0.24, 0.035, 0.28, 4, [238, 214, 128], 0.0);
      }
    }

    // 2b. Environmental Tile Hazards (burning flames + lingering smoke clouds)
    if (Array.isArray(state.tile_hazards) && state.tile_hazards.length > 0) {
      const tSec = (waveNowMs || performance.now()) * 0.001;
      for (const hz of state.tile_hazards) {
        if (!hz) continue;
        const hIdx = hz.y * w + hz.x;
        if (visible && !visible[hIdx]) continue;
        const phase = hz.x * 1.7 + hz.y * 2.3;
        const inten = Math.max(1, Math.min(4, hz.intensity || 1));
        if (hz.light_radius > 0) {
          // Glowing ember pool + flickering flame tongues
          mb.visState = 1.0;
          mb.surfaceClass = SURF_EMISSIVE;
          mb.texId = TEX_DITHER_OVERLAY;
          const flick = 0.85 + 0.15 * Math.sin(tSec * 10.0 + phase);
          const poolCol = [
            Math.min(255, Math.round(235 * flick)),
            Math.min(255, Math.round((78 + inten * 18) * flick)),
            Math.min(255, Math.round(24 * flick)),
          ];
          mb.addFlatRect(hz.x + 0.06, 0.022, hz.y + 0.06, hz.x + 0.94, hz.y + 0.94, poolCol);
          mb.texId = TEX_NONE;
          const tongues = inten >= 3 ? 3 : 2;
          for (let ti = 0; ti < tongues; ti++) {
            const ang = phase + ti * 2.1 + tSec * 2.4;
            const ox = 0.5 + Math.cos(ang) * 0.18;
            const oz = 0.5 + Math.sin(ang) * 0.18;
            const hFlame = (0.38 + inten * 0.14) * (0.78 + 0.28 * Math.sin(tSec * 12.0 + phase + ti * 1.9));
            const rBase = 0.13 + inten * 0.025;
            const fCol = ti === 0 ? [255, 198, 72] : [255, 102, 34];
            const fMat = mat4Translate(mat4Identity(), hz.x + ox, 0.04, hz.y + oz);
            mb.addCone(fMat, rBase, 0.02, hFlame, 5, fCol, 0.0);
          }
        } else if (hz.blocks_sight) {
          // Drifting choking smoke cloud billows
          mb.visState = 1.0;
          mb.surfaceClass = SURF_PROP;
          mb.texId = TEX_NONE;
          const drift = Math.sin(tSec * 1.8 + phase) * 0.08;
          const puffCol1 = [86, 92, 106];
          const puffCol2 = [110, 116, 130];
          const p1 = mat4Translate(mat4Identity(), hz.x + 0.42 + drift, 0.26, hz.y + 0.48 - drift);
          mb.addTaperedBox(p1, 0.62, 0.62, 0.48, 0.48, 0.44, 0, puffCol1, 0.0);
          const p2 = mat4Translate(mat4Identity(), hz.x + 0.58 - drift, 0.62, hz.y + 0.52 + drift);
          mb.addTaperedBox(p2, 0.46, 0.46, 0.30, 0.30, 0.38, 0, puffCol2, 0.0);
        }
      }
    }

    // 2c. Channeling Caster Aura & Spell Blast-Area / Kinetic Chain-Reaction Previews
    mb.visState = 1.0;
    mb.surfaceClass = SURF_EMISSIVE;
    const chView = state.channeling || null;
    const kinPrev = spellKineticPreview || null;
    const isKinSpell = Boolean((chView && chView.kinetic) || (kinPrev && kinPrev.isKinetic));
    const parseHexRgb = (hex, fallback) => {
      const s = String(hex || "").replace("#", "");
      if (s.length !== 6) return fallback;
      const r = parseInt(s.slice(0, 2), 16);
      const g = parseInt(s.slice(2, 4), 16);
      const b = parseInt(s.slice(4, 6), 16);
      return Number.isFinite(r) && Number.isFinite(g) && Number.isFinite(b) ? [r, g, b] : fallback;
    };
    if (Array.isArray(state.actors)) {
      const tSec = (waveNowMs || performance.now()) * 0.001;
      for (const a of state.actors) {
        if (!a || !a.alive || !a.channeling) continue;
        const isOver = Boolean(a.is_player && chView && chView.overchanneling);
        const tier = Math.max(1, a.channeling_tier || 1);
        const baseRgb = parseHexRgb(a.channeling_color, [255, 178, 72]);
        const auraCol = isOver
          ? (pulseOn ? [255, 64, 52] : [255, 168, 68])
          : baseRgb;
        addFloorBrackets(a.x - 0.08, a.y - 0.08, a.w + 0.16, a.h + 0.16, auraCol, 0.065, 0.45, 0.036);
        const motes = 2 + tier;
        for (let mi = 0; mi < motes; mi++) {
          const ang = tSec * (2.6 + tier * 0.5) + (mi * Math.PI * 2) / motes;
          const rad = a.w * 0.52 + 0.14;
          const mx = a.x + a.w * 0.5 + Math.cos(ang) * rad;
          const mz = a.y + a.h * 0.5 + Math.sin(ang) * rad;
          const my = 0.25 + ((tSec * 1.4 + mi * 0.31) % 1.15);
          const mMat = mat4Translate(mat4Identity(), mx, my, mz);
          mb.addCone(mMat, 0.07 + tier * 0.012, 0.015, 0.22 + tier * 0.05, 4, auraCol, 0.0);
        }
      }
    }
    const drawKineticOriginVisuals = (oxTile, oyTile, fdx, fdy, isOver, isUnf) => {
      const tSec = (waveNowMs || performance.now()) * 0.001;
      const ringCol = isOver ? [242, 74, 58] : (isUnf ? [124, 176, 198] : [79, 209, 232]);
      const brightCol = [208, 248, 255];
      // Translucent kinetic ripples expanding outward from origin tile
      const r1 = 0.38 + ((tSec * 1.1) % 0.65);
      const r2 = 0.38 + (((tSec * 1.1) + 0.32) % 0.65);
      addFloorBrackets(oxTile + 0.5 - r1, oyTile + 0.5 - r1, r1 * 2, r1 * 2, ringCol, 0.032, 0.22, 0.038);
      addFloorBrackets(oxTile + 0.5 - r2, oyTile + 0.5 - r2, r2 * 2, r2 * 2, brightCol, 0.022, 0.16, 0.040);
      if (fdx || fdy) {
        const fMag = Math.hypot(fdx, fdy) || 1;
        const ndx = fdx / fMag;
        const ndy = fdy / fMag;
        const px = -ndy;
        const py = ndx;
        const ox = oxTile + 0.5;
        const oz = oyTile + 0.5;
        // Animated directional wind/gust streaks
        for (let lane = -1; lane <= 1; lane++) {
          const phase = ((tSec * 2.4 + (lane + 1) * 0.33) % 1.0);
          const d = 0.5 + phase * 2.8;
          const mx = ox + ndx * d + px * lane * 0.38;
          const mz = oz + ndy * d + py * lane * 0.38;
          const sz = lane === 0 ? 0.085 : 0.055;
          mb.addFlatRect(mx - sz, 0.044, mz - sz, mx + sz, mz + sz, lane === 0 ? brightCol : ringCol);
        }
      }
    };
    const drawKineticChainPreviews = () => {
      if (!kinPrev) return;
      // Projected swept flame tiles (bright ember-orange wave!)
      if (Array.isArray(kinPrev.sweptFlameTiles)) {
        for (const [tx, ty] of kinPrev.sweptFlameTiles) {
          if (visible && !visible[ty * w + tx]) continue;
          mb.texId = TEX_DITHER_OVERLAY;
          mb.addFlatRect(tx + 0.06, 0.032, ty + 0.06, tx + 0.94, ty + 0.94, pulseOn ? [248, 128, 36] : [255, 178, 52]);
          mb.texId = TEX_NONE;
          addFloorBrackets(tx + 0.03, ty + 0.03, 0.94, 0.94, [255, 224, 120], 0.038, 0.22, 0.036);
        }
      }
      // Projected displaced smoke landing tiles (pale slate-blue)
      if (Array.isArray(kinPrev.displacedSmokeTiles)) {
        for (const [tx, ty] of kinPrev.displacedSmokeTiles) {
          if (visible && !visible[ty * w + tx]) continue;
          addFloorBrackets(tx + 0.10, ty + 0.10, 0.80, 0.80, [156, 174, 204], 0.036, 0.20, 0.035);
        }
      }
      // Affected doors highlighted with crisp cyan kinetic brackets
      if (Array.isArray(kinPrev.affectedDoors) && kinPrev.affectedDoors.length > 0) {
        const doorSet = new Set(kinPrev.affectedDoors);
        for (let ty = 0; ty < h; ty++) {
          for (let tx = 0; tx < w; tx++) {
            const tk = tiles[ty * w + tx];
            if (tk && typeof tk === "object" && tk.LinkedDoor && doorSet.has(tk.LinkedDoor.door_id)) {
              if (visible && !visible[ty * w + tx]) continue;
              addFloorBrackets(tx + 0.04, ty + 0.04, 0.92, 0.92, [132, 236, 255], 0.048, 0.26, 0.040);
            }
          }
        }
      }
      // Projected landing tiles + knockback trajectories for pushed actors
      if (Array.isArray(kinPrev.projectedTargets)) {
        for (const pt of kinPrev.projectedTargets) {
          const dest = pt.push_dest || pt.from_pos;
          if (!dest) continue;
          const impactAlert = Boolean(pt.wall_slam || pt.actor_collision || pt.shoved_into_hazard);
          const col = impactAlert ? [255, 118, 72] : [96, 232, 248];
          const innerCol = impactAlert ? [255, 224, 132] : [208, 250, 255];
          if (pt.push_dest) {
            addFloorBrackets(dest[0] + 0.04, dest[1] + 0.04, pt.w - 0.08, pt.h - 0.08, col, 0.065, 0.34, 0.040);
            addFloorBrackets(dest[0] + 0.16, dest[1] + 0.16, Math.max(0.4, pt.w - 0.32), Math.max(0.4, pt.h - 0.32), innerCol, 0.032, 0.18, 0.042);
            const sx = pt.from_pos[0] + pt.w * 0.5;
            const sz = pt.from_pos[1] + pt.h * 0.5;
            const ex = dest[0] + pt.w * 0.5;
            const ez = dest[1] + pt.h * 0.5;
            const dist = Math.hypot(ex - sx, ez - sz);
            const steps = Math.max(2, Math.round(dist / 0.55));
            for (let i = 1; i <= steps; i++) {
              const f = i / steps;
              const mx = sx + (ex - sx) * f;
              const mz = sz + (ez - sz) * f;
              const szBox = i === steps ? 0.11 : 0.065;
              mb.addFlatRect(mx - szBox, 0.044, mz - szBox, mx + szBox, mz + szBox, i === steps ? innerCol : col);
            }
          } else if (impactAlert) {
            addFloorBrackets(pt.from_pos[0] + 0.04, pt.from_pos[1] + 0.04, pt.w - 0.08, pt.h - 0.08, col, 0.065, 0.34, 0.040);
          }
        }
      }
    };
    if (chView && Array.isArray(chView.blast_tiles)) {
      const blastSet = new Set(chView.blast_tiles.map(([tx, ty]) => `${tx},${ty}`));
      const isOver = Boolean(chView.overchanneling);
      const isUnformed = Boolean(chView.is_unformed);
      const previewingFeed = channelHoverMode === "feed";
      const fillCol = isOver
        ? (pulseOn ? [228, 48, 38] : [245, 112, 44])
        : (isKinSpell
          ? (pulseOn ? [56, 178, 214] : [88, 214, 236])
          : (pulseOn ? [232, 120, 42] : [245, 164, 58]));
      const edgeCol = isUnformed
        ? (isKinSpell ? [126, 172, 192] : [196, 152, 92])
        : (isOver ? [255, 206, 128] : (isKinSpell ? [192, 246, 255] : [255, 224, 148]));
      for (const [tx, ty] of chView.blast_tiles) {
        if (visible && !visible[ty * w + tx]) continue;
        if (!isUnformed) {
          mb.texId = TEX_DITHER_OVERLAY;
          mb.addFlatRect(tx + 0.07, 0.028, ty + 0.07, tx + 0.93, ty + 0.93, fillCol);
          mb.texId = TEX_NONE;
        }
        addFloorBrackets(tx + 0.04, ty + 0.04, 0.92, 0.92, edgeCol, isUnformed ? 0.024 : 0.032, isUnformed ? 0.14 : 0.20, 0.032);
      }
      // Outer expansion outline showing how much wider Feeding will grow the blast (fills brightly when hovering FEED)
      if (Array.isArray(chView.next_tier_blast_tiles)) {
        const nextIsOver = chView.tier + 1 > chView.safe_tier;
        const nextCol = nextIsOver ? [255, 86, 68] : (isKinSpell ? [156, 238, 255] : [255, 214, 118]);
        const nextFill = nextIsOver ? [216, 48, 38] : (isKinSpell ? [64, 188, 222] : [236, 148, 52]);
        for (const [tx, ty] of chView.next_tier_blast_tiles) {
          if (blastSet.has(`${tx},${ty}`)) continue;
          if (visible && !visible[ty * w + tx]) continue;
          if (previewingFeed) {
            mb.texId = TEX_DITHER_OVERLAY;
            mb.addFlatRect(tx + 0.09, 0.026, ty + 0.09, tx + 0.91, ty + 0.91, nextFill);
            mb.texId = TEX_NONE;
            addFloorBrackets(tx + 0.04, ty + 0.04, 0.92, 0.92, nextCol, 0.036, 0.22, 0.033);
          } else {
            addFloorBrackets(tx + 0.09, ty + 0.09, 0.82, 0.82, nextCol, 0.024, 0.16, 0.028);
          }
        }
      }
      // Native floor-tile origin reticle & subtle dotted directional trail for the open rift
      if (typeof chView.target_x === "number" && typeof chView.target_y === "number") {
        if (isKinSpell) {
          drawKineticOriginVisuals(chView.target_x, chView.target_y, chView.force_dx, chView.force_dy, isOver, isUnformed);
        } else {
          const origOuter = isOver ? [242, 74, 58] : [255, 204, 88];
          const origInner = [255, 244, 196];
          addFloorBrackets(chView.target_x, chView.target_y, 1, 1, origOuter, 0.065, 0.30, 0.036);
          addFloorBrackets(chView.target_x + 0.16, chView.target_y + 0.16, 0.68, 0.68, origInner, 0.032, 0.16, 0.039);
          if (chView.force_dx || chView.force_dy) {
            const fMag = Math.hypot(chView.force_dx, chView.force_dy) || 1;
            const ndx = chView.force_dx / fMag;
            const ndy = chView.force_dy / fMag;
            const ox = chView.target_x + 0.5;
            const oz = chView.target_y + 0.5;
            const trailLen = Math.min(2.6, Math.max(1.2, fMag));
            const steps = Math.max(2, Math.round(trailLen / 0.55));
            for (let i = 1; i <= steps; i++) {
              const d = (i / steps) * trailLen;
              const mx = ox + ndx * d;
              const mz = oz + ndy * d;
              const sz = i === steps ? 0.10 : 0.065;
              mb.addFlatRect(mx - sz, 0.042, mz - sz, mx + sz, mz + sz, i === steps ? origInner : origOuter);
            }
          }
        }
      }
      if (isKinSpell) {
        drawKineticChainPreviews();
      }
      // If feeding risks an Interrupt Detonation, highlight the self-detonation zone in pulsing crimson
      if (state.feed_preview && state.feed_preview.spell_detonated && Array.isArray(state.feed_preview.spell_tiles)) {
        const detCol = pulseOn ? [255, 36, 36] : [255, 140, 48];
        for (const [tx, ty] of state.feed_preview.spell_tiles) {
          if (visible && !visible[ty * w + tx]) continue;
          if (previewingFeed) {
            mb.texId = TEX_DITHER_OVERLAY;
            mb.addFlatRect(tx + 0.06, 0.034, ty + 0.06, tx + 0.94, ty + 0.94, [210, 32, 32]);
            mb.texId = TEX_NONE;
          }
          addFloorBrackets(tx + 0.03, ty + 0.03, 0.94, 0.94, detCol, 0.048, 0.28, 0.04);
        }
      }
    } else {
      // Subtle skill-scaled reach perimeter while aiming Magic
      if (spellMaxReach > 0 && p) {
        const minX = Math.max(0, p.x - spellMaxReach);
        const maxX = Math.min(w - 1, p.x + p.w - 1 + spellMaxReach);
        const minY = Math.max(0, p.y - spellMaxReach);
        const maxY = Math.min(h - 1, p.y + p.h - 1 + spellMaxReach);
        const reachCol = isKinSpell ? [96, 178, 206] : [176, 132, 72];
        for (let ty = minY; ty <= maxY; ty++) {
          for (let tx = minX; tx <= maxX; tx++) {
            const dx = Math.max(0, tx - (p.x + p.w - 1), p.x - tx);
            const dy = Math.max(0, ty - (p.y + p.h - 1), p.y - ty);
            if (Math.max(dx, dy) !== spellMaxReach) continue;
            if (visible && !visible[ty * w + tx]) continue;
            const tk = tiles[ty * w + tx];
            if (tk === "Wall" || tk === "Pillar") continue;
            mb.addFlatRect(tx + 0.44, 0.025, ty + 0.44, tx + 0.56, ty + 0.56, reachCol);
          }
        }
      }
      if (spellOutOfReach && spellOrigin && typeof spellOrigin.x === "number" && typeof spellOrigin.y === "number") {
        addFloorBrackets(spellOrigin.x, spellOrigin.y, 1, 1, [196, 72, 64], 0.055, 0.26, 0.036);
      } else if (Array.isArray(spellPreviewTiles) && spellPreviewTiles.length > 0) {
        const aimFill = spellPreviewOverchannel
          ? [224, 52, 42]
          : (isKinSpell ? [64, 186, 220] : [232, 126, 46]);
        const aimEdge = spellUnformed
          ? (isKinSpell ? [126, 172, 192] : [196, 152, 92])
          : (spellPreviewOverchannel ? [255, 196, 112] : (isKinSpell ? [192, 246, 255] : [255, 224, 148]));
        for (const [tx, ty] of spellPreviewTiles) {
          if (visible && !visible[ty * w + tx]) continue;
          if (!spellUnformed) {
            mb.texId = TEX_DITHER_OVERLAY;
            mb.addFlatRect(tx + 0.08, 0.028, ty + 0.08, tx + 0.92, ty + 0.92, aimFill);
            mb.texId = TEX_NONE;
          }
          addFloorBrackets(tx + 0.04, ty + 0.04, 0.92, 0.92, aimEdge, spellUnformed ? 0.024 : 0.032, spellUnformed ? 0.14 : 0.20, 0.032);
        }
        if (spellOrigin && typeof spellOrigin.x === "number" && typeof spellOrigin.y === "number") {
          if (isKinSpell) {
            drawKineticOriginVisuals(
              spellOrigin.x,
              spellOrigin.y,
              spellForce ? spellForce.dx : 0,
              spellForce ? spellForce.dy : 0,
              spellPreviewOverchannel,
              spellUnformed
            );
          } else {
            const origOuter = spellPreviewOverchannel ? [242, 74, 58] : (spellUnformed ? [196, 152, 92] : [255, 212, 96]);
            const origInner = [255, 246, 202];
            addFloorBrackets(spellOrigin.x, spellOrigin.y, 1, 1, origOuter, 0.065, 0.30, 0.036);
            addFloorBrackets(spellOrigin.x + 0.16, spellOrigin.y + 0.16, 0.68, 0.68, origInner, 0.032, 0.16, 0.039);
            if (spellForce && (spellForce.dx || spellForce.dy)) {
              const fMag = Math.hypot(spellForce.dx, spellForce.dy) || 1;
              const ndx = spellForce.dx / fMag;
              const ndy = spellForce.dy / fMag;
              const ox = spellOrigin.x + 0.5;
              const oz = spellOrigin.y + 0.5;
              const trailLen = Math.min(2.6, Math.max(1.2, fMag));
              const steps = Math.max(2, Math.round(trailLen / 0.55));
              for (let i = 1; i <= steps; i++) {
                const d = (i / steps) * trailLen;
                const mx = ox + ndx * d;
                const mz = oz + ndy * d;
                const sz = i === steps ? 0.10 : 0.065;
                mb.addFlatRect(mx - sz, 0.042, mz - sz, mx + sz, mz + sz, i === steps ? origInner : origOuter);
              }
            }
          }
        }
        if (isKinSpell) {
          drawKineticChainPreviews();
        }
      }
    }

    // 3. Context-Aware 3D Floor Preview (Move footprint + arrow, Attack reticle + strike chevron, Door/Pickup/Blocked)

    const addFloorArrow = (ax, az, dx, dy, col, tipCol) => {
      if (dx === 0 && dy === 0) return;
      const yaw = Math.atan2(dx, dy);
      const base = mat4RotateY(mat4Translate(mat4Identity(), ax, 0.034, az), yaw);
      mb.addTaperedBox(mat4Translate(base, 0, 0, -0.06), 0.10, 0.14, 0.10, 0.14, 0.03, 0, col, 0.0);
      const tipMat = mat4RotateX(mat4Translate(base, 0, 0.015, 0.02), Math.PI * 0.5);
      mb.addCone(tipMat, 0.24, 0.04, 0.26, 4, tipCol || col, 0.0);
    };

    mb.visState = 1.0;
    mb.surfaceClass = SURF_EMISSIVE;
    if (mouseIntent && mouseIntent.kind && mouseIntent.kind !== "ui") {
      if (mouseIntent.kind === "move" && mouseIntent.dest) {
        const d = mouseIntent.dest;
        addFloorBrackets(d.x, d.y, d.w, d.h, [92, 214, 152], 0.06, 0.34, 0.03);
        const leadX = d.x + d.w * 0.5 + mouseIntent.dx * (d.w * 0.42);
        const leadZ = d.y + d.h * 0.5 + mouseIntent.dy * (d.h * 0.42);
        addFloorArrow(leadX, leadZ, mouseIntent.dx, mouseIntent.dy, [92, 214, 152], [220, 255, 228]);
      } else if (mouseIntent.kind === "attack" && mouseIntent.target) {
        const tgt = mouseIntent.target;
        addFloorBrackets(tgt.x, tgt.y, tgt.w, tgt.h, [234, 72, 56], 0.08, 0.34, 0.032);
        addFloorBrackets(tgt.x + 0.12, tgt.y + 0.12, Math.max(0.5, tgt.w - 0.24), Math.max(0.5, tgt.h - 0.24), [255, 206, 98], 0.04, 0.16, 0.035);
        if (p) {
          if (mouseIntent.isRanged) {
            const pcx = p.x + p.w * 0.5;
            const pcz = p.y + p.h * 0.5;
            const tcx = tgt.x + tgt.w * 0.5;
            const tcz = tgt.y + tgt.h * 0.5;
            const dist = Math.hypot(tcx - pcx, tcz - pcz);
            const steps = Math.max(2, Math.floor(dist / 0.65));
            for (let i = 1; i < steps; i++) {
              const t = i / steps;
              const mx = pcx + (tcx - pcx) * t;
              const mz = pcz + (tcz - pcz) * t;
              mb.addFlatRect(mx - 0.09, 0.04, mz - 0.09, mx + 0.09, mz + 0.09, i % 2 === 0 ? [255, 224, 118] : [242, 78, 58]);
            }
          }
          const sx = p.x + p.w * 0.5 + mouseIntent.dx * (p.w * 0.55);
          const sz = p.y + p.h * 0.5 + mouseIntent.dy * (p.h * 0.55);
          addFloorArrow(sx, sz, mouseIntent.dx, mouseIntent.dy, [234, 72, 56], [255, 214, 108]);
        }
      } else if (mouseIntent.kind === "distract" && mouseIntent.tile) {
        const tgt = mouseIntent.target;
        const isLit = Boolean(tgt && tgt.extinguishable && !tgt.extinguished);
        const canFire = Boolean(mouseIntent.isRanged && mouseIntent.inRange && mouseIntent.hasLos);
        const outerCol = !canFire ? [168, 108, 86] : (isLit ? [255, 198, 76] : [118, 214, 196]);
        const innerCol = !canFire ? [220, 156, 128] : [255, 240, 178];
        addFloorBrackets(mouseIntent.tile.x, mouseIntent.tile.y, 1, 1, outerCol, 0.07, 0.30, 0.032);
        addFloorBrackets(mouseIntent.tile.x + 0.14, mouseIntent.tile.y + 0.14, 0.72, 0.72, innerCol, 0.035, 0.16, 0.035);
        if (p && mouseIntent.isRanged) {
          const pcx = p.x + p.w * 0.5;
          const pcz = p.y + p.h * 0.5;
          const tcx = mouseIntent.tile.x + 0.5;
          const tcz = mouseIntent.tile.y + 0.5;
          const dist = Math.hypot(tcx - pcx, tcz - pcz);
          const steps = Math.max(2, Math.floor(dist / 0.65));
          for (let i = 1; i < steps; i++) {
            const t = i / steps;
            const mx = pcx + (tcx - pcx) * t;
            const mz = pcz + (tcz - pcz) * t;
            const dotCol = canFire ? (i % 2 === 0 ? [255, 232, 138] : outerCol) : [168, 112, 92];
            mb.addFlatRect(mx - 0.075, 0.04, mz - 0.075, mx + 0.075, mz + 0.075, dotCol);
          }
        }
      } else if (mouseIntent.kind === "door" && mouseIntent.tile) {
        addFloorBrackets(mouseIntent.tile.x, mouseIntent.tile.y, 1, 1, [242, 193, 78], 0.07, 0.30, 0.032);
      } else if (mouseIntent.kind === "pickup" && mouseIntent.tile) {
        addFloorBrackets(mouseIntent.tile.x, mouseIntent.tile.y, 1, 1, [111, 212, 140], 0.07, 0.30, 0.032);
      } else if (mouseIntent.kind === "blocked" && mouseIntent.dest) {
        const d = mouseIntent.dest;
        addFloorBrackets(d.x, d.y, d.w, d.h, [156, 58, 54], 0.05, 0.26, 0.03);
        const bx = d.x + d.w * 0.5 + mouseIntent.dx * (d.w * 0.35);
        const bz = d.y + d.h * 0.5 + mouseIntent.dy * (d.h * 0.35);
        const xm = mat4RotateY(mat4Translate(mat4Identity(), bx, 0.034, bz), Math.PI * 0.25);
        mb.addTaperedBox(xm, 0.34, 0.06, 0.34, 0.06, 0.03, 0, [214, 76, 68], 0.0);
        mb.addTaperedBox(mat4RotateY(xm, Math.PI * 0.5), 0.34, 0.06, 0.34, 0.06, 0.03, 0, [214, 76, 68], 0.0);
      } else if (mouseIntent.kind === "wait" && p) {
        addFloorBrackets(p.x, p.y, p.w, p.h, [224, 186, 98], 0.05, 0.28, 0.032);
      }

      // Live tactical preview phantoms: subtle dithered destination outline & arrow matching stonework
      const prev = mouseIntent.preview;
      if (prev) {
        const drawGhostPhantom = (fx, fy, fw, fh, toX, toY, outlineCol, arrowCol) => {
          mb.texId = TEX_DITHER_OVERLAY;
          mb.addFlatRect(toX + 0.08, 0.022, toY + 0.08, toX + fw - 0.08, toY + fh - 0.08, outlineCol);
          mb.texId = TEX_NONE;
          addFloorBrackets(toX + 0.04, toY + 0.04, fw - 0.08, fh - 0.08, outlineCol, 0.045, 0.28, 0.032);
          const dx = toX - fx;
          const dy = toY - fy;
          const midX = (fx + toX + fw) * 0.5;
          const midZ = (fy + toY + fh) * 0.5;
          addFloorArrow(midX, midZ, dx, dy, arrowCol, [226, 224, 210]);
        };
        if (prev.player_push_dest && p) {
          drawGhostPhantom(
            p.x, p.y, p.w, p.h,
            prev.player_push_dest[0], prev.player_push_dest[1],
            [208, 128, 76], [224, 168, 98]
          );
        }
        if (Array.isArray(prev.targets)) {
          for (const t of prev.targets) {
            const act = (state.actors || []).find((a) => a.id === t.actor_id);
            const fw = act ? act.w : 2;
            const fh = act ? act.h : 2;
            if (t.is_cleave && act) {
              addFloorBrackets(act.x + 0.06, act.y + 0.06, fw - 0.12, fh - 0.12, [212, 138, 68], 0.045, 0.24, 0.032);
            }
            if (t.push_dest) {
              drawGhostPhantom(
                t.from_pos[0], t.from_pos[1], fw, fh,
                t.push_dest[0], t.push_dest[1],
                [148, 174, 186], [186, 206, 214]
              );
            } else if (t.wall_slam) {
              const cx = t.from_pos[0] + fw * 0.5;
              const cz = t.from_pos[1] + fh * 0.5;
              addFloorBrackets(t.from_pos[0] - 0.06, t.from_pos[1] - 0.06, fw + 0.12, fh + 0.12, [238, 192, 86], 0.065, 0.30, 0.04);
              mb.addFlatRect(cx - 0.16, 0.045, cz - 0.16, cx + 0.16, cz + 0.16, [242, 214, 122]);
            }
          }
        }
      }
    } else if (hoverTile && hoverTile.x >= 0 && hoverTile.y >= 0 && hoverTile.x < w && hoverTile.y < h) {
      let col = [210, 220, 235];
      if (p) {
        const dx = Math.max(0, hoverTile.x - (p.x + p.w - 1), p.x - hoverTile.x);
        const dy = Math.max(0, hoverTile.y - (p.y + p.h - 1), p.y - hoverTile.y);
        if (Math.max(dx, dy) > 0 && Math.max(dx, dy) <= p.weapon_reach) {
          col = [88, 212, 122];
        }
      }
      addFloorBrackets(hoverTile.x, hoverTile.y, 1, 1, col, 0.06, 0.30, 0.03);
    }

    // 4. Visible Multi-Tile 3D Actors + Persistent Ragdoll Corpses + Contact Shadows
    let actorDrawCount = 0;
    const gltfDraws = [...staticGltfDraws];
    const contactShadows = [];
    for (const a of state.actors) {
      const ov = overrides[a.id] || {};
      const visAlive = ov.alive !== undefined ? ov.alive : a.alive;
      const isCorpse = !visAlive;

      let drawX = a.x;
      let drawY = a.y;
      let animType = null;
      let animProgress = 0;
      if (!isCorpse) {
        if (ov.hasTimeline) {
          drawX = ov.drawX !== undefined ? ov.drawX : a.x;
          drawY = ov.drawY !== undefined ? ov.drawY : a.y;
          animType = ov.animType || null;
          animProgress = ov.animProgress || 0;
          if (!animType && ov.staggerProgress !== undefined) {
            animType = "stagger";
            animProgress = ov.staggerProgress;
          }
        } else {
          const span = Math.max(1, (a.action_end_tick || 0) - (a.action_start_tick || 0));
          const hasActiveSpan = (a.action_end_tick || 0) > (a.action_start_tick || 0);
          const u = hasActiveSpan ? Math.max(0, Math.min(1, (curTick - a.action_start_tick) / span)) : 0;

          if (a.action_kind === "Move" && Array.isArray(a.action_from) && hasActiveSpan) {
            drawX = a.action_from[0] + (a.x - a.action_from[0]) * u;
            drawY = a.action_from[1] + (a.y - a.action_from[1]) * u;
            animType = (curTick >= a.action_start_tick && curTick < a.action_end_tick) ? "walk" : null;
            animProgress = u;
          } else if (a.action_kind === "Attack" && hasActiveSpan) {
            animType = (curTick >= a.action_start_tick && curTick < a.action_end_tick) ? "attack" : null;
            animProgress = u;
          } else if (a.action_kind === "Windup" && hasActiveSpan) {
            animType = "windup";
            animProgress = u;
          } else if (a.action_kind === "Guard" && hasActiveSpan) {
            animType = (curTick >= a.action_start_tick && curTick < a.action_end_tick) ? "guard" : null;
            animProgress = u;
          } else if (a.action_kind === "Stagger" && hasActiveSpan) {
            animType = (curTick >= a.action_start_tick && curTick < a.action_end_tick) ? "stagger" : null;
            animProgress = u;
          } else if (ov.staggerProgress !== undefined) {
            animType = "stagger";
            animProgress = ov.staggerProgress;
          } else if (a.anim_state === "staggered") {
            animType = "stagger";
            animProgress = 0.25;
          } else if (a.anim_state === "guard") {
            animType = "guard";
            animProgress = 0.5;
          }
        }
      }

      let anyVis = a.is_player;
      let anyExp = a.is_player;
      if (!anyVis) {
        const existingRag = (isCorpse && window.RagdollPhysics) ? window.RagdollPhysics.get(a.id) : null;
        if (existingRag) {
          const rpos = existingRag.getRootWorldPos();
          const rtx = Math.max(0, Math.min(w - 1, Math.floor(rpos[0])));
          const rtz = Math.max(0, Math.min(h - 1, Math.floor(rpos[2])));
          if (visible[rtz * w + rtx]) anyVis = true;
          if (explored[rtz * w + rtx]) anyExp = true;
        }
        const rx = Math.round(drawX);
        const ry = Math.round(drawY);
        for (let dy = 0; dy < a.h && !anyVis; dy++) {
          for (let dx = 0; dx < a.w && !anyVis; dx++) {
            const i1 = (a.y + dy) * w + (a.x + dx);
            const i2 = (ry + dy) * w + (rx + dx);
            if (visible[i1] || visible[i2]) anyVis = true;
            if (explored[i1] || explored[i2]) anyExp = true;
          }
        }
      }
      if (!anyVis && !(isCorpse && anyExp)) continue;
      const actorVisState = anyVis ? 1.0 : 0.45;
      if (!isCorpse) actorDrawCount += 1;

      // Understated pixel-locked floor footprint corner ticks (living actors only)
      if (!isCorpse) {
        mb.visState = 1.0;
        mb.surfaceClass = SURF_EMISSIVE;
        const fCol = a.is_player
          ? [79, 163, 227]
          : (a.disposition !== "Hostile" && (a.is_friendly_npc || a.disposition === "Pacified" || a.disposition === "Neutral"))
            ? [108, 198, 142]
            : [214, 104, 83];
        const fx0 = drawX + 0.06, fx1 = drawX + a.w - 0.06;
        const fz0 = drawY + 0.06, fz1 = drawY + a.h - 0.06;
        const fb = 0.05;
        const ft = Math.min(0.24, (fx1 - fx0) * 0.28);
        mb.addFlatRect(fx0, 0.02, fz0, fx0 + ft, fz0 + fb, fCol);
        mb.addFlatRect(fx0, 0.02, fz0, fx0 + fb, fz0 + ft, fCol);
        mb.addFlatRect(fx1 - ft, 0.02, fz0, fx1, fz0 + fb, fCol);
        mb.addFlatRect(fx1 - fb, 0.02, fz0, fx1, fz0 + ft, fCol);
        mb.addFlatRect(fx0, 0.02, fz1 - fb, fx0 + ft, fz1, fCol);
        mb.addFlatRect(fx0, 0.02, fz1 - ft, fx0 + fb, fz1, fCol);
        mb.addFlatRect(fx1 - ft, 0.02, fz1 - fb, fx1, fz1, fCol);
        mb.addFlatRect(fx1 - fb, 0.02, fz1 - ft, fx1, fz1, fCol);
      }

      // Smooth bilinear offset away from flush walls/doors so arms/shields never slice masonry or pop
      const wallOff = (ix, iy) => {
        let ox = 0;
        let oz = 0;
        if (isSolidAt(ix - 1, iy)) ox += 0.12;
        if (isSolidAt(ix + a.w, iy)) ox -= 0.12;
        if (isSolidAt(ix, iy - 1)) oz += 0.12;
        if (isSolidAt(ix, iy + a.h)) oz -= 0.12;
        return [ox, oz];
      };
      const ix0 = Math.floor(drawX);
      const iy0 = Math.floor(drawY);
      const txW = drawX - ix0;
      const tyW = drawY - iy0;
      const [ox00, oz00] = wallOff(ix0, iy0);
      const [ox10, oz10] = wallOff(ix0 + 1, iy0);
      const [ox01, oz01] = wallOff(ix0, iy0 + 1);
      const [ox11, oz11] = wallOff(ix0 + 1, iy0 + 1);
      const offX = (ox00 * (1 - txW) + ox10 * txW) * (1 - tyW) + (ox01 * (1 - txW) + ox11 * txW) * tyW;
      const offZ = (oz00 * (1 - txW) + oz10 * txW) * (1 - tyW) + (oz01 * (1 - txW) + oz11 * txW) * tyW;

      const cx = drawX + a.w * 0.5 + offX;
      const cz = drawY + a.h * 0.5 + offZ;

      let yawOverride = (!isCorpse && ov.yawOverride !== undefined) ? ov.yawOverride : undefined;
      let strikeTarget = null;
      let attackVictim = null;
      let attackRawDist = 1.45;
      const activeTarget = Array.isArray(ov.targetPos) ? ov.targetPos : a.action_target;
      if (!isCorpse && (animType === "attack" || animType === "windup") && Array.isArray(activeTarget)) {
        const dxT = activeTarget[0] - cx;
        const dzT = activeTarget[1] - cz;
        attackRawDist = Math.hypot(dxT, dzT);
        if (attackRawDist > 0.05) {
          yawOverride = Math.atan2(dxT, dzT);
        }
        const [tx, tz] = activeTarget;
        attackVictim = (ov.targetActorId && state.actors.find((o) => o !== a && o.id === ov.targetActorId))
          || state.actors.find((o) => o !== a && o.alive
            && tx >= o.x - 0.01 && tx <= o.x + o.w + 0.01 && tz >= o.y - 0.01 && tz <= o.y + o.h + 0.01)
          || null;
        if (attackVictim) {
          const vbp = ModelEngine.get(attackVictim.model_id);
          const vHeight = vbp ? vbp.idleHeight * (attackVictim.model_scale || 1.0) : 1.0;
          const halfDepth = Math.min(attackVictim.w, attackVictim.h) * 0.5;
          strikeTarget = { height: vHeight * 0.55, distance: Math.max(0.2, attackRawDist - halfDepth * 0.5) };
        }
      } else if (!isCorpse && animType === "stagger" && Array.isArray(ov.reactFromPos)) {
        const dxR = ov.reactFromPos[0] - cx;
        const dzR = ov.reactFromPos[1] - cz;
        if (Math.hypot(dxR, dzR) > 0.05) {
          yawOverride = Math.atan2(dxR, dzR);
        }
      }

      const fastForwardCorpse = isCorpse && !(liveDeathIds && liveDeathIds.has(a.id));
      const rootMat = mat4Translate(mat4Identity(), cx, 0.016, cz);
      let actorForRender = (visAlive && a.anim_state === "dead") ? { ...a, anim_state: "idle" } : a;
      if (Array.isArray(ov.facing)) {
        actorForRender = { ...actorForRender, facing: ov.facing };
      }
      let poseOverride = null;
      let activeModelMat = null;
      if (window.QuaterniusAssets && window.QuaterniusAssets.isReady()) {
        const bpForScale = ModelEngine.get(a.model_id);
        const idleH = bpForScale ? bpForScale.idleHeight : 1.7;
        const solver = window.SwordplaySolver || null;

        if (!isCorpse && solver && animType !== "walk") {
          const sw = resolveActorSwordplaySpec(actorForRender, window.QuaterniusAssets, solver, idleH);
          if (sw) {
            let swOpts = null;
            if (animType === "attack" || animType === "windup") {
              const zone = ov.strikeZone
                || ["high", "mid", "low"][Math.abs((a.id * 7 + (a.action_start_tick || 0) * 13)) % 3];
              const extraVictimRad = attackVictim
                ? Math.max(0, Math.min(attackVictim.w, attackVictim.h) * 0.5 - 0.5)
                : 0;
              const effDist = sw.isArchery
                ? Math.max(0.8, attackRawDist)
                : Math.max(0.95, Math.min(2.2, attackRawDist - extraVictimRad));
              const targetY = resolveVictimZoneTargetY(
                attackVictim, zone, window.QuaterniusAssets, solver, sw.gltfModel, sw.scale
              );
              swOpts = {
                mode: "attack",
                zone,
                progress: animType === "windup" ? Math.min(0.32, animProgress * 0.32) : animProgress,
                attackStyle: sw.attackStyle,
                contactY: sw.contactY,
                tipY: sw.tipY,
                hasOffhand: sw.hasOffhand,
                offhandIsShield: sw.offhandIsShield,
                hasCloak: sw.hasCloak,
                targetDistance: effDist / Math.max(0.2, sw.scale),
                targetY,
                targetBlocked: Boolean(ov.targetBlocked),
                bowstring: sw.bowstring,
                bowRestNockZ: sw.bowRestNockZ,
                bowMaxDraw: sw.bowMaxDraw,
              };
            } else if (animType === "guard") {
              swOpts = {
                mode: "guard_hold",
                zone: "mid",
                progress: Math.max(0, Math.min(1, animProgress)),
                attackStyle: sw.attackStyle,
                contactY: sw.contactY,
                tipY: sw.tipY,
                hasOffhand: sw.hasOffhand,
                offhandIsShield: sw.offhandIsShield,
                hasCloak: sw.hasCloak,
                bowstring: sw.bowstring,
                bowRestNockZ: sw.bowRestNockZ,
                bowMaxDraw: sw.bowMaxDraw,
              };
            } else if (animType === "stagger") {
              const reactMode = ov.reactMode === "parry"
                ? "parry"
                : ov.reactMode === "block"
                  ? "block"
                  : ov.reactMode === "hit_react"
                    ? "hit_react"
                    : "stagger";
              swOpts = {
                mode: reactMode,
                zone: ov.reactZone || "mid",
                progress: Math.max(0, Math.min(1, animProgress)),
                attackStyle: sw.attackStyle,
                contactY: sw.contactY,
                tipY: sw.tipY,
                hasOffhand: sw.hasOffhand,
                offhandIsShield: sw.offhandIsShield,
                hasCloak: sw.hasCloak,
                bowstring: sw.bowstring,
                bowRestNockZ: sw.bowRestNockZ,
                bowMaxDraw: sw.bowMaxDraw,
              };
            } else {
              swOpts = {
                mode: "guard",
                zone: "mid",
                progress: 0,
                attackStyle: sw.attackStyle,
                contactY: sw.contactY,
                tipY: sw.tipY,
                hasOffhand: sw.hasOffhand,
                offhandIsShield: sw.offhandIsShield,
                hasCloak: sw.hasCloak,
                bowstring: sw.bowstring,
                bowRestNockZ: sw.bowRestNockZ,
                bowMaxDraw: sw.bowMaxDraw,
              };
            }

            if (swOpts) {
              poseOverride = solver.evaluateFighterPose(sw.gltfModel, swOpts);
              if (poseOverride) {
                const bodyYaw = yawOverride !== undefined ? yawOverride : facingToYaw(actorForRender.facing);
                let wModelMat = mat4RotateY(rootMat, bodyYaw);
                wModelMat = mat4Translate(wModelMat, 0, -(sw.gltfModel.minY || 0) * sw.scale, 0);
                wModelMat = mat4Scale(wModelMat, sw.scale, sw.scale, sw.scale);
                activeModelMat = wModelMat;
                if (poseOverride.archery) {
                  appendArcheryProps(mb, wModelMat, poseOverride, actorForRender.visual_main_hand, actorVisState);
                } else if (animType === "attack") {
                  appendMainGameSwordplayVfx(mb, solver, sw.gltfModel, wModelMat, poseOverride, swOpts, actorVisState);
                }
              }
            }
          }
        }

        const qDraws = window.QuaterniusAssets.buildActorDraws(actorForRender, rootMat, actorVisState, {
          animType,
          animProgress,
          yawOverride,
          timeSec,
          phaseOffset: a.id * 0.61,
          idleHeight: idleH,
          isCorpse,
          sceneState: state,
          fastForwardCorpse,
          poseOverride,
        });
        if (qDraws && qDraws.length > 0) {
          gltfDraws.push(...qDraws);
        } else {
          appendBlueprintMesh(mb, actorForRender, 0, rootMat, actorVisState, {
            animType,
            animProgress,
            yawOverride,
            strikeTarget,
            timeSec,
            phaseOffset: a.id * 0.61,
            lights: collectedLights,
            isCorpse,
            sceneState: state,
            fastForwardCorpse,
          });
        }
      } else {
        appendBlueprintMesh(mb, actorForRender, 0, rootMat, actorVisState, {
          animType,
          animProgress,
          yawOverride,
          strikeTarget,
          timeSec,
          phaseOffset: a.id * 0.61,
          lights: collectedLights,
          isCorpse,
          sceneState: state,
          fastForwardCorpse,
        });
      }

      // 3D projectile flight VFX for ranged attacks
      const projReleaseT = (poseOverride && poseOverride.archery && typeof poseOverride.archery.releaseT === "number")
        ? poseOverride.archery.releaseT
        : 0.48;
      const projEndT = Math.min(0.86, projReleaseT + 0.24);
      if (!isCorpse && !a.staggered && a.action_kind !== "Stagger" && animType === "attack" && a.weapon_is_ranged && Array.isArray(activeTarget) && animProgress >= projReleaseT && animProgress <= projEndT) {
        const ft = Math.max(0, Math.min(1, (animProgress - projReleaseT) / Math.max(0.05, projEndT - projReleaseT)));
        let sx = cx, sy = 1.25, sz = cz;
        if (poseOverride && poseOverride.archery && activeModelMat && poseOverride.archery.tipLocal) {
          const launchW = transformVec3(activeModelMat, ...poseOverride.archery.tipLocal);
          sx = launchW[0]; sy = launchW[1]; sz = launchW[2];
        }
        const ex = activeTarget[0], ey = strikeTarget ? strikeTarget.height : 1.15, ez = activeTarget[1];
        drawFlyingArrow(mb, sx, sy, sz, ex, ey, ez, ft, actorVisState);
      }

      // Soft feathered Bayer-dithered elliptical contact shadow directly under feet (or ragdoll torso)
      let scx = cx;
      let scz = cz;
      let sw = Math.max(0.32, a.w * 0.34);
      let sz = Math.max(0.28, a.h * 0.30);
      let sStrength = 0.44;
      if (isCorpse) {
        sStrength = 0.38;
        sw = Math.max(0.38, a.w * 0.42);
        sz = Math.max(0.32, a.h * 0.36);
        if (window.RagdollPhysics) {
          const rag = window.RagdollPhysics.get(a.id);
          if (rag) {
            const rpos = rag.getRootWorldPos();
            scx = rpos[0];
            scz = rpos[2];
          }
        }
      }
      contactShadows.push({ x: scx, y: 0.014, z: scz, rx: sw, rz: sz, strength: sStrength });

      // Tiny pixel-locked HP bar above wounded or hovered living actor
      if (!isCorpse) {
        const dispHp = ov.hp !== undefined ? ov.hp : a.hp;
        const isHov = hoverTile && hoverTile.x >= a.x && hoverTile.x < a.x + a.w && hoverTile.y >= a.y && hoverTile.y < a.y + a.h;
        if (dispHp < a.max_hp || isHov) {
          mb.visState = 1.0;
          mb.surfaceClass = SURF_EMISSIVE;
          const bp = ModelEngine.get(a.model_id);
          const barW = Math.max(0.75, a.w * 0.65);
          const barY = (bp ? bp.idleHeight * (a.model_scale || 1.0) : 1.6) + 0.25;
          const hpRatio = Math.max(0.0, dispHp / Math.max(1, a.max_hp));
          const bgMat = mat4RotateY(mat4Translate(mat4Identity(), cx, barY, cz), -SCENE_YAW_RAD);
          mb.addTaperedBox(bgMat, barW + 0.08, 0.06, barW + 0.08, 0.06, 0.14, 0, [14, 16, 22], 0.0);
          const fillW = Math.max(0.02, barW * hpRatio);
          const fillMat = mat4Translate(bgMat, -(barW - fillW) * 0.5, 0.02, 0.04);
          const hpBarCol = a.is_player
            ? [78, 168, 100]
            : (a.disposition !== "Hostile" && (a.is_friendly_npc || a.disposition === "Pacified"))
              ? [121, 201, 143]
              : [201, 74, 56];
          mb.addTaperedBox(fillMat, fillW, 0.04, fillW, 0.04, 0.10, 0, hpBarCol, 0.0);
        }
      }
    }

    // 5. Standalone Arrow Projectiles & Impact Bursts (e.g. distraction shots on props)
    const projectiles = Array.isArray(activeProjectiles) ? activeProjectiles : [];
    for (const proj of projectiles) {
      if (curNowMs < proj.startMs) continue;
      if (curNowMs < proj.arriveMs) {
        const ft = Math.max(0, Math.min(1, (curNowMs - proj.startMs) / Math.max(1, proj.arriveMs - proj.startMs)));
        drawFlyingArrow(mb, proj.sx, proj.sy, proj.sz, proj.ex, proj.ey, proj.ez, ft, 1.0);
      } else if (curNowMs < proj.burstEndMs) {
        const bt = Math.max(0, Math.min(1, (curNowMs - proj.arriveMs) / Math.max(1, proj.burstEndMs - proj.arriveMs)));
        mb.visState = 1.0;
        mb.surfaceClass = SURF_EMISSIVE;
        mb.texId = TEX_NONE;
        const sparkCount = 6;
        for (let i = 0; i < sparkCount; i++) {
          const ang = (i / sparkCount) * Math.PI * 2 + 0.4;
          const speed = proj.extinguished ? 0.55 : 0.72;
          const spread = bt * speed;
          const px = proj.ex + Math.cos(ang) * spread;
          const pz = proj.ez + Math.sin(ang) * spread;
          const lift = proj.extinguished
            ? (i % 2 === 0 ? bt * 0.85 : Math.sin(bt * Math.PI) * 0.38)
            : Math.sin(bt * Math.PI) * 0.46 + (i % 2) * bt * 0.18;
          const py = proj.ey + lift;
          const sz = Math.max(0.03, (1.0 - bt * 0.75) * (proj.extinguished && i % 2 === 0 ? 0.15 : 0.095));
          const col = proj.extinguished
            ? (i % 2 === 0 ? [154, 162, 176] : [255, 198, 92])
            : (i % 2 === 0 ? [255, 224, 128] : [248, 152, 64]);
          mb.addTaperedBox(mat4Translate(mat4Identity(), px, py, pz), sz, sz, sz, sz, sz, 0, col, 0.0);
        }
      }
    }

    return { verts: new Float32Array(mb.verts), actorDrawCount, lights: collectedLights, gltfDraws, contactShadows };
  }

  // --- Unified David Holland / t3ssel8r WebGL2 Shaders ---
  const PASS1_VS = `#version 300 es
  precision highp float;
  layout(location=0) in vec3 aPos;
  layout(location=1) in vec3 aNorm;
  layout(location=2) in vec3 aColor;
  layout(location=3) in vec4 aMatProps; // x: metalness, y: visState, z: surfaceClass, w: texId

  uniform mat4 uModelView;
  uniform mat4 uProj;

  out vec3 vWorldPos;
  out vec3 vWorldNorm;
  out vec3 vViewNorm;
  out vec3 vColor;
  out vec4 vMatProps;
  out float vLinearDepth;

  void main() {
    vec4 vp = uModelView * vec4(aPos, 1.0);
    gl_Position = uProj * vp;
    vWorldPos = aPos;
    vWorldNorm = normalize(aNorm);
    vViewNorm = normalize(mat3(uModelView) * aNorm);
    vColor = aColor;
    vMatProps = aMatProps;
    vLinearDepth = clamp((gl_Position.z * 0.5 + 0.5) * 0.98, 0.0, 0.98);
  }`;

  const PASS1_FS = `#version 300 es
  precision highp float;
  in vec3 vWorldPos;
  in vec3 vWorldNorm;
  in vec3 vViewNorm;
  in vec3 vColor;
  in vec4 vMatProps;
  in float vLinearDepth;

  uniform vec4 uLightPosRad[8]; // xyz = world pos, w = radius (0 = inactive)
  uniform vec4 uLightColor[8];  // rgb = normalized 0..1 color, w = intensity
  uniform float uUseTorches;

  layout(location=0) out vec4 outAlbedoMetal;
  layout(location=1) out vec4 outNormDepth;

  float pHash21(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
  }

  float pNoise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    float a = pHash21(i);
    float b = pHash21(i + vec2(1.0, 0.0));
    float c = pHash21(i + vec2(0.0, 1.0));
    float d = pHash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
  }

  vec2 triplanarUV(vec3 wp, vec3 wn) {
    vec3 an = abs(wn);
    if (an.y >= an.x && an.y >= an.z) return wp.xz;
    if (an.x >= an.z) return vec2(wp.z, wp.y);
    return vec2(wp.x, wp.y);
  }

  vec3 applyProceduralTexture(vec3 baseCol, vec3 wp, vec3 wn, int tid) {
    if (tid <= 0) return baseCol;
    vec2 uv = triplanarUV(wp, wn);

    // 1: Brick / Stone Masonry (staggered running-bond courses + recessed mortar + per-brick tint)
    if (tid == 1) {
      float row = floor(uv.y * 4.5);
      float bx = uv.x * 2.2 + mod(row, 2.0) * 0.5;
      float colIdx = floor(bx);
      vec2 f = vec2(fract(bx), fract(uv.y * 4.5));
      float mortar = (f.x < 0.08 || f.x > 0.94 || f.y < 0.11 || f.y > 0.93) ? 1.0 : 0.0;
      float h = pHash21(vec2(colIdx, row));
      float bevel = f.y > 0.80 ? 1.08 : (f.y < 0.22 ? 0.90 : 1.0);
      float grain = (pNoise2(uv * 16.0) - 0.5) * 0.10;
      vec3 brickCol = baseCol * ((0.86 + h * 0.28) * bevel + grain);
      brickCol += vec3((h - 0.5) * 0.05, 0.0, (0.5 - h) * 0.04);
      vec3 mortarCol = baseCol * 0.48;
      return mix(brickCol, mortarCol, mortar);
    }

    // 2: Wood Planks & Timber Grain
    if (tid == 2) {
      float plankIdx = floor(uv.x * 4.0);
      float fx = fract(uv.x * 4.0);
      float ph = pHash21(vec2(plankIdx, 7.3));
      float buttY = fract(uv.y * 0.75 + ph * 3.7);
      float seam = (fx < 0.07 || buttY < 0.025) ? 1.0 : 0.0;
      float wave = sin(uv.x * 34.0 + sin(uv.y * 5.5 + ph * 6.28) * 1.4);
      float grain = wave * 0.055 + (pNoise2(vec2(uv.x * 18.0, uv.y * 4.0)) - 0.5) * 0.09;
      vec3 woodCol = baseCol * (0.88 + ph * 0.24 + grain);
      return mix(woodCol, baseCol * 0.44, seam);
    }

    // 3: Cobblestone Paving
    if (tid == 3) {
      vec2 g = uv * 2.8;
      vec2 cell = floor(g);
      vec2 f = fract(g);
      float minDist = 10.0;
      float bestH = 0.5;
      for (int oy = -1; oy <= 1; oy++) {
        for (int ox = -1; ox <= 1; ox++) {
          vec2 nc = cell + vec2(float(ox), float(oy));
          float h1 = pHash21(nc);
          float h2 = pHash21(nc + vec2(17.1, 31.7));
          vec2 pt = vec2(float(ox), float(oy)) + vec2(0.22 + h1 * 0.56, 0.22 + h2 * 0.56);
          float d = length(f - pt);
          if (d < minDist) {
            minDist = d;
            bestH = h1;
          }
        }
      }
      float gap = smoothstep(0.44, 0.54, minDist);
      float crown = 1.08 - minDist * 0.22;
      vec3 stoneCol = baseCol * (0.84 + bestH * 0.30) * crown;
      stoneCol += vec3((bestH - 0.5) * 0.05, (bestH - 0.5) * 0.03, 0.0);
      return mix(stoneCol, baseCol * 0.46, gap);
    }

    // 4: Dungeon Ashlar Flagstone
    if (tid == 4) {
      float row = floor(uv.y * 1.5);
      float fx = uv.x * 1.25 + mod(row, 2.0) * 0.45;
      vec2 id = vec2(floor(fx), row);
      vec2 f = vec2(fract(fx), fract(uv.y * 1.5));
      float seam = (f.x < 0.055 || f.x > 0.955 || f.y < 0.055 || f.y > 0.955) ? 1.0 : 0.0;
      float h = pHash21(id);
      float speck = (pNoise2(uv * 11.0) - 0.5) * 0.14;
      vec3 slab = baseCol * (0.88 + h * 0.22 + speck);
      return mix(slab, baseCol * 0.50, seam);
    }

    // 5: Tudor Plaster & Half-Timber Village Walls
    if (tid == 5) {
      float tx = fract(uv.x * 0.5);
      float ty = uv.y;
      bool isBeam = (ty < 0.20 || (ty > 0.80 && ty < 0.92) || ty > 1.48 || tx < 0.075 || tx > 0.925);
      if (isBeam) {
        float g = (pNoise2(uv * 14.0) - 0.5) * 0.10;
        return vec3(0.36, 0.24, 0.15) * (0.94 + g);
      }
      float stucco = (pNoise2(uv * 16.0) - 0.5) * 0.10 + (pNoise2(uv * 5.0) - 0.5) * 0.06;
      return baseCol * (0.98 + stucco);
    }

    // 6: Meadow Grass
    if (tid == 6) {
      float n1 = pNoise2(uv * 3.5);
      float n2 = pNoise2(uv * 14.0);
      vec2 bladeCell = floor(uv * 10.0);
      float bh = pHash21(bladeCell);
      float tuft = bh > 0.78 ? 1.14 : (bh < 0.18 ? 0.86 : 1.0);
      vec3 col = baseCol * (0.86 + n1 * 0.24 + (n2 - 0.5) * 0.10) * tuft;
      if (bh > 0.96) col += vec3(0.08, 0.09, 0.02);
      return col;
    }

    // 7: Worn Dirt Road
    if (tid == 7) {
      float n1 = pNoise2(uv * 4.5);
      float n2 = pNoise2(uv * 16.0);
      float peb = pHash21(floor(uv * 11.0));
      float dotMod = peb > 0.88 ? 1.16 : (peb < 0.12 ? 0.82 : 1.0);
      return baseCol * (0.86 + n1 * 0.22 + (n2 - 0.5) * 0.12) * dotMod;
    }

    // 8: Clay / Slate Roof Shingles
    if (tid == 8) {
      float row = floor(uv.y * 5.0);
      float sx = uv.x * 3.5 + mod(row, 2.0) * 0.5;
      float colIdx = floor(sx);
      vec2 f = vec2(fract(sx), fract(uv.y * 5.0));
      float h = pHash21(vec2(colIdx, row));
      float lip = f.y < 0.14 ? 0.68 : (f.x < 0.07 ? 0.78 : 1.04);
      return baseCol * (0.86 + h * 0.26) * lip;
    }

    // 9: Tree Bark
    if (tid == 9) {
      float ridge = sin(uv.x * 28.0 + pNoise2(uv * 6.0) * 2.5);
      float n = pNoise2(vec2(uv.x * 16.0, uv.y * 4.0));
      return baseCol * (0.84 + n * 0.24 + ridge * 0.08);
    }

    // 10: Dappled Foliage Canopy
    if (tid == 10) {
      float leaf = pNoise2(wp.xz * 7.5 + vec2(wp.y * 4.0, -wp.y * 3.0));
      float fine = pHash21(floor(wp.xz * 12.0 + wp.y * 6.0));
      float modv = 0.82 + leaf * 0.30 + (fine - 0.5) * 0.10;
      return baseCol * modv;
    }

    // 11: Hammered Iron / Riveted Metal
    if (tid == 11) {
      float n = pNoise2(uv * 18.0);
      vec2 rf = fract(uv * 6.0);
      float rivet = length(rf - vec2(0.5)) < 0.14 ? 1.18 : 1.0;
      return baseCol * (0.88 + n * 0.22) * rivet;
    }

    return baseCol;
  }

  void main() {
    vec3 n = normalize(vViewNorm);
    if (!gl_FrontFacing) n = -n;

    float metal = clamp(vMatProps.x, 0.0, 1.0);
    float vis = vMatProps.y;
    float surfClass = vMatProps.z;
    int texId = int(floor(vMatProps.w + 0.5));

    if (surfClass > 2.5) {
      if (texId == 12) {
        int bx = int(mod(floor(gl_FragCoord.x), 4.0));
        int by = int(mod(floor(gl_FragCoord.y), 4.0));
        int bidx = bx + by * 4;
        float bval = 0.0;
        if (bidx == 0) bval = 0.0;
        else if (bidx == 1) bval = 8.0;
        else if (bidx == 2) bval = 2.0;
        else if (bidx == 3) bval = 10.0;
        else if (bidx == 4) bval = 12.0;
        else if (bidx == 5) bval = 4.0;
        else if (bidx == 6) bval = 14.0;
        else if (bidx == 7) bval = 6.0;
        else if (bidx == 8) bval = 3.0;
        else if (bidx == 9) bval = 11.0;
        else if (bidx == 10) bval = 1.0;
        else if (bidx == 11) bval = 9.0;
        else if (bidx == 12) bval = 15.0;
        else if (bidx == 13) bval = 7.0;
        else if (bidx == 14) bval = 13.0;
        else bval = 5.0;
        if ((bval + 0.5) / 16.0 > 0.26) discard;
      }
      outAlbedoMetal = vec4(vColor, 1.0);
      outNormDepth = vec4(n * 0.5 + 0.5, vLinearDepth);
      return;
    }

    vec3 col = applyProceduralTexture(vColor, vWorldPos, vWorldNorm, texId);
    if (uUseTorches > 0.5) {
      float torchAccum = 0.0;
      vec3 lightColorSum = vec3(0.0);
      float lightWeightSum = 0.0;
      for (int i = 0; i < 8; i++) {
        float rad = uLightPosRad[i].w;
        if (rad > 0.1) {
          vec3 diff = vWorldPos - uLightPosRad[i].xyz;
          float d = length(vec3(diff.x, diff.y * 0.40, diff.z));
          float att = clamp(1.0 - d / rad, 0.0, 1.0) * uLightColor[i].w;
          torchAccum = max(torchAccum, att * 1.12) + att * 0.12;
          float w = att * att;
          lightColorSum += uLightColor[i].rgb * w;
          lightWeightSum += w;
        }
      }
      // 5 dithered Diablo-style toon light rings for organic 16-bit falloff
      vec2 fc = mod(floor(gl_FragCoord.xy), 2.0);
      float dither2x2 = (fc.x + fc.y * 2.0) * 0.25 - 0.375;
      float ring = floor(clamp(torchAccum + dither2x2 * 0.16, 0.0, 0.999) * 5.0) / 4.0;
      vec3 deepShadow = vec3(0.56, 0.60, 0.78);
      vec3 midStone = vec3(0.86, 0.86, 0.92);
      vec3 avgLightRgb = lightWeightSum > 0.0001
        ? (lightColorSum / lightWeightSum)
        : vec3(1.0, 0.83, 0.63);
      vec3 warmPool = mix(vec3(1.10, 0.96, 0.78), avgLightRgb * vec3(1.22, 1.18, 1.14), 0.75);
      vec3 torchTint = ring < 0.26
        ? deepShadow
        : (ring < 0.52
          ? mix(deepShadow, midStone, 0.55)
          : (ring < 0.76 ? midStone : mix(midStone, warmPool, 0.85)));
      col *= torchTint;

      if (vis < 0.75) {
        float lum = dot(col, vec3(0.299, 0.587, 0.114));
        col = mix(vec3(lum), col, 0.32) * vec3(0.46, 0.50, 0.66);
      }
    }

    // Encode surfaceClass + metal into alpha:
    // Env: 0.00..0.34 | Prop: 0.38..0.62 | Actor: 0.66..0.88 | Emissive: >=0.92
    float packedA = surfClass < 0.5
      ? metal * 0.34
      : (surfClass < 1.5 ? 0.38 + metal * 0.24 : 0.66 + metal * 0.22);

    outAlbedoMetal = vec4(clamp(col, 0.0, 1.0), packedA);
    outNormDepth = vec4(n * 0.5 + 0.5, vLinearDepth);
  }`;

  const PASS1_GLTF_VS = `#version 300 es
  precision highp float;
  layout(location=0) in vec3 aPos;
  layout(location=1) in vec3 aNorm;
  layout(location=2) in vec2 aUv;
  layout(location=3) in vec4 aJoints;
  layout(location=4) in vec4 aWeights;
  layout(location=5) in vec4 aColor;

  uniform mat4 uModelView;
  uniform mat4 uProj;
  uniform mat4 uModel;
  uniform float uUseSkinning;
  uniform float uNormalOffset;
  // 72 joints x 3 rows = 216 vec4 (WebGL2 only guarantees 256 vertex uniform vectors)
  uniform vec4 uJointRows[216];

  out vec3 vWorldPos;
  out vec3 vViewNorm;
  out vec2 vUv;
  out float vLinearDepth;
  out vec4 vColor;

  mat4 jointMat(float j) {
    int i = clamp(int(j), 0, 71) * 3;
    return transpose(mat4(uJointRows[i], uJointRows[i + 1], uJointRows[i + 2], vec4(0.0, 0.0, 0.0, 1.0)));
  }

  void main() {
    vec4 localPos = vec4(aPos + aNorm * uNormalOffset, 1.0);
    vec3 localNorm = aNorm;
    if (uUseSkinning > 0.5) {
      float wSum = aWeights.x + aWeights.y + aWeights.z + aWeights.w;
      if (wSum > 0.001) {
        mat4 skinMat =
          aWeights.x * jointMat(aJoints.x) +
          aWeights.y * jointMat(aJoints.y) +
          aWeights.z * jointMat(aJoints.z) +
          aWeights.w * jointMat(aJoints.w);
        localPos = skinMat * localPos;
        localNorm = mat3(skinMat) * localNorm;
      }
    }
    vec4 worldPos = uModel * localPos;
    vec3 worldNorm = normalize(mat3(uModel) * localNorm);
    vec4 vp = uModelView * worldPos;
    gl_Position = uProj * vp;
    vWorldPos = worldPos.xyz;
    vViewNorm = normalize(mat3(uModelView) * worldNorm);
    vUv = aUv;
    vLinearDepth = clamp((gl_Position.z * 0.5 + 0.5) * 0.98, 0.0, 0.98);
    vColor = aColor;
  }`;

  const PASS1_GLTF_FS = `#version 300 es
  precision highp float;
  in vec3 vWorldPos;
  in vec3 vViewNorm;
  in vec2 vUv;
  in float vLinearDepth;
  in vec4 vColor;

  uniform sampler2D uBaseColorTex;
  uniform float uHasTex;
  uniform vec4 uBaseColorFactor;
  uniform vec3 uTint;
  uniform float uRecolorStrength;
  uniform float uMetalness;
  uniform float uVisState;
  uniform float uSurfClass;
  uniform vec4 uLightPosRad[8];
  uniform vec4 uLightColor[8];
  uniform float uUseTorches;
  uniform float uOcclusionEnabled;
  uniform vec2 uPlayerScreenPos;
  uniform float uPlayerViewDepth;
  uniform vec2 uCursorScreenPos;
  uniform float uCursorViewDepth;

  layout(location=0) out vec4 outAlbedoMetal;
  layout(location=1) out vec4 outNormDepth;

  float bayer4x4(ivec2 p) {
    int x = p.x & 3;
    int y = p.y & 3;
    int idx = (y << 2) | x;
    int m = 0;
    if (idx == 0) m = 0;
    else if (idx == 1) m = 8;
    else if (idx == 2) m = 2;
    else if (idx == 3) m = 10;
    else if (idx == 4) m = 12;
    else if (idx == 5) m = 4;
    else if (idx == 6) m = 14;
    else if (idx == 7) m = 6;
    else if (idx == 8) m = 3;
    else if (idx == 9) m = 11;
    else if (idx == 10) m = 1;
    else if (idx == 11) m = 9;
    else if (idx == 12) m = 15;
    else if (idx == 13) m = 7;
    else if (idx == 14) m = 13;
    else m = 5;
    return (float(m) + 0.5) / 16.0;
  }

  void main() {
    vec4 texCol = uHasTex > 0.5 ? texture(uBaseColorTex, vUv) : vec4(1.0);
    if (texCol.a < 0.1) discard;
    if (uOcclusionEnabled > 0.5) {
      float keep = 1.0;
      if (uPlayerViewDepth > 0.0 && vLinearDepth < uPlayerViewDepth - 0.004) {
        float dp = length((gl_FragCoord.xy - uPlayerScreenPos) * vec2(1.0, 0.78));
        keep = min(keep, clamp((dp - 28.0) / (62.0 - 28.0), 0.0, 1.0));
      }
      if (uCursorViewDepth > 0.0 && vLinearDepth < uCursorViewDepth - 0.004) {
        float dc = length((gl_FragCoord.xy - uCursorScreenPos) * vec2(1.0, 0.85));
        keep = min(keep, clamp((dc - 14.0) / (34.0 - 14.0), 0.0, 1.0));
      }
      if (keep < 0.999 && bayer4x4(ivec2(gl_FragCoord.xy)) >= keep) {
        discard;
      }
    }
    vec3 n = normalize(vViewNorm);
    if (!gl_FrontFacing) n = -n;

    vec3 baseRgb = texCol.rgb * uBaseColorFactor.rgb * vColor.rgb;
    float baseLum = dot(baseRgb, vec3(0.299, 0.587, 0.114));
    vec3 recolored = clamp(vec3(baseLum * 1.65 + 0.14) * uTint, 0.0, 1.0);
    vec3 col = mix(baseRgb * uTint, recolored, clamp(uRecolorStrength, 0.0, 1.0));
    if (uUseTorches > 0.5) {
      float torchAccum = 0.0;
      vec3 lightColorSum = vec3(0.0);
      float lightWeightSum = 0.0;
      for (int i = 0; i < 8; i++) {
        float rad = uLightPosRad[i].w;
        if (rad > 0.1) {
          vec3 diff = vWorldPos - uLightPosRad[i].xyz;
          float d = length(vec3(diff.x, diff.y * 0.40, diff.z));
          float att = clamp(1.0 - d / rad, 0.0, 1.0) * uLightColor[i].w;
          torchAccum = max(torchAccum, att * 1.12) + att * 0.12;
          float w = att * att;
          lightColorSum += uLightColor[i].rgb * w;
          lightWeightSum += w;
        }
      }
      vec2 fc = mod(floor(gl_FragCoord.xy), 2.0);
      float dither2x2 = (fc.x + fc.y * 2.0) * 0.25 - 0.375;
      float ring = floor(clamp(torchAccum + dither2x2 * 0.16, 0.0, 0.999) * 5.0) / 4.0;
      vec3 deepShadow = vec3(0.56, 0.60, 0.78);
      vec3 midStone = vec3(0.86, 0.86, 0.92);
      vec3 avgLightRgb = lightWeightSum > 0.0001
        ? (lightColorSum / lightWeightSum)
        : vec3(1.0, 0.83, 0.63);
      vec3 warmPool = mix(vec3(1.10, 0.96, 0.78), avgLightRgb * vec3(1.22, 1.18, 1.14), 0.75);
      vec3 torchTint = ring < 0.26
        ? deepShadow
        : (ring < 0.52
          ? mix(deepShadow, midStone, 0.55)
          : (ring < 0.76 ? midStone : mix(midStone, warmPool, 0.85)));
      col *= torchTint;

      if (uVisState < 0.75) {
        float lum = dot(col, vec3(0.299, 0.587, 0.114));
        col = mix(vec3(lum), col, 0.32) * vec3(0.46, 0.50, 0.66);
      }
    }

    float metal = clamp(uMetalness, 0.0, 1.0);
    float packedA = uSurfClass < 0.5
      ? metal * 0.34
      : (uSurfClass < 1.5 ? 0.38 + metal * 0.24 : 0.66 + metal * 0.22);

    outAlbedoMetal = vec4(clamp(col, 0.0, 1.0), packedA);
    outNormDepth = vec4(n * 0.5 + 0.5, vLinearDepth);
  }`;

  const PASS_SHADOW_VS = `#version 300 es
  precision highp float;
  layout(location=0) in vec2 aCorner;
  uniform mat4 uModelView;
  uniform mat4 uProj;
  uniform vec4 uShadowCenterRx; // xyz = world center, w = rx
  uniform vec2 uShadowRzStr;    // x = rz, y = strength
  out vec2 vLocal;
  void main() {
    vLocal = aCorner;
    vec3 wp = vec3(
      uShadowCenterRx.x + aCorner.x * uShadowCenterRx.w,
      uShadowCenterRx.y,
      uShadowCenterRx.z + aCorner.y * uShadowRzStr.x
    );
    gl_Position = uProj * (uModelView * vec4(wp, 1.0));
  }`;

  const PASS_SHADOW_FS = `#version 300 es
  precision highp float;
  in vec2 vLocal;
  uniform vec2 uShadowRzStr;
  out vec4 outAlbedoMetal;
  float shadowBayer4x4(ivec2 p) {
    int x = p.x & 3;
    int y = p.y & 3;
    int idx = (y << 2) | x;
    int m = 0;
    if (idx == 0) m = 0;
    else if (idx == 1) m = 8;
    else if (idx == 2) m = 2;
    else if (idx == 3) m = 10;
    else if (idx == 4) m = 12;
    else if (idx == 5) m = 4;
    else if (idx == 6) m = 14;
    else if (idx == 7) m = 6;
    else if (idx == 8) m = 3;
    else if (idx == 9) m = 11;
    else if (idx == 10) m = 1;
    else if (idx == 11) m = 9;
    else if (idx == 12) m = 15;
    else if (idx == 13) m = 7;
    else if (idx == 14) m = 13;
    else m = 5;
    return (float(m) + 0.5) / 16.0;
  }
  void main() {
    float r = length(vLocal);
    if (r >= 1.0) discard;
    float feather = smoothstep(1.0, 0.18, r);
    float b = shadowBayer4x4(ivec2(gl_FragCoord.xy));
    if (feather < b * 0.92 + 0.04) discard;
    float stepRing = r < 0.48 ? 1.0 : (r < 0.76 ? 0.66 : 0.40);
    float dark = 1.0 - clamp(uShadowRzStr.y * stepRing, 0.0, 0.55);
    outAlbedoMetal = vec4(vec3(dark, dark * 1.01, dark * 1.06), 1.0);
  }`;

  const PASS2_VS = `#version 300 es
  precision highp float;
  layout(location=0) in vec2 aQuad;
  out vec2 vUv;
  void main() {
    vUv = aQuad * 0.5 + 0.5;
    gl_Position = vec4(aQuad, 0.0, 1.0);
  }`;

  const PASS2_FS = `#version 300 es
  precision highp float;
  in vec2 vUv;

  uniform sampler2D uAlbedoTex;
  uniform sampler2D uNormDepthTex;
  uniform vec2 uTexelSize;
  uniform float uLightLevel;
  uniform float uDepthThresh;
  uniform float uIsScene;
  uniform float uIsIcon;

  out vec4 fragColor;

  int getClass(float a) {
    if (a >= 0.92) return 3; // Emissive
    if (a >= 0.64) return 2; // Actor
    if (a >= 0.36) return 1; // Prop
    return 0;                // Environment
  }

  float unpackMetal(float a, int cls) {
    if (cls == 2) return clamp((a - 0.66) / 0.22, 0.0, 1.0);
    if (cls == 1) return clamp((a - 0.38) / 0.24, 0.0, 1.0);
    return clamp(a / 0.34, 0.0, 1.0);
  }

  float bayer4x4(vec2 pos) {
    int x = int(mod(pos.x, 4.0));
    int y = int(mod(pos.y, 4.0));
    int idx = x + y * 4;
    float m[16];
    m[0]=0.0;  m[1]=8.0;  m[2]=2.0;  m[3]=10.0;
    m[4]=12.0; m[5]=4.0;  m[6]=14.0; m[7]=6.0;
    m[8]=3.0;  m[9]=11.0; m[10]=1.0; m[11]=9.0;
    m[12]=15.0;m[13]=7.0; m[14]=13.0;m[15]=5.0;
    for (int i = 0; i < 16; i++) {
      if (i == idx) return (m[i] + 0.5) / 16.0 - 0.5;
    }
    return 0.0;
  }

  vec3 hueShiftRamp(vec3 baseCol, float band, float lightLvl, int cls) {
    vec3 coolShadow = (cls == 2) ? baseCol * 0.46 : vec3(0.14, 0.16, 0.26);
    vec3 midTone = (cls == 2) ? baseCol * 0.82 : baseCol * 0.78;
    vec3 warmSun = vec3(1.05, 0.99, 0.89);
    float l = clamp(band * lightLvl, 0.0, 1.0);
    if (l < 0.35) {
      return mix(coolShadow, midTone, l / 0.35);
    } else if (l < 0.72) {
      return mix(midTone, baseCol, (l - 0.35) / 0.37);
    }
    return mix(baseCol, baseCol * warmSun * 1.08, (l - 0.72) / 0.28);
  }

  void main() {
    vec4 albMet = texture(uAlbedoTex, vUv);
    vec4 nd = texture(uNormDepthTex, vUv);
    float d = nd.a;

    if (d >= 0.99) {
      if (uIsScene > 0.5) {
        fragColor = vec4(0.027, 0.035, 0.051, 1.0);
      } else if (uIsIcon > 0.5) {
        float dL = texture(uNormDepthTex, vUv + vec2(-uTexelSize.x, 0.0)).a;
        float dR = texture(uNormDepthTex, vUv + vec2( uTexelSize.x, 0.0)).a;
        float dU = texture(uNormDepthTex, vUv + vec2(0.0,  uTexelSize.y)).a;
        float dD = texture(uNormDepthTex, vUv + vec2(0.0, -uTexelSize.y)).a;
        float minNb = min(min(dL, dR), min(dU, dD));
        fragColor = (minNb < 0.99) ? vec4(0.035, 0.045, 0.075, 0.96) : vec4(0.0);
      } else {
        vec2 sc = (vUv - vec2(0.5, 0.14)) / vec2(0.28, 0.09);
        fragColor = dot(sc, sc) < 1.0 ? vec4(0.04, 0.05, 0.09, 0.42) : vec4(0.0);
      }
      return;
    }

    int cls = getClass(albMet.a);
    if (cls == 3) {
      fragColor = vec4(albMet.rgb, 1.0);
      return;
    }

    vec3 albedo = albMet.rgb;
    float metal = unpackMetal(albMet.a, cls);
    vec3 n = normalize(nd.rgb * 2.0 - 1.0);

    vec4 albL = texture(uAlbedoTex, vUv + vec2(-uTexelSize.x, 0.0));
    vec4 albR = texture(uAlbedoTex, vUv + vec2( uTexelSize.x, 0.0));
    vec4 albU = texture(uAlbedoTex, vUv + vec2(0.0,  uTexelSize.y));
    vec4 albD = texture(uAlbedoTex, vUv + vec2(0.0, -uTexelSize.y));

    vec4 ndL = texture(uNormDepthTex, vUv + vec2(-uTexelSize.x, 0.0));
    vec4 ndR = texture(uNormDepthTex, vUv + vec2( uTexelSize.x, 0.0));
    vec4 ndU = texture(uNormDepthTex, vUv + vec2(0.0,  uTexelSize.y));
    vec4 ndD = texture(uNormDepthTex, vUv + vec2(0.0, -uTexelSize.y));

    vec3 nL = normalize(ndL.rgb * 2.0 - 1.0);
    vec3 nR = normalize(ndR.rgb * 2.0 - 1.0);
    vec3 nU = normalize(ndU.rgb * 2.0 - 1.0);
    vec3 nD = normalize(ndD.rgb * 2.0 - 1.0);

    if (uIsIcon > 0.5) {
      vec3 keyDir = normalize(vec3(-0.56, 0.68, 0.47));
      vec3 fillDir = normalize(vec3(0.72, -0.18, 0.67));
      float ndotl = clamp(dot(n, keyDir), 0.0, 1.0);
      float fillNdotL = clamp(dot(n, fillDir), 0.0, 1.0);
      float rim = pow(1.0 - abs(n.z), 1.6) * clamp(n.y * 0.6 + 0.5, 0.0, 1.0);

      vec3 litCol = albedo * (0.36 + 0.68 * ndotl) * vec3(1.03, 1.01, 0.98)
                  + albedo * vec3(0.20, 0.26, 0.38) * fillNdotL
                  + vec3(0.12, 0.15, 0.20) * rim;

      float reflY = clamp(n.y * 0.72 - n.x * 0.32, -1.0, 1.0);
      vec3 envBand = mix(vec3(0.20, 0.25, 0.38), vec3(0.92, 0.95, 1.00), smoothstep(-0.25, 0.70, reflY));
      litCol = mix(litCol, litCol * 0.50 + envBand * (albedo * 0.58 + 0.20), metal * 0.70);

      vec3 halfVec = normalize(keyDir + vec3(0.0, 0.0, 1.0));
      float spec = pow(max(dot(n, halfVec), 0.0), mix(10.0, 28.0, metal));
      litCol += vec3(0.32, 0.35, 0.40) * spec * (0.10 + 0.90 * metal);

      float grazing = 1.0 + (1.0 - abs(n.z)) * 0.45;
      float thresh = uDepthThresh * grazing;
      float dDiff = max(
        max(ndL.a - d, ndR.a - d),
        max(ndU.a - d, ndD.a - d)
      );
      float depthEdge = step(thresh, dDiff);

      vec3 normalEdgeBias = normalize(vec3(-1.0, 1.0, 0.7));
      float nConv = 0.0;
      float nConc = 0.0;
      if (ndL.a < 0.99 && abs(ndL.a - d) < thresh) {
        float p = dot(n - nL, normalEdgeBias);
        nConv = max(nConv, p); nConc = min(nConc, p);
      }
      if (ndR.a < 0.99 && abs(ndR.a - d) < thresh) {
        float p = dot(n - nR, normalEdgeBias);
        nConv = max(nConv, p); nConc = min(nConc, p);
      }
      if (ndU.a < 0.99 && abs(ndU.a - d) < thresh) {
        float p = dot(n - nU, normalEdgeBias);
        nConv = max(nConv, p); nConc = min(nConc, p);
      }
      if (ndD.a < 0.99 && abs(ndD.a - d) < thresh) {
        float p = dot(n - nD, normalEdgeBias);
        nConv = max(nConv, p); nConc = min(nConc, p);
      }

      float depthMask = 1.0 - smoothstep(thresh * 0.6, thresh * 1.1, dDiff);
      if (nConv > 0.24) {
        litCol *= mix(1.0, 1.30, depthMask);
      } else if (nConc < -0.45) {
        litCol *= mix(1.0, 0.86, depthMask);
      }
      litCol = mix(litCol, albedo * 0.22, depthEdge * 0.42);
      litCol *= uLightLevel;
      litCol = litCol / (1.0 + max(vec3(0.0), litCol - 0.85) * 0.75);
      fragColor = vec4(clamp(litCol, 0.0, 1.0), 1.0);
      return;
    }

    vec3 keyDir = normalize(vec3(-0.55, 0.70, 0.45));
    float ndotl = clamp(dot(n, keyDir), 0.0, 1.0);

    float dither = (metal > 0.45 && metal < 0.88) ? bayer4x4(gl_FragCoord.xy) * 0.14 : 0.0;
    float cuts = 4.0;
    float lightBand = floor(clamp(ndotl + dither, 0.0, 0.999) * cuts) / (cuts - 1.0);

    vec3 litCol = hueShiftRamp(albedo, lightBand, uLightLevel, cls);

    vec3 halfVec = normalize(keyDir + vec3(0.0, 0.0, 1.0));
    float spec = pow(max(dot(n, halfVec), 0.0), mix(12.0, 36.0, metal));
    if (metal > 0.4 && spec > 0.52) {
      litCol += vec3(0.28, 0.26, 0.22) * metal * uLightLevel;
    }

    float grazing = 1.0 + (1.0 - abs(n.z)) * 0.45;
    float thresh = (cls == 0) ? uDepthThresh * 1.6 * grazing : uDepthThresh * grazing;
    float dDiff = max(
      max(ndL.a - d, ndR.a - d),
      max(ndU.a - d, ndD.a - d)
    );
    float depthEdge = step(thresh, dDiff);

    vec3 normalEdgeBias = normalize(vec3(-1.0, 1.0, 0.7));
    float nConv = 0.0;
    float nConc = 0.0;

    if (ndL.a < 0.99 && abs(ndL.a - d) < thresh) {
      float p = dot(n - nL, normalEdgeBias);
      nConv = max(nConv, p); nConc = min(nConc, p);
    }
    if (ndR.a < 0.99 && abs(ndR.a - d) < thresh) {
      float p = dot(n - nR, normalEdgeBias);
      nConv = max(nConv, p); nConc = min(nConc, p);
    }
    if (ndU.a < 0.99 && abs(ndU.a - d) < thresh) {
      float p = dot(n - nU, normalEdgeBias);
      nConv = max(nConv, p); nConc = min(nConc, p);
    }
    if (ndD.a < 0.99 && abs(ndD.a - d) < thresh) {
      float p = dot(n - nD, normalEdgeBias);
      nConv = max(nConv, p); nConc = min(nConc, p);
    }

    float depthMask = 1.0 - smoothstep(thresh * 0.6, thresh * 1.1, dDiff);
    if (nConv > 0.28) {
      float boost = (cls == 0) ? 1.15 : (cls == 1 ? 1.28 : 1.36 + metal * 0.10);
      litCol *= mix(1.0, boost, depthMask);
    } else if (nConc < -0.45 && cls > 0) {
      litCol *= mix(1.0, 0.86, depthMask);
    }

    // Class-aware silhouettes:
    // Actors get unmistakable 1px dark outer ink + warm top-left key rim so they NEVER blend into masonry
    if (cls == 2) {
      bool borderNonActor =
        (getClass(albL.a) != 2 && ndL.a > d - 0.02) ||
        (getClass(albR.a) != 2 && ndR.a > d - 0.02) ||
        (getClass(albU.a) != 2 && ndU.a > d - 0.02) ||
        (getClass(albD.a) != 2 && ndD.a > d - 0.02);
      bool rimKey = (getClass(albL.a) != 2 || getClass(albU.a) != 2);
      if (rimKey && !borderNonActor) {
        litCol += vec3(0.10, 0.09, 0.06);
      }
      float actorEdge = max(depthEdge, borderNonActor ? 1.0 : 0.0);
      vec3 actorInk = vec3(0.04, 0.05, 0.08);
      litCol = mix(litCol, actorInk, actorEdge * 0.96);
    } else if (cls == 1) {
      vec3 propInk = mix(vec3(0.05, 0.06, 0.09), albedo * 0.24, 0.40);
      litCol = mix(litCol, propInk, depthEdge * 0.85);
    } else {
      vec3 envInk = mix(vec3(0.05, 0.06, 0.09), albedo * 0.35, 0.50);
      litCol = mix(litCol, envInk, depthEdge * 0.48);
    }

    // Soft-knee highlight compression prevents over-exposed yellow heads
    litCol = litCol / (1.0 + max(vec3(0.0), litCol - 0.76) * 0.90);

    fragColor = vec4(clamp(litCol, 0.0, 1.0), 1.0);
  }`;

  const jointRows = new Float32Array(72 * 12);
  function packJointRows(m) {
    for (let j = 0; j < 72; j++) {
      for (let r = 0; r < 3; r++) {
        for (let c = 0; c < 4; c++) jointRows[j * 12 + r * 4 + c] = m[j * 16 + c * 4 + r];
      }
    }
    return jointRows;
  }

  function compileShader(gl, type, src) {
    const sh = gl.createShader(type);
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
      console.error("Shader compile error:", gl.getShaderInfoLog(sh));
    }
    return sh;
  }

  function createProgram(gl, vsSrc, fsSrc) {
    const prog = gl.createProgram();
    gl.attachShader(prog, compileShader(gl, gl.VERTEX_SHADER, vsSrc));
    gl.attachShader(prog, compileShader(gl, gl.FRAGMENT_SHADER, fsSrc));
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      console.error("Program link error:", gl.getProgramInfoLog(prog));
    }
    return prog;
  }

  // --- Shared WebGL2 Engine ---
  class SharedWebGL2Core {
    constructor() {
      this.canvas = document.createElement("canvas");
      this.canvas.width = 420;
      this.canvas.height = 260;
      const gl = this.canvas.getContext("webgl2", {
        alpha: true,
        antialias: false,
        premultipliedAlpha: false,
        preserveDrawingBuffer: true,
      });
      this.gl = gl;
      this.fbos = new Map();
      this.status = {
        webgl2: !!gl,
        unified3DScene: true,
        texelSnapped: true,
        exactIntegerUpscale: true,
        fullScreenPixelHud: true,
        virtualWidth: VIRTUAL_W,
        virtualHeight: VIRTUAL_H,
        pixelScale: 3,
        scaleMode: "INT",
        displayWidth: VIRTUAL_W * 3,
        displayHeight: VIRTUAL_H * 3,
        inventoryCellPx: 20,
        internalWidth: RENDER_W,
        internalHeight: RENDER_H,
        actorDrawCount: 0,
        bakedCount: 0,
        cacheHits: 0,
        cacheSize: 0,
      };
      window.__SPRITE_BAKER_STATUS = this.status;
      if (!gl) return;

      this.prog1 = createProgram(gl, PASS1_VS, PASS1_FS);
      this.prog1Gltf = createProgram(gl, PASS1_GLTF_VS, PASS1_GLTF_FS);
      this.progShadow = createProgram(gl, PASS_SHADOW_VS, PASS_SHADOW_FS);
      this.prog2 = createProgram(gl, PASS2_VS, PASS2_FS);
      this.shadowUniforms = {
        uModelView: gl.getUniformLocation(this.progShadow, "uModelView"),
        uProj: gl.getUniformLocation(this.progShadow, "uProj"),
        uShadowCenterRx: gl.getUniformLocation(this.progShadow, "uShadowCenterRx"),
        uShadowRzStr: gl.getUniformLocation(this.progShadow, "uShadowRzStr"),
      };
      this.gltfUniforms = {
        uModelView: gl.getUniformLocation(this.prog1Gltf, "uModelView"),
        uProj: gl.getUniformLocation(this.prog1Gltf, "uProj"),
        uModel: gl.getUniformLocation(this.prog1Gltf, "uModel"),
        uUseSkinning: gl.getUniformLocation(this.prog1Gltf, "uUseSkinning"),
        uNormalOffset: gl.getUniformLocation(this.prog1Gltf, "uNormalOffset"),
        uJointRows: gl.getUniformLocation(this.prog1Gltf, "uJointRows"),
        uBaseColorTex: gl.getUniformLocation(this.prog1Gltf, "uBaseColorTex"),
        uHasTex: gl.getUniformLocation(this.prog1Gltf, "uHasTex"),
        uBaseColorFactor: gl.getUniformLocation(this.prog1Gltf, "uBaseColorFactor"),
        uTint: gl.getUniformLocation(this.prog1Gltf, "uTint"),
        uRecolorStrength: gl.getUniformLocation(this.prog1Gltf, "uRecolorStrength"),
        uMetalness: gl.getUniformLocation(this.prog1Gltf, "uMetalness"),
        uVisState: gl.getUniformLocation(this.prog1Gltf, "uVisState"),
        uSurfClass: gl.getUniformLocation(this.prog1Gltf, "uSurfClass"),
        uUseTorches: gl.getUniformLocation(this.prog1Gltf, "uUseTorches"),
        uLightPosRad: gl.getUniformLocation(this.prog1Gltf, "uLightPosRad"),
        uLightColor: gl.getUniformLocation(this.prog1Gltf, "uLightColor"),
        uOcclusionEnabled: gl.getUniformLocation(this.prog1Gltf, "uOcclusionEnabled"),
        uPlayerScreenPos: gl.getUniformLocation(this.prog1Gltf, "uPlayerScreenPos"),
        uPlayerViewDepth: gl.getUniformLocation(this.prog1Gltf, "uPlayerViewDepth"),
        uCursorScreenPos: gl.getUniformLocation(this.prog1Gltf, "uCursorScreenPos"),
        uCursorViewDepth: gl.getUniformLocation(this.prog1Gltf, "uCursorViewDepth"),
      };

      this.meshVao = gl.createVertexArray();
      this.meshVbo = gl.createBuffer();
      gl.bindVertexArray(this.meshVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.meshVbo);
      const stride = 13 * 4;
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 3, gl.FLOAT, false, stride, 0);
      gl.enableVertexAttribArray(1);
      gl.vertexAttribPointer(1, 3, gl.FLOAT, false, stride, 3 * 4);
      gl.enableVertexAttribArray(2);
      gl.vertexAttribPointer(2, 3, gl.FLOAT, false, stride, 6 * 4);
      gl.enableVertexAttribArray(3);
      gl.vertexAttribPointer(3, 4, gl.FLOAT, false, stride, 9 * 4);

      this.quadVao = gl.createVertexArray();
      this.quadVbo = gl.createBuffer();
      gl.bindVertexArray(this.quadVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.quadVbo);
      gl.bufferData(
        gl.ARRAY_BUFFER,
        new Float32Array([-1, -1, 1, -1, -1, 1, -1, 1, 1, -1, 1, 1]),
        gl.STATIC_DRAW
      );
      gl.enableVertexAttribArray(0);
      gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    }

    getFBO(w, h) {
      const key = `${w}x${h}`;
      if (this.fbos.has(key)) return this.fbos.get(key);
      const gl = this.gl;
      const fbo = gl.createFramebuffer();
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);

      const makeTex = () => {
        const tex = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, tex);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        return tex;
      };

      const texAlbedo = makeTex();
      const texNormDepth = makeTex();
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texAlbedo, 0);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT1, gl.TEXTURE_2D, texNormDepth, 0);

      const depthRb = gl.createRenderbuffer();
      gl.bindRenderbuffer(gl.RENDERBUFFER, depthRb);
      gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT16, w, h);
      gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depthRb);
      gl.drawBuffers([gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1]);

      const entry = { fbo, texAlbedo, texNormDepth, w, h };
      this.fbos.set(key, entry);
      return entry;
    }

    renderTwoPass(w, h, mv, proj, vertArrays, opts) {
      const gl = this.gl;
      if (!gl) return;
      if (this.canvas.width !== w || this.canvas.height !== h) {
        this.canvas.width = w;
        this.canvas.height = h;
      }

      const gbuf = this.getFBO(w, h);
      gl.bindFramebuffer(gl.FRAMEBUFFER, gbuf.fbo);
      gl.viewport(0, 0, w, h);
      gl.enable(gl.DEPTH_TEST);
      gl.disable(gl.CULL_FACE);
      gl.clearBufferfv(gl.COLOR, 0, new Float32Array([0, 0, 0, 0]));
      gl.clearBufferfv(gl.COLOR, 1, new Float32Array([0.5, 0.5, 1.0, 1.0]));
      gl.clear(gl.DEPTH_BUFFER_BIT);

      gl.useProgram(this.prog1);
      gl.uniformMatrix4fv(gl.getUniformLocation(this.prog1, "uModelView"), false, mv);
      gl.uniformMatrix4fv(gl.getUniformLocation(this.prog1, "uProj"), false, proj);
      gl.uniform1f(gl.getUniformLocation(this.prog1, "uUseTorches"), opts.useTorches ? 1.0 : 0.0);
      gl.uniform4fv(
        gl.getUniformLocation(this.prog1, "uLightPosRad"),
        opts.lightPosRad || new Float32Array(32)
      );
      gl.uniform4fv(
        gl.getUniformLocation(this.prog1, "uLightColor"),
        opts.lightColor || new Float32Array(32)
      );

      gl.bindVertexArray(this.meshVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.meshVbo);
      for (const verts of vertArrays) {
        if (!verts || verts.length === 0) continue;
        gl.bufferData(gl.ARRAY_BUFFER, verts, gl.DYNAMIC_DRAW);
        gl.drawArrays(gl.TRIANGLES, 0, verts.length / 13);
      }

      if (opts.gltfDraws && opts.gltfDraws.length > 0 && this.prog1Gltf) {
        const u = this.gltfUniforms;
        gl.useProgram(this.prog1Gltf);
        gl.uniformMatrix4fv(u.uModelView, false, mv);
        gl.uniformMatrix4fv(u.uProj, false, proj);
        gl.uniform1f(u.uUseTorches, opts.useTorches ? 1.0 : 0.0);
        gl.uniform4fv(u.uLightPosRad, opts.lightPosRad || new Float32Array(32));
        gl.uniform4fv(u.uLightColor, opts.lightColor || new Float32Array(32));
        gl.uniform1i(u.uBaseColorTex, 2);
        const occ = opts.occlusion || null;
        const pPos = (occ && occ.playerScreenPos) || [0, 0];
        const cPos = (occ && occ.cursorScreenPos) || [0, 0];
        gl.uniform2f(u.uPlayerScreenPos, pPos[0], pPos[1]);
        gl.uniform1f(u.uPlayerViewDepth, (occ && occ.playerViewDepth) || 0.0);
        gl.uniform2f(u.uCursorScreenPos, cPos[0], cPos[1]);
        gl.uniform1f(u.uCursorViewDepth, (occ && occ.cursorViewDepth) || 0.0);

        for (const d of opts.gltfDraws) {
          const pr = d.prim;
          gl.uniformMatrix4fv(u.uModel, false, d.modelMat);
          gl.uniform1f(u.uOcclusionEnabled, d.occlusionEnabled ? 1.0 : 0.0);
          gl.uniform1f(u.uUseSkinning, d.useSkinning ? 1.0 : 0.0);
          gl.uniform1f(u.uNormalOffset, d.normalOffset ?? 0.0);
          if (d.useSkinning && d.jointMats) {
            gl.uniform4fv(u.uJointRows, packJointRows(d.jointMats));
          }
          if (pr.tex) {
            gl.activeTexture(gl.TEXTURE2);
            gl.bindTexture(gl.TEXTURE_2D, pr.tex);
            gl.uniform1f(u.uHasTex, 1.0);
          } else {
            gl.uniform1f(u.uHasTex, 0.0);
          }
          const bcf = pr.baseColorFactor || [1, 1, 1, 1];
          gl.uniform4f(u.uBaseColorFactor, bcf[0], bcf[1], bcf[2], bcf[3]);
          const tint = d.tint || [1, 1, 1];
          gl.uniform3f(u.uTint, tint[0], tint[1], tint[2]);
          gl.uniform1f(u.uRecolorStrength, d.recolorStrength ?? 0.0);
          gl.uniform1f(u.uMetalness, d.metalness ?? pr.metalness ?? 0.0);
          gl.uniform1f(u.uVisState, d.visState ?? 1.0);
          gl.uniform1f(u.uSurfClass, d.surfClass ?? 2.0);

          gl.bindVertexArray(pr.vao);
          if (d.iboOverride) {
            gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, d.iboOverride);
            gl.drawElements(gl.TRIANGLES, d.drawCountOverride, pr.indexType, 0);
            gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, pr.ibo);
          } else if (pr.hasIndices) {
            gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, pr.ibo);
            gl.drawElements(gl.TRIANGLES, pr.drawCount, pr.indexType, 0);
          } else {
            gl.drawArrays(gl.TRIANGLES, 0, pr.drawCount);
          }
        }
        gl.bindVertexArray(null);
      }

      if (opts.contactShadows && opts.contactShadows.length > 0 && this.progShadow) {
        const su = this.shadowUniforms;
        gl.useProgram(this.progShadow);
        gl.uniformMatrix4fv(su.uModelView, false, mv);
        gl.uniformMatrix4fv(su.uProj, false, proj);
        gl.drawBuffers([gl.COLOR_ATTACHMENT0]);
        gl.depthMask(false);
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.DST_COLOR, gl.ZERO);
        gl.bindVertexArray(this.quadVao);
        for (const sh of opts.contactShadows) {
          gl.uniform4f(su.uShadowCenterRx, sh.x, sh.y, sh.z, sh.rx);
          gl.uniform2f(su.uShadowRzStr, sh.rz, sh.strength);
          gl.drawArrays(gl.TRIANGLES, 0, 6);
        }
        gl.disable(gl.BLEND);
        gl.depthMask(true);
        gl.drawBuffers([gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1]);
      }

      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(0, 0, w, h);
      gl.disable(gl.DEPTH_TEST);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);

      gl.useProgram(this.prog2);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, gbuf.texAlbedo);
      gl.uniform1i(gl.getUniformLocation(this.prog2, "uAlbedoTex"), 0);

      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, gbuf.texNormDepth);
      gl.uniform1i(gl.getUniformLocation(this.prog2, "uNormDepthTex"), 1);

      gl.uniform2f(gl.getUniformLocation(this.prog2, "uTexelSize"), 1.0 / w, 1.0 / h);
      gl.uniform1f(gl.getUniformLocation(this.prog2, "uLightLevel"), opts.lightLevel ?? 1.0);
      gl.uniform1f(gl.getUniformLocation(this.prog2, "uDepthThresh"), opts.depthThresh ?? 0.022);
      gl.uniform1f(gl.getUniformLocation(this.prog2, "uIsScene"), opts.isScene ? 1.0 : 0.0);
      gl.uniform1f(gl.getUniformLocation(this.prog2, "uIsIcon"), opts.isIcon ? 1.0 : 0.0);

      gl.bindVertexArray(this.quadVao);
      gl.drawArrays(gl.TRIANGLES, 0, 6);
    }
  }

  const core = new SharedWebGL2Core();

  // --- Paper Doll Portrait Baker ---
  class SpriteBakerEngine {
    constructor() {
      this.cache = new Map();
      this.maxCache = 180;
    }

    cacheKey(actor, frameIdx, res, facingOverride, poseOverride) {
      const f = facingOverride || actor.facing || [1, 0];
      const fIdx = Number.isFinite(frameIdx) ? frameIdx : 0;
      const armKey = (actor.visual_armour || [])
        .map((p) => `${p.zone}:${p.armour_class}:${p.silhouette}:${p.color_rgb.join(",")}`)
        .join("|");
      const clk = actor.visual_cloak ? actor.visual_cloak.color_rgb.join(",") : "";
      const mh = actor.visual_main_hand
        ? `${actor.visual_main_hand.silhouette}:${actor.visual_main_hand.color_rgb.join(",")}`
        : "";
      const oh = actor.visual_off_hand
        ? `${actor.visual_off_hand.silhouette}:${actor.visual_off_hand.color_rgb.join(",")}`
        : "";
      const pal = actor.palette_overrides ? JSON.stringify(actor.palette_overrides) : "";
      const pose = poseOverride || actor.anim_state || "idle";
      const qFlag = window.QuaterniusAssets && window.QuaterniusAssets.isReady() ? 1 : 0;
      return `q${qFlag}:${actor.model_id || ""}:${actor.model_scale || 1}:${pal}:${armKey}:${clk}:${mh}:${oh}:${actor.stance_pose}:${pose}:${f[0]},${f[1]}:${fIdx % 4}:${res}`;
    }

    bake(actor, frameIdx, opts = {}) {
      const res = opts.res || 80;
      const fIdx = Number.isFinite(frameIdx) ? frameIdx : 0;
      const facing = opts.facingOverride || actor.facing;
      const poseOverride = opts.poseOverride || "idle";
      const portraitZoom = Boolean(opts.portraitZoom);
      const key = this.cacheKey(actor, fIdx, res, facing, poseOverride) + (portraitZoom ? ":p" : "");

      if (this.cache.has(key)) {
        const hit = this.cache.get(key);
        this.cache.delete(key);
        this.cache.set(key, hit);
        core.status.cacheHits += 1;
        return hit;
      }
      if (!core.gl) return null;

      const actorForMesh = facing === actor.facing ? actor : { ...actor, facing };
      const bakeActor = portraitZoom
        ? { ...actorForMesh, visual_main_hand: null, visual_off_hand: null }
        : actorForMesh;
      const bp = ModelEngine.get(actor.model_id);
      const estH = (bp ? bp.idleHeight : 1.7) * (actor.model_scale || 1.0);
      const orthoH = portraitZoom ? Math.max(0.56, estH * 0.36) : Math.max(1.25, estH * 1.32);
      const halfH = orthoH * 0.5;
      const texelWorld = orthoH / res;

      const rawCenterY = portraitZoom ? -estH * 0.84 : -estH * 0.44;
      const snappedY = Math.round(rawCenterY / texelWorld) * texelWorld;
      let mv = mat4Translate(mat4Identity(), 0, snappedY, -4.0);
      mv = mat4RotateX(mv, portraitZoom ? 8 * DEG2RAD : PAPERDOLL_PITCH_RAD);
      const proj = mat4Ortho(-halfH, halfH, -halfH, halfH, 0.5, 10.0);

      if (window.QuaterniusAssets && window.QuaterniusAssets.isReady()) {
        const qDraws = window.QuaterniusAssets.buildActorDraws(bakeActor, mat4Identity(), 1.0, {
          poseOverride,
          animType: opts.animType || null,
          animProgress: opts.animProgress || 0,
          timeSec: 0,
          phaseOffset: 0,
          idleHeight: bp ? bp.idleHeight : 1.7,
        });
        core.renderTwoPass(res, res, mv, proj, [], {
          useTorches: false,
          lightLevel: 1.0,
          depthThresh: 0.022,
          isScene: false,
          gltfDraws: qDraws,
        });
      } else {
        const mb = new MeshBuilder();
        appendBlueprintMesh(mb, bakeActor, fIdx, mat4Identity(), 1.0, {
          poseOverride,
          animType: opts.animType || null,
          animProgress: opts.animProgress || 0,
        });
        const verts = new Float32Array(mb.verts);
        core.renderTwoPass(res, res, mv, proj, [verts], {
          useTorches: false,
          lightLevel: 1.0,
          depthThresh: 0.022,
          isScene: false,
        });
      }

      const out = document.createElement("canvas");
      out.width = res;
      out.height = res;
      const octx = out.getContext("2d");
      octx.imageSmoothingEnabled = false;
      octx.drawImage(core.canvas, 0, 0);

      if (this.cache.size >= this.maxCache) {
        this.cache.delete(this.cache.keys().next().value);
      }
      this.cache.set(key, out);
      core.status.bakedCount += 1;
      core.status.cacheSize = this.cache.size;
      return out;
    }
  }

  function packPointLights(playerActor, lightsList, focusX, focusZ, timeSec = 0) {
    const posRad = new Float32Array(32);
    const colors = new Float32Array(32);
    let idx = 0;
    if (playerActor) {
      posRad[0] = playerActor.x + playerActor.w * 0.5;
      posRad[1] = 1.4;
      posRad[2] = playerActor.y + playerActor.h * 0.5;
      posRad[3] = playerActor.light_radius || 7.2;
      colors[0] = 1.0;
      colors[1] = 0.85;
      colors[2] = 0.65;
      colors[3] = 1.0;
      idx = 1;
    }
    const sorted = [...(lightsList || [])].sort((a, b) => {
      const da = (a.x - focusX) * (a.x - focusX) + (a.z - focusZ) * (a.z - focusZ);
      const db = (b.x - focusX) * (b.x - focusX) + (b.z - focusZ) * (b.z - focusZ);
      return da - db;
    });
    for (const l of sorted) {
      if (idx >= 8) break;
      let intensity = 1.0;
      if (l.flicker > 0 && l.pulse_hz > 0) {
        intensity = 1.0 + Math.sin(timeSec * Math.PI * 2 * l.pulse_hz + (l.phase || 0)) * l.flicker;
      }
      posRad[idx * 4 + 0] = l.x;
      posRad[idx * 4 + 1] = l.y;
      posRad[idx * 4 + 2] = l.z;
      posRad[idx * 4 + 3] = l.radius || 6.0;
      const rgb = l.rgb || [255, 212, 160];
      colors[idx * 4 + 0] = (rgb[0] ?? 255) / 255;
      colors[idx * 4 + 1] = (rgb[1] ?? 212) / 255;
      colors[idx * 4 + 2] = (rgb[2] ?? 160) / 255;
      colors[idx * 4 + 3] = intensity;
      idx += 1;
    }
    return { lightPosRad: posRad, lightColor: colors };
  }

  // --- Unified 3D Tactical Scene Renderer ---
  class UnifiedSceneRenderer {
    constructor() {
      this.cachedHash = null;
      this.cachedEnv = null;
      this.lastCam = null;
    }

    getGL() {
      return core.gl;
    }

    isAnimating() {
      return DoorSwing.isAnimating()
        || !!(window.RagdollPhysics && window.RagdollPhysics.hasActiveRagdolls());
    }

    render(targetCanvas, state, opts) {
      if (!core.gl || !state) return;

      const themeId = TileModelEngine.theme ? TileModelEngine.theme.theme_id : "none";
      const qFlag = window.QuaterniusAssets && window.QuaterniusAssets.isReady() ? 1 : 0;
      let curBuildingId = "none";
      const pl = (state.actors || []).find((a) => a.is_player);
      if (pl && Array.isArray(state.building_ids)) {
        const bw = state.width;
        for (let dy = 0; dy < pl.h && curBuildingId === "none"; dy++) {
          for (let dx = 0; dx < pl.w && curBuildingId === "none"; dx++) {
            const bid = state.building_ids[(pl.y + dy) * bw + (pl.x + dx)];
            if (bid !== null && bid !== undefined) curBuildingId = String(bid);
          }
        }
      }
      const macroKey = state.world_map ? `${state.world_map.current_x},${state.world_map.current_y}` : "nomap";
      const extKey = (state.props || [])
        .filter((pr) => pr.extinguished)
        .map((pr) => pr.id || `${pr.x},${pr.y}`)
        .join(",");
      const envKey = `q${qFlag}:b${curBuildingId}:${state.zone_id || "Keep"}:${macroKey}:${themeId}:${TileModelEngine.blueprints.size}:${state.state_hash}:${state.explored.length}:${(state.decals || []).length}:${(state.ground_items || []).length}:${(state.props || []).length}:x${extKey}`;
      if (this.cachedHash !== envKey) {
        this.cachedEnv = buildStaticEnvironment(state);
        this.cachedHash = envKey;
      }

      const preset = ZOOM_PRESETS[opts.zoomPreset] || ZOOM_PRESETS.Medium;
      const pixelScale = opts.pixelScale || 3;

      // Fixed 856x480 (16:9 widescreen 480p retro PC) internal framebuffer
      const intW = RENDER_W;
      const intH = RENDER_H;
      const canvasScale = Math.max(1, Math.floor(pixelScale / 2));
      const displayW = intW * canvasScale;
      const displayH = intH * canvasScale;
      const renderW = intW + 2;
      const renderH = intH + 2;

      const orthoH = preset.orthoH;
      const orthoW = orthoH * (intW / intH);
      const texelW = orthoW / intW;
      const texelH = orthoH / intH;

      const camX = opts.camX;
      const camZ = opts.camZ;
      const camY = 0.0;

      const sinP = Math.sin(SCENE_PITCH_RAD);
      const cosP = Math.cos(SCENE_PITCH_RAD);
      const sinY = Math.sin(SCENE_YAW_RAD);
      const cosY = Math.cos(SCENE_YAW_RAD);
      const viewProjX = cosY * camX + sinY * camZ;
      const viewProjY = (sinY * camX - cosY * camZ) * sinP - camY * cosP;
      const viewProjZ = (-sinY * camX + cosY * camZ) * cosP;

      const snappedX = Math.round(viewProjX / texelW) * texelW;
      const snappedY = Math.round(viewProjY / texelH) * texelH;
      const fracTexelX = (viewProjX - snappedX) / texelW;
      const fracTexelY = (viewProjY - snappedY) / texelH;

      let mv = mat4Translate(mat4Identity(), -snappedX, -snappedY, -42.0 - viewProjZ);
      mv = mat4RotateX(mv, SCENE_PITCH_RAD);
      mv = mat4RotateY(mv, SCENE_YAW_RAD);

      const halfW = (orthoW * (renderW / intW)) * 0.5;
      const halfH = (orthoH * (renderH / intH)) * 0.5;
      const proj = mat4Ortho(-halfW, halfW, -halfH, halfH, 1.0, 100.0);

      const dyn = buildDynamicScene(
        state,
        this.cachedEnv,
        opts.hoverTile,
        opts.displayTick !== undefined ? opts.displayTick : state.world_tick,
        opts.animOverrides,
        opts.mouseIntent,
        opts.liveDeathIds,
        opts.showVisionCones,
        opts.activeNoiseWaves,
        opts.nowMs,
        opts.activeProjectiles,
        opts.spellPreviewTiles,
        opts.spellPreviewOverchannel,
        opts.channelHoverMode,
        opts.spellOrigin,
        opts.spellForce,
        opts.spellMaxReach,
        opts.spellOutOfReach,
        opts.spellUnformed,
        opts.spellKineticPreview
      );

      const p = state.actors.find((a) => a.is_player);
      const curTick = opts.displayTick !== undefined ? opts.displayTick : (state.world_tick || 0);
      const { lightPosRad, lightColor } = packPointLights(p, dyn.lights, camX, camZ, curTick * 0.01);

      const projectOcclusionTarget = (wx, wy, wz) => {
        const vx = mv[0] * wx + mv[4] * wy + mv[8] * wz + mv[12];
        const vy = mv[1] * wx + mv[5] * wy + mv[9] * wz + mv[13];
        const vz = mv[2] * wx + mv[6] * wy + mv[10] * wz + mv[14];
        const vw = mv[3] * wx + mv[7] * wy + mv[11] * wz + mv[15];
        const cx = proj[0] * vx + proj[4] * vy + proj[8] * vz + proj[12] * vw;
        const cy = proj[1] * vx + proj[5] * vy + proj[9] * vz + proj[13] * vw;
        const cz = proj[2] * vx + proj[6] * vy + proj[10] * vz + proj[14] * vw;
        const cw = proj[3] * vx + proj[7] * vy + proj[11] * vz + proj[15] * vw || 1.0;
        const ndcX = cx / cw;
        const ndcY = cy / cw;
        const ndcZ = cz / cw;
        return {
          screenPos: [(ndcX * 0.5 + 0.5) * renderW, (ndcY * 0.5 + 0.5) * renderH],
          viewDepth: Math.max(0.0, Math.min(0.98, (ndcZ * 0.5 + 0.5) * 0.98)),
        };
      };

      const pOv = (p && opts.animOverrides && opts.animOverrides[p.id]) || null;
      const pDrawX = (pOv && pOv.drawX !== undefined) ? pOv.drawX : (p ? p.x : 0);
      const pDrawY = (pOv && pOv.drawY !== undefined) ? pOv.drawY : (p ? p.y : 0);
      const pOcc = p ? projectOcclusionTarget(pDrawX + p.w * 0.5, 0.85, pDrawY + p.h * 0.5) : null;
      const cOcc = opts.hoverTile ? projectOcclusionTarget(opts.hoverTile.x + 0.5, 0.45, opts.hoverTile.y + 0.5) : null;

      core.renderTwoPass(renderW, renderH, mv, proj, [this.cachedEnv.verts, dyn.verts], {
        useTorches: true,
        lightPosRad,
        lightColor,
        lightLevel: 1.0,
        depthThresh: 0.0085,
        isScene: true,
        occlusion: {
          playerScreenPos: pOcc ? pOcc.screenPos : [0, 0],
          playerViewDepth: pOcc ? pOcc.viewDepth : 0.0,
          cursorScreenPos: cOcc ? cOcc.screenPos : [0, 0],
          cursorViewDepth: cOcc ? cOcc.viewDepth : 0.0,
        },
        gltfDraws: [...(this.cachedEnv.groundGltfDraws || []), ...(dyn.gltfDraws || [])],
        contactShadows: dyn.contactShadows || [],
      });

      if (targetCanvas.width !== displayW || targetCanvas.height !== displayH) {
        targetCanvas.width = displayW;
        targetCanvas.height = displayH;
      }

      const ctx = targetCanvas.getContext("2d");
      ctx.imageSmoothingEnabled = false;
      ctx.clearRect(0, 0, displayW, displayH);
      const offsetX = Math.round((-1 - fracTexelX) * canvasScale);
      const offsetY = Math.round((-1 + fracTexelY) * canvasScale);
      ctx.drawImage(
        core.canvas,
        0, 0, renderW, renderH,
        offsetX, offsetY, renderW * canvasScale, renderH * canvasScale
      );

      this.lastCam = { camX, camZ, orthoW, orthoH, sinP, sinY, cosY };

      core.status.pixelScale = pixelScale;
      core.status.fullScreenPixelHud = true;
      core.status.virtualWidth = VIRTUAL_W;
      core.status.virtualHeight = VIRTUAL_H;
      core.status.internalWidth = intW;
      core.status.internalHeight = intH;
      core.status.actorDrawCount = dyn.actorDrawCount;

      targetCanvas.setAttribute("data-webgl2", String(core.status.webgl2));
      targetCanvas.setAttribute("data-unified-3d", "true");
      targetCanvas.setAttribute("data-exact-integer-upscale", "true");
      targetCanvas.setAttribute("data-full-screen-pixel-hud", "true");
      targetCanvas.setAttribute("data-virtual-width", String(VIRTUAL_W));
      targetCanvas.setAttribute("data-virtual-height", String(VIRTUAL_H));
      targetCanvas.setAttribute("data-pixel-scale", String(pixelScale));
      targetCanvas.setAttribute("data-internal-width", String(intW));
      targetCanvas.setAttribute("data-internal-height", String(intH));
      targetCanvas.setAttribute("data-texel-snapped", "true");
      targetCanvas.setAttribute("data-actor-draw-count", String(dyn.actorDrawCount));
    }

    pickWorldVirtual(vx, vy) {
      if (!this.lastCam) return null;
      const ndcX = (vx / VIRTUAL_W) * 2 - 1;
      const ndcY = 1 - (vy / VIRTUAL_H) * 2;
      const u = ndcX * (this.lastCam.orthoW * 0.5);
      const v = (ndcY * (this.lastCam.orthoH * 0.5)) / this.lastCam.sinP;
      const worldX = this.lastCam.camX + this.lastCam.cosY * u + this.lastCam.sinY * v;
      const worldZ = this.lastCam.camZ + this.lastCam.sinY * u - this.lastCam.cosY * v;
      return { wx: worldX, wz: worldZ, tx: Math.floor(worldX), ty: Math.floor(worldZ) };
    }

    pickTileVirtual(vx, vy) {
      const w = this.pickWorldVirtual(vx, vy);
      return w ? { x: w.tx, y: w.ty } : null;
    }

    pickTile(clientX, clientY, rect) {
      if (!this.lastCam || !rect || rect.width <= 0 || rect.height <= 0) return null;
      const vx = ((clientX - rect.left) / rect.width) * VIRTUAL_W;
      const vy = ((clientY - rect.top) / rect.height) * VIRTUAL_H;
      return this.pickTileVirtual(vx, vy);
    }

    worldToVirtual(wx, wy, wz) {
      if (!this.lastCam) return null;
      const dx = wx - this.lastCam.camX;
      const dz = wz - this.lastCam.camZ;
      const u = this.lastCam.cosY * dx + this.lastCam.sinY * dz;
      const v = this.lastCam.sinY * dx - this.lastCam.cosY * dz;
      const cosP = Math.cos(SCENE_PITCH_RAD);
      const vyWorld = wy * cosP + v * this.lastCam.sinP;
      const ndcX = u / (this.lastCam.orthoW * 0.5);
      const ndcY = vyWorld / (this.lastCam.orthoH * 0.5);
      return {
        vx: (ndcX * 0.5 + 0.5) * VIRTUAL_W,
        vy: (1 - (ndcY * 0.5 + 0.5)) * VIRTUAL_H,
      };
    }
  }

  // --- /model-lab Multi-Angle Studio & Lineup Renderer ---
  // Lab gear presets are served by `/api/lab_gear` (resolved from data/model_lab_gear.json + ContentRegistry).
  function makeLabActor(bp, pose, gear) {
    const preset = gear && typeof gear === "object" ? gear : null;
    const isPlayer = !!(window.QuaterniusAssets && window.QuaterniusAssets.isPlayerModel(bp.id));
    return {
      model_id: bp.id,
      model_scale: 1.0,
      is_player: isPlayer,
      anim_state: pose || "idle",
      stance_pose: "balanced",
      facing: [0, 1],
      visual_armour: (preset && preset.armour) || [],
      visual_cloak: (preset && preset.cloak) || null,
      visual_main_hand: (preset && preset.mh) || null,
      visual_off_hand: (preset && preset.oh) || null,
      attack_style: (preset && preset.attack_style) || null,
    };
  }

  function appendLabFloor(mb, minX, maxX, minZ, maxZ) {
    mb.visState = 1.0;
    mb.surfaceClass = SURF_ENV;
    const x0 = Math.floor(minX);
    const x1 = Math.ceil(maxX);
    const z0 = Math.floor(minZ);
    const z1 = Math.ceil(maxZ);
    for (let z = z0; z < z1; z++) {
      for (let x = x0; x < x1; x++) {
        mb.addFlatRect(x, 0.0, z, x + 1, z + 1, [66, 72, 84], 0.0);
        const h = tileHash(x + 17, z + 31);
        const s = 104 + Math.floor(h * 16);
        mb.addFlatRect(x + 0.04, 0.008, z + 0.04, x + 0.96, z + 0.96, [s, s + 6, s + 16], 0.04);
      }
    }
  }

  class ModelLabRenderer {
    renderLineup(targetCanvas, modelIds, opts = {}) {
      if (!core.gl) return [];
      const intW = RENDER_W;
      const intH = RENDER_H;
      const pixelScale = opts.pixelScale || 2;
      const pose = opts.pose || "idle";
      const gear = opts.gear || null;

      const bps = modelIds.map((id) => ModelEngine.get(id)).filter(Boolean);
      if (bps.length === 0) return [];

      // Lay out creatures side-by-side in world space scaled to their true 0.5m footprint widths
      const positions = [];
      let curX = 0;
      let maxH = 1.6;
      for (let i = 0; i < bps.length; i++) {
        const bp = bps[i];
        const w = Math.max(bp.footprint ? bp.footprint[0] : 2, bp.idleWidth || 1.0);
        maxH = Math.max(maxH, bp.idleHeight || 1.6);
        if (i > 0) curX += w * 0.5 + 0.95;
        positions.push({ bp, x: curX, w });
        curX += w * 0.5;
      }
      const centerShift = (positions[0].x + positions[positions.length - 1].x) * 0.5;
      for (const p of positions) p.x -= centerShift;

      const spanW = (positions[positions.length - 1].x - positions[0].x) + 4.4;
      const minOrthoWFromH = Math.max(2.6, maxH * 1.65) * (intW / intH);
      const orthoW = Math.max(8.5, spanW, minOrthoWFromH);
      const orthoH = orthoW * (intH / intW);

      const mb = new MeshBuilder();
      appendLabFloor(mb, -orthoW * 0.55, orthoW * 0.55, -3.5, 3.5);
      const gltfDraws = [];
      const qReady = !!(window.QuaterniusAssets && window.QuaterniusAssets.isReady());

      for (const item of positions) {
        const actor = makeLabActor(item.bp, pose, gear);
        const rootMat = mat4Translate(mat4Identity(), item.x, 0.012, 0.0);
        const animType = opts.animMode && opts.animMode !== "static" ? opts.animMode : null;
        const animProg = opts.animProgress || 0;
        let poseOverride = pose;
        if (qReady && window.SwordplaySolver && animType !== "walk") {
          const sw = resolveActorSwordplaySpec(actor, window.QuaterniusAssets, window.SwordplaySolver, item.bp.idleHeight);
          if (sw) {
            const solved = window.SwordplaySolver.evaluateFighterPose(sw.gltfModel, {
              mode: animType === "attack" ? "attack" : "guard",
              zone: "mid",
              progress: animProg,
              attackStyle: sw.attackStyle,
              contactY: sw.contactY,
              tipY: sw.tipY,
              hasOffhand: sw.hasOffhand,
              offhandIsShield: sw.offhandIsShield,
              hasCloak: sw.hasCloak,
              targetDistance: (sw.isArchery ? 4.5 : 1.45) / Math.max(0.2, sw.scale),
              bowstring: sw.bowstring,
              bowRestNockZ: sw.bowRestNockZ,
              bowMaxDraw: sw.bowMaxDraw,
            });
            if (solved) {
              poseOverride = solved;
              if (solved.archery) {
                let wModelMat = mat4RotateY(rootMat, -0.42);
                wModelMat = mat4Translate(wModelMat, 0, -(sw.gltfModel.minY || 0) * sw.scale, 0);
                wModelMat = mat4Scale(wModelMat, sw.scale, sw.scale, sw.scale);
                appendArcheryProps(mb, wModelMat, solved, actor.visual_main_hand, 1.0);
              }
            }
          }
        }
        const qDraws = qReady ? window.QuaterniusAssets.buildActorDraws(actor, rootMat, 1.0, {
          yawOverride: -0.42,
          poseOverride,
          animType,
          animProgress: animProg,
          timeSec: 0,
          phaseOffset: 0,
          idleHeight: item.bp.idleHeight,
        }) : [];
        if (qDraws && qDraws.length > 0) {
          gltfDraws.push(...qDraws);
        } else {
          appendBlueprintMesh(mb, actor, 0, rootMat, 1.0, {
            yawOverride: -0.42,
            exactPose: true,
            animType,
            animProgress: animProg,
            debugJoints: !!opts.debugJoints,
          });
        }
      }

      const pitchRad = 24 * DEG2RAD;
      const texelH = orthoH / intH;
      const rawCamY = -Math.max(0.92, maxH * 0.44);
      const snappedY = Math.round(rawCamY / texelH) * texelH;
      let mv = mat4Translate(mat4Identity(), 0, snappedY, -14.0);
      mv = mat4RotateX(mv, pitchRad);
      const proj = mat4Ortho(-orthoW * 0.5, orthoW * 0.5, -orthoH * 0.5, orthoH * 0.5, 0.5, 36.0);

      core.renderTwoPass(intW, intH, mv, proj, [new Float32Array(mb.verts)], {
        useTorches: false,
        lightLevel: 1.05,
        depthThresh: 0.016,
        isScene: true,
        gltfDraws,
      });

      const dispW = intW;
      const dispH = intH;
      if (targetCanvas.width !== dispW || targetCanvas.height !== dispH) {
        targetCanvas.width = dispW;
        targetCanvas.height = dispH;
      }
      const ctx = targetCanvas.getContext("2d");
      ctx.imageSmoothingEnabled = false;
      ctx.clearRect(0, 0, dispW, dispH);
      ctx.drawImage(core.canvas, 0, 0, intW, intH, 0, 0, dispW, dispH);

      return positions.map((p) => ({
        id: p.bp.id,
        name: p.bp.name,
        footprint: p.bp.footprint,
        vx: Math.round(((p.x / (orthoW * 0.5)) * 0.5 + 0.5) * VIRTUAL_W),
      }));
    }

    renderTurntable(targetCanvas, modelId, opts = {}) {
      if (!core.gl) return;
      const bp = ModelEngine.get(modelId);
      if (!bp) return;

      const intW = RENDER_W;
      const intH = RENDER_H;
      const cellW = intW / 2;
      const cellH = intH / 2;
      const pose = opts.pose || "idle";
      const gear = opts.gear || null;

      const dispW = intW;
      const dispH = intH;
      if (targetCanvas.width !== dispW || targetCanvas.height !== dispH) {
        targetCanvas.width = dispW;
        targetCanvas.height = dispH;
      }
      const ctx = targetCanvas.getContext("2d");
      ctx.imageSmoothingEnabled = false;
      ctx.clearRect(0, 0, dispW, dispH);

      const estH = Math.max(bp.idleHeight || 1.4, (bp.idleWidth || 1.0) * 0.78);
      const orthoH = Math.max(1.35, estH * 1.68);
      const orthoW = orthoH * (cellW / cellH);

      const angles = [
        { label: "FRONT 3/4", yaw: 32 * DEG2RAD, pitch: 22 * DEG2RAD, qx: 0, qy: 0 },
        { label: "SIDE PROFILE", yaw: 90 * DEG2RAD, pitch: 10 * DEG2RAD, qx: 1, qy: 0 },
        { label: "BACK 3/4", yaw: 148 * DEG2RAD, pitch: 22 * DEG2RAD, qx: 0, qy: 1 },
        { label: "IN-GAME ISO", yaw: 45 * DEG2RAD, pitch: 30 * DEG2RAD, qx: 1, qy: 1 },
      ];

      const actor = makeLabActor(bp, pose, gear);
      const floorExtent = Math.max(2, Math.ceil(orthoW * 0.55));
      const qReady = !!(window.QuaterniusAssets && window.QuaterniusAssets.isReady());

      for (const ang of angles) {
        const mb = new MeshBuilder();
        appendLabFloor(mb, -floorExtent, floorExtent, -floorExtent, floorExtent);
        const rootMat = mat4Translate(mat4Identity(), 0, 0.012, 0);
        const animType = opts.animMode && opts.animMode !== "static" ? opts.animMode : null;
        const animProg = opts.animProgress || 0;
        let poseOverride = pose;
        if (qReady && window.SwordplaySolver && animType !== "walk") {
          const sw = resolveActorSwordplaySpec(actor, window.QuaterniusAssets, window.SwordplaySolver, bp.idleHeight);
          if (sw) {
            const solved = window.SwordplaySolver.evaluateFighterPose(sw.gltfModel, {
              mode: animType === "attack" ? "attack" : "guard",
              zone: "mid",
              progress: animProg,
              attackStyle: sw.attackStyle,
              contactY: sw.contactY,
              tipY: sw.tipY,
              hasOffhand: sw.hasOffhand,
              offhandIsShield: sw.offhandIsShield,
              hasCloak: sw.hasCloak,
              targetDistance: (sw.isArchery ? 4.5 : 1.45) / Math.max(0.2, sw.scale),
              bowstring: sw.bowstring,
              bowRestNockZ: sw.bowRestNockZ,
              bowMaxDraw: sw.bowMaxDraw,
            });
            if (solved) {
              poseOverride = solved;
              if (solved.archery) {
                let wModelMat = mat4RotateY(rootMat, ang.yaw);
                wModelMat = mat4Translate(wModelMat, 0, -(sw.gltfModel.minY || 0) * sw.scale, 0);
                wModelMat = mat4Scale(wModelMat, sw.scale, sw.scale, sw.scale);
                appendArcheryProps(mb, wModelMat, solved, actor.visual_main_hand, 1.0);
              }
            }
          }
        }
        const gltfDraws = qReady ? window.QuaterniusAssets.buildActorDraws(actor, rootMat, 1.0, {
          yawOverride: ang.yaw,
          poseOverride,
          animType,
          animProgress: animProg,
          timeSec: 0,
          phaseOffset: 0,
          idleHeight: bp.idleHeight,
        }) : [];
        if (!gltfDraws || gltfDraws.length === 0) {
          appendBlueprintMesh(mb, actor, 0, rootMat, 1.0, {
            yawOverride: ang.yaw,
            exactPose: true,
            animType,
            animProgress: animProg,
            debugJoints: !!opts.debugJoints,
          });
        }

        const texelH = orthoH / cellH;
        const rawY = -estH * 0.42;
        const snappedY = Math.round(rawY / texelH) * texelH;
        let mv = mat4Translate(mat4Identity(), 0, snappedY, -10.0);
        mv = mat4RotateX(mv, ang.pitch);
        const proj = mat4Ortho(-orthoW * 0.5, orthoW * 0.5, -orthoH * 0.5, orthoH * 0.5, 0.5, 28.0);

        core.renderTwoPass(cellW, cellH, mv, proj, [new Float32Array(mb.verts)], {
          useTorches: false,
          lightLevel: 1.05,
          depthThresh: 0.018,
          isScene: true,
          gltfDraws,
        });

        ctx.drawImage(
          core.canvas,
          0, 0, cellW, cellH,
          ang.qx * cellW,
          ang.qy * cellH,
          cellW,
          cellH
        );
      }
      return angles;
    }

    renderEnvProps(targetCanvas, tileIds, opts = {}) {
      if (!core.gl) return [];
      const intW = RENDER_W;
      const intH = RENDER_H;
      const pixelScale = opts.pixelScale || 2;
      const timeSec = opts.timeSec || 0;
      const doorState = opts.doorState || "closed";
      const wallState = opts.wallState || "full";

      const bps = tileIds.map((id) => TileModelEngine.get(id)).filter(Boolean);
      if (bps.length === 0) return [];

      const cols = Math.min(6, Math.max(1, Math.ceil(bps.length / 2)));
      const rows = Math.ceil(bps.length / cols);
      const cellSpacingX = 2.95;
      const cellSpacingZ = 3.2;

      const positions = [];
      for (let i = 0; i < bps.length; i++) {
        const bp = bps[i];
        const col = i % cols;
        const row = Math.floor(i / cols);
        const x = (col - (cols - 1) * 0.5) * cellSpacingX;
        const z = (row - (rows - 1) * 0.5) * cellSpacingZ;
        positions.push({ bp, x, z });
      }

      const spanW = cols * cellSpacingX + 2.4;
      const orthoW = Math.max(11.0, spanW);
      const orthoH = orthoW * (intH / intW);

      const mb = new MeshBuilder();
      appendLabFloor(mb, -orthoW * 0.6, orthoW * 0.6, -rows * cellSpacingZ * 0.7 - 2.0, rows * cellSpacingZ * 0.7 + 2.0);

      const lights = [];
      for (let i = 0; i < positions.length; i++) {
        const item = positions[i];
        let stateName = item.bp.default_state || null;
        if (item.bp.states && item.bp.states[doorState]) stateName = doorState;
        else if (item.bp.states && item.bp.states[wallState]) stateName = wallState;
        const rootMat = mat4Translate(mat4Identity(), item.x, 0.012, item.z);
        const le = appendTileBlueprintMesh(mb, item.bp, rootMat, 1.0, {
          stateName,
          timeSec,
          phaseOffset: i * 0.85,
          tileHashVal: 0.35,
        });
        if (le) lights.push(le);
      }

      const pitchRad = 28 * DEG2RAD;
      const texelH = orthoH / intH;
      const rawCamY = -0.85;
      const snappedY = Math.round(rawCamY / texelH) * texelH;
      let mv = mat4Translate(mat4Identity(), 0, snappedY, -16.0);
      mv = mat4RotateX(mv, pitchRad);
      const proj = mat4Ortho(-orthoW * 0.5, orthoW * 0.5, -orthoH * 0.5, orthoH * 0.5, 0.5, 40.0);

      const { lightPosRad, lightColor } = packPointLights(null, lights, 0, 0, timeSec);
      core.renderTwoPass(intW, intH, mv, proj, [new Float32Array(mb.verts)], {
        useTorches: true,
        lightPosRad,
        lightColor,
        lightLevel: 1.0,
        depthThresh: 0.016,
        isScene: true,
      });

      const dispW = intW;
      const dispH = intH;
      if (targetCanvas.width !== dispW || targetCanvas.height !== dispH) {
        targetCanvas.width = dispW;
        targetCanvas.height = dispH;
      }
      const ctx = targetCanvas.getContext("2d");
      ctx.imageSmoothingEnabled = false;
      ctx.clearRect(0, 0, dispW, dispH);
      ctx.drawImage(core.canvas, 0, 0, intW, intH, 0, 0, dispW, dispH);

      const sinP = Math.sin(pitchRad);
      const cosP = Math.cos(pitchRad);
      return positions.map((p) => {
        const vyWorld = (-0.18) * cosP - p.z * sinP - snappedY;
        const vx = Math.round(((p.x / (orthoW * 0.5)) * 0.5 + 0.5) * VIRTUAL_W);
        const vy = Math.round((1 - (vyWorld / (orthoH * 0.5)) * 0.5 - 0.5) * VIRTUAL_H);
        return { id: p.bp.id, name: p.bp.name, vx, vy };
      });
    }
  }

  // --- Procedural 3D Item Icon Baker ---
  class ItemIconBakerEngine {
    constructor() {
      this.blueprints = {};
      this.cache = new Map();
      this.maxCache = 512;
      this.status = {
        loadedCount: 0,
        bakedCount: 0,
      };
    }

    register(itemModelsMap) {
      if (!itemModelsMap || typeof itemModelsMap !== "object") return;
      this.blueprints = itemModelsMap;
      this.cache.clear();
      this.status.loadedCount = Object.keys(this.blueprints).length;
    }

    getAllIds() {
      return Object.keys(this.blueprints).sort();
    }

    getBlueprint(id) {
      return this.blueprints[id] || null;
    }

    getItemBlueprint(itemView) {
      const modelId = itemView && (itemView.icon_model_id || itemView.silhouette);
      return (modelId && this.blueprints[modelId]) || null;
    }

    getMountMatrix(baseMat, itemView, mode = "hand") {
      const bp = this.getItemBlueprint(itemView);
      if (!bp) return baseMat;
      if (mode === "hand") {
        const gripOffset = bp.grip_offset || [0, 0, 0];
        const gripRotation = bp.grip_rot_deg || [77, 0, 0];
        const scale = (bp.hand_scale ?? 1.0) * (bp.scale || 1.0);
        let mounted = applyLocalTransform(baseMat, gripOffset, gripRotation);
        mounted = mat4Scale(mounted, scale, scale, scale);
        const anchor = bp.grip_anchor || [0, 0, 0];
        return mat4Translate(mounted, -anchor[0], -anchor[1], -anchor[2]);
      }
      if (mode === "ground") {
        const rotation = bp.ground_rot_deg || [90, 0, 0];
        const scale = (bp.ground_scale ?? 0.75) * (bp.scale || 1.0);
        return mat4Scale(applyLocalTransform(baseMat, [0, 0, 0], rotation), scale, scale, scale);
      }
      const scale = bp.scale || 1.0;
      const rotation = bp.icon_rot_deg || bp.rot_deg || [12, -22, 0];
      return mat4Scale(applyLocalTransform(baseMat, [0, 0, 0], rotation), scale, scale, scale);
    }

    resolvePartMaterial(bp, part, itemView, liftForIcon = true, timeSec = 0) {
      const role = part.material_role || "primary";
      const bpMat = (bp.materials && bp.materials[role]) || { rgb: [176, 182, 192], metalness: 0.2 };
      let rgb = bpMat.rgb || [176, 182, 192];
      let metal = bpMat.metalness ?? 0.0;

      if (itemView) {
        if (role === "primary" || role === "blade" || role === "metal") {
          if (Array.isArray(itemView.color_rgb)) rgb = itemView.color_rgb;
          if (typeof itemView.metalness === "number") metal = itemView.metalness;
        } else if (role === "trim" || role === "accent") {
          if (Array.isArray(itemView.trim_rgb)) rgb = itemView.trim_rgb;
        }
      }

      if ((bpMat.emissive || 0) >= 0.5) {
        const res = resolveMaterialColorAndClass(bpMat, rgb, SURF_EMISSIVE, timeSec, 0);
        return { rgb: res.rgb, metal: 0.0, surfClass: SURF_EMISSIVE };
      }

      if (liftForIcon) {
        const lifted = rgb.map((c) => Math.min(232, Math.round(c * 0.94 + (1.0 - c / 255.0) * 28)));
        return { rgb: lifted, metal, surfClass: SURF_PROP };
      }
      return { rgb, metal, surfClass: SURF_PROP };
    }

    appendItemBlueprintMesh(mb, baseMat, itemView, mode = "icon", opts = {}) {
      const bp = this.getItemBlueprint(itemView);
      if (!bp) return;

      const prevSurf = mb.surfaceClass;
      const prevVis = mb.visState;
      if (opts.visState !== undefined) mb.visState = opts.visState;
      const timeSec = opts.timeSec || 0;
      const liftForIcon = mode === "icon";

      let root = this.getMountMatrix(baseMat, itemView, mode);
      if (mode === "icon" && opts.iconRotOverride) {
        root = mat4Scale(
          applyLocalTransform(baseMat, [0, 0, 0], opts.iconRotOverride),
          bp.scale || 1.0,
          bp.scale || 1.0,
          bp.scale || 1.0
        );
      }

      for (const part of (bp.parts || [])) {
        const mat = this.resolvePartMaterial(bp, part, itemView, liftForIcon, timeSec);
        mb.surfaceClass = mat.surfClass;
        const pMat = applyLocalTransform(root, part.offset, part.rot_deg);
        emitPartPrimitive(mb, pMat, part, mat.rgb, mat.metal);
        if (part.mirror_x && part.offset && Math.abs(part.offset[0]) > 1e-4) {
          const mOff = [-part.offset[0], part.offset[1], part.offset[2]];
          const mRot = part.rot_deg ? [part.rot_deg[0], -part.rot_deg[1], -part.rot_deg[2]] : [0, 0, 0];
          const mMat = applyLocalTransform(root, mOff, mRot);
          emitPartPrimitive(mb, mMat, part, mat.rgb, mat.metal);
        }
      }

      if (bp.bowstring && bp.offhand_grip_anchor) {
        const string = bp.bowstring;
        const nock = secondaryGripAnchor(bp, mode === "hand" ? (opts.draw || 0) : 0);
        const mat = this.resolvePartMaterial(bp, { material_role: string.material_role || "trim" }, itemView, liftForIcon, timeSec);
        mb.surfaceClass = mat.surfClass;
        for (const end of [string.top, string.bottom]) {
          const a = transformVec3(root, ...nock);
          const b = transformVec3(root, ...end);
          const d = b.map((value, i) => value - a[i]);
          const length = vecLength(d);
          if (length < 1e-5) continue;
          const y = d.map((value) => value / length);
          const x = vecNormalize(vecCross(Math.abs(y[1]) < 0.9 ? [0, 1, 0] : [1, 0, 0], y));
          const z = vecCross(x, y);
          const width = string.radius * 2 * (vecLength([root[0], root[1], root[2]]) || 1);
          const m = [x[0], x[1], x[2], 0, y[0], y[1], y[2], 0, z[0], z[1], z[2], 0, a[0], a[1], a[2], 1];
          mb.addFrustum(m, width, width, width, width, length, 4, mat.rgb, mat.metal);
        }
      }

      if (bp.light_emitter && Array.isArray(opts.lights) && mode !== "icon") {
        const le = bp.light_emitter;
        const off = le.offset || [0, 0.2, 0];
        const wPos = transformVec3(root, off[0], off[1], off[2]);
        opts.lights.push({
          x: wPos[0], y: wPos[1], z: wPos[2],
          radius: le.radius,
          rgb: le.rgb || [120, 200, 255],
          flicker: le.flicker || 0,
          pulse_hz: le.pulse_hz || 0,
          phase: 0,
        });
      }

      mb.surfaceClass = prevSurf;
      mb.visState = prevVis;
    }

    buildItemMesh(bp, itemView, iconRotOverride = null) {
      const mb = new MeshBuilder();
      mb.visState = 1.0;
      mb.surfaceClass = SURF_PROP;
      this.appendItemBlueprintMesh(mb, mat4Identity(), { ...itemView, icon_model_id: bp.id }, "icon", {
        visState: 1.0,
        iconRotOverride,
      });
      return mb.verts;
    }

    getIcon(itemView, cellPx = 20, targetW = null, targetH = null) {
      if (!itemView || !core.gl) return null;
      const modelId = itemView.icon_model_id || itemView.silhouette;
      const bp = this.blueprints[modelId];
      if (!bp) return null;

      const gw = Math.max(1, itemView.grid_w || 1);
      const gh = Math.max(1, itemView.grid_h || 1);
      const outW = targetW ? Math.max(10, Math.round(targetW)) : Math.max(10, gw * cellPx - 2);
      const outH = targetH ? Math.max(10, Math.round(targetH)) : Math.max(10, gh * cellPx - 2);

      const cStr = Array.isArray(itemView.color_rgb) ? itemView.color_rgb.join(",") : "";
      const tStr = Array.isArray(itemView.trim_rgb) ? itemView.trim_rgb.join(",") : "";
      const met = typeof itemView.metalness === "number" ? itemView.metalness.toFixed(2) : "0";
      const useQ3d = !!(window.QuaterniusAssets && window.QuaterniusAssets.hasWeaponModel(itemView));
      const key = `${useQ3d ? "q3d:" : ""}${modelId}:${cStr}:${tStr}:${met}:${outW}x${outH}`;

      if (this.cache.has(key)) {
        const hit = this.cache.get(key);
        this.cache.delete(key);
        this.cache.set(key, hit);
        return hit;
      }

      if (useQ3d) {
        const built = window.QuaterniusAssets.buildWeaponIconDraw(itemView, outW, outH);
        if (built && built.draws.length > 0) {
          const b = built.bounds;
          const cx = (b.minX + b.maxX) * 0.5;
          const cy = (b.minY + b.maxY) * 0.5;
          const cz = (b.minZ + b.maxZ) * 0.5;
          const spanX = Math.max(0.04, b.maxX - b.minX);
          const spanY = Math.max(0.04, b.maxY - b.minY);
          const aspect = outW / outH;
          const fill = Math.min(0.86, Math.min((outW - 3) / outW, (outH - 3) / outH));
          const orthoH = Math.max(spanY / fill, (spanX / fill) / aspect);
          const orthoW = orthoH * aspect;
          const texelWorld = orthoH / outH;
          const snapX = Math.round(-cx / texelWorld) * texelWorld;
          const snapY = Math.round(-cy / texelWorld) * texelWorld;
          const mv = mat4Translate(mat4Identity(), snapX, snapY, -5.0 - cz);
          const proj = mat4Ortho(-orthoW * 0.5, orthoW * 0.5, -orthoH * 0.5, orthoH * 0.5, 0.5, 16.0);

          core.renderTwoPass(outW, outH, mv, proj, [], {
            useTorches: false,
            lightLevel: 1.00,
            depthThresh: 0.055,
            isScene: false,
            isIcon: true,
            gltfDraws: built.draws,
          });

          const out = document.createElement("canvas");
          out.width = outW;
          out.height = outH;
          const octx = out.getContext("2d");
          octx.imageSmoothingEnabled = false;
          octx.drawImage(core.canvas, 0, 0);

          if (this.cache.size >= this.maxCache) {
            this.cache.delete(this.cache.keys().next().value);
          }
          this.cache.set(key, out);
          this.status.bakedCount += 1;
          return out;
        }
      }

      const baseRot = bp.icon_rot_deg || bp.rot_deg || [12, -22, 0];
      let iconRotOverride = null;
      const aspect = outW / outH;
      if (aspect < 0.44 && Math.abs(baseRot[2] || 0) > 11) {
        const maxRoll = Math.max(8, Math.round(aspect * 30));
        iconRotOverride = [baseRot[0], baseRot[1], Math.sign(baseRot[2]) * maxRoll];
      }

      const rawVerts = this.buildItemMesh(bp, itemView, iconRotOverride);
      if (!rawVerts || rawVerts.length === 0) return null;

      let minX = Infinity, maxX = -Infinity;
      let minY = Infinity, maxY = -Infinity;
      let minZ = Infinity, maxZ = -Infinity;
      for (let i = 0; i < rawVerts.length; i += 13) {
        const vx = rawVerts[i];
        const vy = rawVerts[i + 1];
        const vz = rawVerts[i + 2];
        if (vx < minX) minX = vx;
        if (vx > maxX) maxX = vx;
        if (vy < minY) minY = vy;
        if (vy > maxY) maxY = vy;
        if (vz < minZ) minZ = vz;
        if (vz > maxZ) maxZ = vz;
      }
      const cx = (minX + maxX) * 0.5;
      const cy = (minY + maxY) * 0.5;
      const cz = (minZ + maxZ) * 0.5;
      const spanX = Math.max(0.04, maxX - minX);
      const spanY = Math.max(0.04, maxY - minY);

      const fill = Math.min(0.86, Math.min((outW - 3) / outW, (outH - 3) / outH));
      const orthoH = Math.max(spanY / fill, (spanX / fill) / aspect);
      const orthoW = orthoH * aspect;
      const texelWorld = orthoH / outH;

      const snapX = Math.round(-cx / texelWorld) * texelWorld;
      const snapY = Math.round(-cy / texelWorld) * texelWorld;
      const mv = mat4Translate(mat4Identity(), snapX, snapY, -5.0 - cz);
      const proj = mat4Ortho(-orthoW * 0.5, orthoW * 0.5, -orthoH * 0.5, orthoH * 0.5, 0.5, 16.0);

      core.renderTwoPass(outW, outH, mv, proj, [new Float32Array(rawVerts)], {
        useTorches: false,
        lightLevel: 1.00,
        depthThresh: 0.055,
        isScene: false,
        isIcon: true,
      });

      const out = document.createElement("canvas");
      out.width = outW;
      out.height = outH;
      const octx = out.getContext("2d");
      octx.imageSmoothingEnabled = false;
      octx.drawImage(core.canvas, 0, 0);

      if (this.cache.size >= this.maxCache) {
        this.cache.delete(this.cache.keys().next().value);
      }
      this.cache.set(key, out);
      this.status.bakedCount += 1;
      return out;
    }

    renderGallery(targetCanvas, opts = {}) {
      const cellPx = opts.cellPx || 20;
      const pixelScale = opts.pixelScale || 2;
      const virtW = opts.virtW || 428;
      const virtH = opts.virtH || 240;
      const dispW = virtW * pixelScale;
      const dispH = virtH * pixelScale;
      if (targetCanvas.width !== dispW || targetCanvas.height !== dispH) {
        targetCanvas.width = dispW;
        targetCanvas.height = dispH;
      }
      const ctx = targetCanvas.getContext("2d");
      ctx.imageSmoothingEnabled = false;
      ctx.clearRect(0, 0, dispW, dispH);

      const ids = this.getAllIds();
      const cols = 7;
      const slotW = 58;
      const slotH = 54;
      const startX = 12;
      const startY = 14;
      const labels = [];

      ids.forEach((id, idx) => {
        const col = idx % cols;
        const row = Math.floor(idx / cols);
        const bx = startX + col * slotW;
        const by = startY + row * slotH;
        const cardW = slotW - 4;
        const cardH = slotH - 12;

        ctx.fillStyle = "#4b5d80";
        ctx.fillRect(bx * pixelScale, by * pixelScale, cardW * pixelScale, cardH * pixelScale);
        ctx.fillStyle = "#11151f";
        ctx.fillRect((bx + 1) * pixelScale, (by + 1) * pixelScale, (cardW - 2) * pixelScale, (cardH - 2) * pixelScale);
        ctx.fillStyle = "#232a3a";
        ctx.fillRect((bx + 2) * pixelScale, (by + 2) * pixelScale, (cardW - 4) * pixelScale, (cardH - 4) * pixelScale);

        const iconW = cardW - 4;
        const iconH = cardH - 4;
        const spr = this.getIcon({ icon_model_id: id, grid_w: 1, grid_h: 1 }, cellPx, iconW, iconH);
        if (spr) {
          const dx = Math.round(bx + (cardW - spr.width) * 0.5);
          const dy = Math.round(by + (cardH - spr.height) * 0.5);
          ctx.drawImage(
            spr,
            0, 0, spr.width, spr.height,
            dx * pixelScale, dy * pixelScale, spr.width * pixelScale, spr.height * pixelScale
          );
        }
        labels.push({ id, x: bx + cardW * 0.5, y: by + slotH - 10, gw: 1, gh: 1 });
      });

      return labels;
    }
  }

  window.SpriteBaker = new SpriteBakerEngine();
  window.ItemIconBaker = new ItemIconBakerEngine();
  window.SceneRenderer = new UnifiedSceneRenderer();
  window.ModelLabRenderer = new ModelLabRenderer();
})();

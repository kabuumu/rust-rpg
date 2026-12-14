import { computeSkinMatrices } from "./animator.js";
import {
  clamp,
  mat4FromQuatTranslation,
  mat4FromTranslation,
  mat4Identity,
  mat4Mul,
  mat4TransformPoint,
  mat4Translation,
  quatFromEulerDeg,
  quatFromTo,
  v3Add,
  v3Cross,
  v3Dist,
  v3Norm,
  v3Scale,
  v3Sub,
} from "./ik_solver.js";

function hexToRgb01(hex) {
  const s = (hex || "#8899aa").replace("#", "");
  if (s.length !== 6) return [0.6, 0.65, 0.7];
  return [
    parseInt(s.slice(0, 2), 16) / 255,
    parseInt(s.slice(2, 4), 16) / 255,
    parseInt(s.slice(4, 6), 16) / 255,
  ];
}

function mat4Perspective(fovRad, aspect, near, far) {
  const f = 1 / Math.tan(fovRad * 0.5);
  const nf = 1 / (near - far);
  return [
    f / aspect, 0, 0, 0,
    0, f, 0, 0,
    0, 0, (far + near) * nf, -1,
    0, 0, 2 * far * near * nf, 0,
  ];
}

function mat4LookAt(eye, target, up) {
  const z = v3Norm(v3Sub(eye, target), [0, 0, 1]);
  const x = v3Norm(v3Cross(up, z), [1, 0, 0]);
  const y = v3Cross(z, x);
  return [
    x[0], y[0], z[0], 0,
    x[1], y[1], z[1], 0,
    x[2], y[2], z[2], 0,
    -(x[0] * eye[0] + x[1] * eye[1] + x[2] * eye[2]),
    -(y[0] * eye[0] + y[1] * eye[1] + y[2] * eye[2]),
    -(z[0] * eye[0] + z[1] * eye[1] + z[2] * eye[2]),
    1,
  ];
}

const SKIN_VERT = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec3 aNorm;
layout(location = 2) in vec3 aColor;
layout(location = 3) in float aAo;
layout(location = 4) in vec4 aJoints;
layout(location = 5) in vec4 aWeights;

uniform mat4 uViewProj;
uniform mat4 uSkinMatrices[64];

out vec3 vWorldPos;
out vec3 vWorldNorm;
out vec3 vRestPos;
out vec3 vColor;
out float vAo;

void main() {
  mat4 skinMat =
    aWeights.x * uSkinMatrices[int(aJoints.x)] +
    aWeights.y * uSkinMatrices[int(aJoints.y)] +
    aWeights.z * uSkinMatrices[int(aJoints.z)] +
    aWeights.w * uSkinMatrices[int(aJoints.w)];
  vec4 wp = skinMat * vec4(aPos, 1.0);
  vWorldPos = wp.xyz;
  vWorldNorm = normalize(mat3(skinMat) * aNorm);
  vRestPos = aPos;
  vColor = aColor;
  vAo = aAo;
  gl_Position = uViewProj * wp;
}`;

const SKIN_FRAG = `#version 300 es
precision highp float;
in vec3 vWorldPos;
in vec3 vWorldNorm;
in vec3 vRestPos;
in vec3 vColor;
in float vAo;

uniform vec3 uEye;
uniform float uClayOverride;

out vec4 outColor;

float hash31(vec3 p) {
  p = fract(p * 0.3183099 + 0.1);
  p *= 17.0;
  return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

void main() {
  vec3 N = normalize(vWorldNorm);
  vec3 V = normalize(uEye - vWorldPos);
  vec3 L_key = normalize(vec3(0.55, 0.85, 0.72));
  vec3 L_fill = normalize(vec3(-0.65, 0.25, -0.55));

  float diffKey = max(dot(N, L_key), 0.0);
  float wrapKey = max((dot(N, L_key) + 0.35) / 1.35, 0.0);
  float diffFill = max(dot(N, L_fill), 0.0) * 0.25;

  float hemi = 0.5 + 0.5 * N.y;
  vec3 ambient = mix(vec3(0.11, 0.12, 0.17), vec3(0.24, 0.25, 0.31), hemi);
  vec3 keyLight = vec3(1.02, 0.88, 0.72) * (diffKey * 0.72 + wrapKey * 0.22);
  vec3 fillLight = vec3(0.45, 0.55, 0.72) * diffFill;

  // Suppressed matte clay micro-specular (<= 0.04)
  vec3 H = normalize(L_key + V);
  float spec = pow(max(dot(N, H), 0.0), 14.0) * 0.035;

  // Cool slate-blue Fresnel rim light along dark silhouettes
  float rim = pow(1.0 - max(dot(N, V), 0.0), 3.4) * 0.26;
  vec3 rimCol = vec3(0.46, 0.62, 0.84) * rim;

  // Subtle 3D rest-space micro-grain (+-5%)
  float grain = (hash31(floor(vRestPos * 140.0)) - 0.5) * 0.10;
  vec3 baseCol = uClayOverride > 0.5 ? vec3(0.46, 0.44, 0.42) : vColor;
  baseCol *= (1.0 + grain);

  vec3 lit = baseCol * (ambient + keyLight + fillLight) * vAo + vec3(spec) + rimCol * (0.45 + 0.55 * vAo);
  outColor = vec4(lit, 1.0);
}`;

const LIT_VERT = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec3 aNorm;
uniform mat4 uViewProj;
uniform mat4 uModel;
out vec3 vWorldPos;
out vec3 vWorldNorm;
void main() {
  vec4 wp = uModel * vec4(aPos, 1.0);
  vWorldPos = wp.xyz;
  vWorldNorm = mat3(uModel) * aNorm;
  gl_Position = uViewProj * wp;
}`;

const LIT_FRAG = `#version 300 es
precision highp float;
in vec3 vWorldPos;
in vec3 vWorldNorm;
uniform vec3 uColor;
uniform vec3 uEye;
uniform float uAlpha;
uniform float uSpecStrength;
out vec4 outColor;
void main() {
  vec3 N = normalize(vWorldNorm);
  vec3 V = normalize(uEye - vWorldPos);
  vec3 L1 = normalize(vec3(0.55, 0.85, 0.72));
  vec3 L2 = normalize(vec3(-0.65, 0.25, -0.55));
  float diff1 = max(dot(N, L1), 0.0);
  float diff2 = max(dot(N, L2), 0.0) * 0.25;
  float hemi = 0.5 + 0.5 * N.y;
  vec3 ambient = mix(vec3(0.11, 0.12, 0.17), vec3(0.24, 0.25, 0.31), hemi);
  vec3 H = normalize(L1 + V);
  float spec = pow(max(dot(N, H), 0.0), 36.0) * uSpecStrength;
  float rim = pow(1.0 - max(dot(N, V), 0.0), 3.4) * 0.22;
  vec3 col = uColor * (ambient + vec3(1.02, 0.88, 0.72) * diff1 * 0.82 + vec3(0.45, 0.55, 0.72) * diff2) + vec3(spec) + vec3(0.46, 0.62, 0.84) * rim;
  outColor = vec4(col, uAlpha);
}`;

const LINE_VERT = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec4 aColor;
uniform mat4 uViewProj;
out vec4 vColor;
void main() {
  vColor = aColor;
  gl_Position = uViewProj * vec4(aPos, 1.0);
}`;

const LINE_FRAG = `#version 300 es
precision highp float;
in vec4 vColor;
out vec4 outColor;
void main() {
  outColor = vColor;
}`;

function compileShader(gl, type, src) {
  const s = gl.createShader(type);
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
    throw new Error(gl.getShaderInfoLog(s) || "Shader compile failed");
  }
  return s;
}

function createProgram(gl, vsSrc, fsSrc) {
  const p = gl.createProgram();
  gl.attachShader(p, compileShader(gl, gl.VERTEX_SHADER, vsSrc));
  gl.attachShader(p, compileShader(gl, gl.FRAGMENT_SHADER, fsSrc));
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) {
    throw new Error(gl.getProgramInfoLog(p) || "Program link failed");
  }
  return p;
}

function buildSphereMesh(latBands = 16, lonBands = 24) {
  const positions = [];
  const normals = [];
  const indices = [];
  for (let lat = 0; lat <= latBands; lat++) {
    const theta = (lat * Math.PI) / latBands;
    const sinT = Math.sin(theta);
    const cosT = Math.cos(theta);
    for (let lon = 0; lon <= lonBands; lon++) {
      const phi = (lon * 2 * Math.PI) / lonBands;
      const x = Math.cos(phi) * sinT;
      const y = cosT;
      const z = Math.sin(phi) * sinT;
      positions.push(x, y, z);
      normals.push(x, y, z);
    }
  }
  for (let lat = 0; lat < latBands; lat++) {
    for (let lon = 0; lon < lonBands; lon++) {
      const a = lat * (lonBands + 1) + lon;
      const b = a + lonBands + 1;
      indices.push(a, b, a + 1, b, b + 1, a + 1);
    }
  }
  return {
    positions: new Float32Array(positions),
    normals: new Float32Array(normals),
    indices: new Uint16Array(indices),
  };
}

function buildTaperedCapsuleData(start, end, r0, r1, aspectX = 1.0, segs = 20, rings = 6) {
  const delta = v3Sub(end, start);
  const len = Math.hypot(delta[0], delta[1], delta[2]);
  const dir = len > 1e-5 ? v3Scale(delta, 1 / len) : [0, 1, 0];
  const q = quatFromTo([0, 1, 0], dir);
  const m = mat4FromQuatTranslation(q, start);

  const positions = [];
  const normals = [];
  const indices = [];

  const profile = [];
  // Bottom hemisphere (y from -r0 to 0)
  for (let i = 0; i < rings; i++) {
    const t = (-Math.PI * 0.5) * (1 - i / rings);
    profile.push({ y: Math.sin(t) * r0, r: Math.cos(t) * r0, ny: Math.sin(t), nr: Math.cos(t) });
  }
  // Cylinder body (y from 0 to len)
  const bodySteps = 4;
  for (let i = 0; i <= bodySteps; i++) {
    const u = i / bodySteps;
    const r = r0 + (r1 - r0) * u;
    const slope = (r0 - r1) / Math.max(1e-4, len);
    const nLen = Math.hypot(1, slope);
    profile.push({ y: u * len, r, ny: slope / nLen, nr: 1 / nLen });
  }
  // Top hemisphere (y from len to len + r1)
  for (let i = 1; i <= rings; i++) {
    const t = (Math.PI * 0.5) * (i / rings);
    profile.push({ y: len + Math.sin(t) * r1, r: Math.cos(t) * r1, ny: Math.sin(t), nr: Math.cos(t) });
  }

  for (const ring of profile) {
    for (let j = 0; j <= segs; j++) {
      const phi = (j / segs) * Math.PI * 2;
      const cx = Math.cos(phi);
      const cz = Math.sin(phi);
      const lp = [cx * ring.r * aspectX, ring.y, cz * ring.r];
      const ln = v3Norm([(cx * ring.nr) / Math.max(0.2, aspectX), ring.ny, cz * ring.nr]);
      const wp = mat4TransformPoint(m, lp);
      const wn = [
        m[0] * ln[0] + m[4] * ln[1] + m[8] * ln[2],
        m[1] * ln[0] + m[5] * ln[1] + m[9] * ln[2],
        m[2] * ln[0] + m[6] * ln[1] + m[10] * ln[2],
      ];
      positions.push(wp[0], wp[1], wp[2]);
      normals.push(wn[0], wn[1], wn[2]);
    }
  }

  const stride = segs + 1;
  for (let i = 0; i < profile.length - 1; i++) {
    for (let j = 0; j < segs; j++) {
      const a = i * stride + j;
      const b = (i + 1) * stride + j;
      indices.push(a, a + 1, b, b, a + 1, b + 1);
    }
  }

  return {
    positions: new Float32Array(positions),
    normals: new Float32Array(normals),
    indices: new Uint16Array(indices),
  };
}

function buildCurvedConeData(base, rotDeg, length, rBase, rTip, curveDeg, flattenX = 1.0, segs = 16, steps = 8) {
  const q = quatFromEulerDeg(rotDeg[0], rotDeg[1], rotDeg[2]);
  const m = mat4FromQuatTranslation(q, base);
  const positions = [];
  const normals = [];
  const indices = [];

  for (let i = 0; i <= steps; i++) {
    const u = i / steps;
    const r = rBase + (rTip - rBase) * u;
    const bendRad = (curveDeg * Math.PI) / 180 * u * u;
    const cy = Math.sin(bendRad) * length * 0.5 + u * length * Math.cos(bendRad * 0.5);
    const cz = (1 - Math.cos(bendRad)) * length * 0.5;
    for (let j = 0; j <= segs; j++) {
      const phi = (j / segs) * Math.PI * 2;
      const cx = Math.cos(phi);
      const sz = Math.sin(phi);
      const lp = [cx * r * flattenX, cy, cz + sz * r];
      const ln = v3Norm([cx / Math.max(0.2, flattenX), 0.25, sz]);
      const wp = mat4TransformPoint(m, lp);
      const wn = [
        m[0] * ln[0] + m[4] * ln[1] + m[8] * ln[2],
        m[1] * ln[0] + m[5] * ln[1] + m[9] * ln[2],
        m[2] * ln[0] + m[6] * ln[1] + m[10] * ln[2],
      ];
      positions.push(wp[0], wp[1], wp[2]);
      normals.push(wn[0], wn[1], wn[2]);
    }
  }

  const stride = segs + 1;
  for (let i = 0; i < steps; i++) {
    for (let j = 0; j < segs; j++) {
      const a = i * stride + j;
      const b = (i + 1) * stride + j;
      indices.push(a, a + 1, b, b, a + 1, b + 1);
    }
  }
  return {
    positions: new Float32Array(positions),
    normals: new Float32Array(normals),
    indices: new Uint16Array(indices),
  };
}

export class StudioRenderer {
  constructor(canvas) {
    this.canvas = canvas;
    const gl = canvas.getContext("webgl2", { antialias: true, alpha: false });
    if (!gl) {
      throw new Error("WebGL2 is not supported in this browser");
    }
    this.gl = gl;
    this.skinProg = createProgram(gl, SKIN_VERT, SKIN_FRAG);
    this.litProg = createProgram(gl, LIT_VERT, LIT_FRAG);
    this.lineProg = createProgram(gl, LINE_VERT, LINE_FRAG);

    this.sphere = this.uploadMesh(buildSphereMesh(16, 24));
    this.shadowDisc = this.uploadMesh(this.buildDiscMesh(24));
    this.dynamicMesh = this.createDynamicBuffers();
    this.lineMesh = this.createLineBuffers();

    this.meshCache = new Map();
    this.skinGpu = null;
    this.skinRigRef = null;
    this.attackRibbon = [];

    this.camera = {
      yaw: 0.55,
      pitch: 0.28,
      dist: 3.1,
      target: [0, 0.85, 0],
    };

    this.overlays = {
      skeleton: false,
      ik: false,
      ribbon: true,
      wireframe: false,
      clayOverride: false,
    };

    this.gridData = this.buildGridData(12, 0.5);
  }

  uploadMesh(data) {
    const gl = this.gl;
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);

    const vboPos = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vboPos);
    gl.bufferData(gl.ARRAY_BUFFER, data.positions, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);

    const vboNorm = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vboNorm);
    gl.bufferData(gl.ARRAY_BUFFER, data.normals, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);

    const ebo = gl.createBuffer();
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ebo);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, data.indices, gl.STATIC_DRAW);

    gl.bindVertexArray(null);
    return { vao, count: data.indices.length };
  }

  createDynamicBuffers() {
    const gl = this.gl;
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    const vboPos = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vboPos);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
    const vboNorm = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vboNorm);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);
    gl.bindVertexArray(null);
    return { vao, vboPos, vboNorm };
  }

  createLineBuffers() {
    const gl = this.gl;
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    const vboPos = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vboPos);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
    const vboCol = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vboCol);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 4, gl.FLOAT, false, 0, 0);
    gl.bindVertexArray(null);
    return { vao, vboPos, vboCol };
  }

  buildDiscMesh(segs = 24) {
    const positions = [0, 0, 0];
    const normals = [0, 1, 0];
    const indices = [];
    for (let i = 0; i <= segs; i++) {
      const a = (i / segs) * Math.PI * 2;
      positions.push(Math.cos(a), 0, Math.sin(a));
      normals.push(0, 1, 0);
    }
    for (let i = 1; i <= segs; i++) {
      indices.push(0, i, i + 1);
    }
    return {
      positions: new Float32Array(positions),
      normals: new Float32Array(normals),
      indices: new Uint16Array(indices),
    };
  }

  buildGridData(halfExtent, step) {
    const pos = [];
    const col = [];
    const count = Math.round(halfExtent / step);
    for (let i = -count; i <= count; i++) {
      const c = i * step;
      const isMajor = i === 0;
      const alpha = isMajor ? 0.35 : 0.14;
      const rgb = isMajor ? [0.42, 0.56, 0.78] : [0.48, 0.54, 0.64];
      pos.push(-halfExtent, 0, c, halfExtent, 0, c);
      col.push(...rgb, alpha, ...rgb, alpha);
      pos.push(c, 0, -halfExtent, c, 0, halfExtent);
      col.push(...rgb, alpha, ...rgb, alpha);
    }
    // Subtle +Z forward chevron on floor
    pos.push(-0.14, 0.002, 0.52, 0.0, 0.002, 0.68);
    col.push(0.55, 0.72, 0.92, 0.55, 0.55, 0.72, 0.92, 0.55);
    pos.push(0.14, 0.002, 0.52, 0.0, 0.002, 0.68);
    col.push(0.55, 0.72, 0.92, 0.55, 0.55, 0.72, 0.92, 0.55);
    return { pos: new Float32Array(pos), col: new Float32Array(col), count: pos.length / 3 };
  }

  setCameraPreset(name, rig) {
    const h = rig ? (rig.bounds_max[1] - rig.bounds_min[1]) * 0.5 : 0.85;
    this.camera.target = [0, Math.max(0.4, h), 0];
    this.camera.dist = rig ? Math.max(2.0, (rig.bounds_max[1] - rig.bounds_min[1]) * 1.9) : 3.0;
    if (name === "3/4") {
      this.camera.yaw = 0.58;
      this.camera.pitch = 0.28;
    } else if (name === "front") {
      this.camera.yaw = 0.0;
      this.camera.pitch = 0.14;
    } else if (name === "side") {
      this.camera.yaw = Math.PI * 0.5;
      this.camera.pitch = 0.14;
    } else if (name === "back") {
      this.camera.yaw = Math.PI;
      this.camera.pitch = 0.14;
    } else if (name === "top") {
      this.camera.yaw = 0.0;
      this.camera.pitch = 1.38;
    }
  }

  clearCache() {
    this.meshCache.clear();
    this.skinRigRef = null;
  }

  ensureSkinMeshUploaded(rig) {
    if (this.skinRigRef === rig && this.skinGpu) {
      return this.skinGpu;
    }
    const sm = rig.skin_mesh;
    if (!sm || sm.triangle_count === 0) return null;
    const gl = this.gl;
    if (this.skinGpu) {
      gl.deleteVertexArray(this.skinGpu.vao);
    }
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);

    const bindFloatAttr = (loc, data, size) => {
      const buf = gl.createBuffer();
      gl.bindBuffer(gl.ARRAY_BUFFER, buf);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.STATIC_DRAW);
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribPointer(loc, size, gl.FLOAT, false, 0, 0);
    };

    bindFloatAttr(0, sm.positions, 3);
    bindFloatAttr(1, sm.normals, 3);
    bindFloatAttr(2, sm.colors, 3);
    bindFloatAttr(3, sm.ao, 1);
    bindFloatAttr(4, sm.joint_indices, 4);
    bindFloatAttr(5, sm.joint_weights, 4);

    const ebo = gl.createBuffer();
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ebo);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(sm.indices), gl.STATIC_DRAW);

    gl.bindVertexArray(null);
    this.skinGpu = { vao, count: sm.indices.length };
    this.skinRigRef = rig;
    return this.skinGpu;
  }

  getCachedPrimitiveMesh(key, builder) {
    let mesh = this.meshCache.get(key);
    if (!mesh) {
      mesh = this.uploadMesh(builder());
      this.meshCache.set(key, mesh);
    }
    return mesh;
  }

  resize() {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.floor(this.canvas.clientWidth * dpr));
    const h = Math.max(1, Math.floor(this.canvas.clientHeight * dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
    this.gl.viewport(0, 0, w, h);
    return { w, h };
  }

  render(rig, pose, weapon) {
    const gl = this.gl;
    const { w, h } = this.resize();

    gl.clearColor(0.068, 0.078, 0.102, 1.0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

    const cp = Math.cos(this.camera.pitch);
    const eye = [
      this.camera.target[0] + Math.sin(this.camera.yaw) * cp * this.camera.dist,
      this.camera.target[1] + Math.sin(this.camera.pitch) * this.camera.dist,
      this.camera.target[2] + Math.cos(this.camera.yaw) * cp * this.camera.dist,
    ];
    const view = mat4LookAt(eye, this.camera.target, [0, 1, 0]);
    const proj = mat4Perspective((42 * Math.PI) / 180, w / h, 0.05, 60.0);
    const viewProj = mat4Mul(proj, view);

    // 1. Studio floor grid
    gl.useProgram(this.lineProg);
    gl.uniformMatrix4fv(gl.getUniformLocation(this.lineProg, "uViewProj"), false, new Float32Array(viewProj));
    gl.bindVertexArray(this.lineMesh.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.lineMesh.vboPos);
    gl.bufferData(gl.ARRAY_BUFFER, this.gridData.pos, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.lineMesh.vboCol);
    gl.bufferData(gl.ARRAY_BUFFER, this.gridData.col, gl.DYNAMIC_DRAW);
    gl.drawArrays(gl.LINES, 0, this.gridData.count);

    if (!rig || !pose) return;

    // 2. Contact shadows on y = 0
    gl.useProgram(this.litProg);
    gl.uniformMatrix4fv(gl.getUniformLocation(this.litProg, "uViewProj"), false, new Float32Array(viewProj));
    gl.uniform3fv(gl.getUniformLocation(this.litProg, "uEye"), new Float32Array(eye));
    const uModel = gl.getUniformLocation(this.litProg, "uModel");
    const uColor = gl.getUniformLocation(this.litProg, "uColor");
    const uAlpha = gl.getUniformLocation(this.litProg, "uAlpha");
    const uSpec = gl.getUniformLocation(this.litProg, "uSpecStrength");
    gl.uniform1f(uSpec, 0.0);

    const rootPos = mat4Translation(pose.boneTransforms.root);
    const bodyShadowR = Math.max(0.24, (rig.bounds_max[0] - rig.bounds_min[0]) * 0.38);
    this.drawDisc(uModel, uColor, uAlpha, [rootPos[0], 0.002, rootPos[2]], bodyShadowR, 0.22);
    for (const ik of pose.ikTargets || []) {
      if (ik.tip[1] < 0.25) {
        const fade = clamp(1 - ik.tip[1] / 0.25, 0, 1) * 0.42;
        this.drawDisc(uModel, uColor, uAlpha, [ik.tip[0], 0.003, ik.tip[2]], 0.12 * rig.scale, fade);
      }
    }

    // 2.5 Seamless SDF Skinned Mesh (GPU Linear Blend Skinning + Matte Clay Shader)
    const skinGpu = this.ensureSkinMeshUploaded(rig);
    if (skinGpu) {
      const skinMats = computeSkinMatrices(rig, pose.boneTransforms);
      const flat = new Float32Array(64 * 16);
      for (let i = 0; i < Math.min(64, skinMats.length); i++) {
        flat.set(skinMats[i], i * 16);
      }
      gl.useProgram(this.skinProg);
      gl.uniformMatrix4fv(gl.getUniformLocation(this.skinProg, "uViewProj"), false, new Float32Array(viewProj));
      gl.uniformMatrix4fv(gl.getUniformLocation(this.skinProg, "uSkinMatrices"), false, flat);
      gl.uniform3fv(gl.getUniformLocation(this.skinProg, "uEye"), new Float32Array(eye));
      gl.uniform1f(
        gl.getUniformLocation(this.skinProg, "uClayOverride"),
        this.overlays.clayOverride ? 1.0 : 0.0
      );
      gl.bindVertexArray(skinGpu.vao);
      gl.drawElements(
        this.overlays.wireframe ? gl.LINES : gl.TRIANGLES,
        skinGpu.count,
        gl.UNSIGNED_INT,
        0
      );
      gl.useProgram(this.litProg);
    }

    // 3. Creature primitives
    const palette = {
      primary: hexToRgb01(rig.palette.primary),
      secondary: hexToRgb01(rig.palette.secondary),
      accent: hexToRgb01(rig.palette.accent),
      eye: hexToRgb01(rig.palette.eye),
    };

    const drawPrim = (primIdx, prim, modelMat, rgb) => {
      gl.uniform3fv(uColor, new Float32Array(rgb));
      gl.uniform1f(uAlpha, 1.0);
      if (prim.kind === "ellipsoid") {
        const rot = mat4FromQuatTranslation(
          quatFromEulerDeg(prim.rot_deg[0], prim.rot_deg[1], prim.rot_deg[2]),
          prim.center
        );
        const wm = mat4Mul(modelMat, rot);
        const scaled = [
          wm[0] * prim.radii[0], wm[1] * prim.radii[0], wm[2] * prim.radii[0], wm[3],
          wm[4] * prim.radii[1], wm[5] * prim.radii[1], wm[6] * prim.radii[1], wm[7],
          wm[8] * prim.radii[2], wm[9] * prim.radii[2], wm[10] * prim.radii[2], wm[11],
          wm[12], wm[13], wm[14], wm[15],
        ];
        gl.uniformMatrix4fv(uModel, false, new Float32Array(scaled));
        gl.bindVertexArray(this.sphere.vao);
        gl.drawElements(
          this.overlays.wireframe ? gl.LINES : gl.TRIANGLES,
          this.sphere.count,
          gl.UNSIGNED_SHORT,
          0
        );
      } else if (prim.kind === "tapered_capsule") {
        const key = `${rig.id}:cap:${primIdx}:${prim.start.join(",")}:${prim.end.join(",")}:${prim.radius_start}:${prim.radius_end}:${prim.aspect_x}`;
        const mesh = this.getCachedPrimitiveMesh(key, () =>
          buildTaperedCapsuleData(
            prim.start,
            prim.end,
            prim.radius_start,
            prim.radius_end,
            prim.aspect_x || 1.0
          )
        );
        gl.uniformMatrix4fv(uModel, false, new Float32Array(modelMat));
        gl.bindVertexArray(mesh.vao);
        gl.drawElements(
          this.overlays.wireframe ? gl.LINES : gl.TRIANGLES,
          mesh.count,
          gl.UNSIGNED_SHORT,
          0
        );
      } else if (prim.kind === "curved_cone") {
        const key = `${rig.id}:cone:${primIdx}:${prim.base.join(",")}:${prim.rot_deg.join(",")}:${prim.length}:${prim.base_radius}:${prim.tip_radius}:${prim.curve_deg}:${prim.flatten_x}`;
        const mesh = this.getCachedPrimitiveMesh(key, () =>
          buildCurvedConeData(
            prim.base,
            prim.rot_deg,
            prim.length,
            prim.base_radius,
            prim.tip_radius,
            prim.curve_deg,
            prim.flatten_x || 1.0
          )
        );
        gl.uniformMatrix4fv(uModel, false, new Float32Array(modelMat));
        gl.bindVertexArray(mesh.vao);
        gl.drawElements(
          this.overlays.wireframe ? gl.LINES : gl.TRIANGLES,
          mesh.count,
          gl.UNSIGNED_SHORT,
          0
        );
      }
    };

    const drawList = skinGpu ? rig.hard_parts || [] : rig.primitives;
    for (let i = 0; i < drawList.length; i++) {
      const prim = drawList[i];
      const m = pose.boneTransforms[prim.bone_id];
      if (!m) continue;
      const isEye = prim.color_role === "eye";
      gl.uniform1f(uSpec, isEye ? 0.38 : 0.02);
      const rgb = this.overlays.clayOverride && !isEye
        ? [0.46, 0.44, 0.42]
        : palette[prim.color_role] || palette.primary;
      drawPrim(i, prim, m, rgb);
    }
    gl.uniform1f(uSpec, 0.22);

    // 4. Dynamic wing membranes
    for (const mem of rig.membranes || []) {
      const anchor = mat4Translation(pose.boneTransforms[mem.anchor_bone_id]);
      const pts = mem.bone_ids.map((id) => mat4Translation(pose.boneTransforms[id]));
      if (pts.length >= 2) {
        const trisPos = [];
        const trisNorm = [];
        for (let i = 0; i < pts.length - 1; i++) {
          const p0 = anchor, p1 = pts[i], p2 = pts[i + 1];
          const n = v3Norm(v3Cross(v3Sub(p1, p0), v3Sub(p2, p0)), [0, 1, 0]);
          trisPos.push(...p0, ...p1, ...p2, ...p0, ...p2, ...p1);
          trisNorm.push(...n, ...n, ...n, -n[0], -n[1], -n[2], -n[0], -n[1], -n[2], -n[0], -n[1], -n[2]);
        }
        gl.uniformMatrix4fv(uModel, false, new Float32Array(mat4Identity()));
        gl.uniform3fv(uColor, new Float32Array(palette[mem.color_role] || palette.accent));
        gl.uniform1f(uAlpha, 0.92);
        gl.bindVertexArray(this.dynamicMesh.vao);
        gl.bindBuffer(gl.ARRAY_BUFFER, this.dynamicMesh.vboPos);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(trisPos), gl.DYNAMIC_DRAW);
        gl.bindBuffer(gl.ARRAY_BUFFER, this.dynamicMesh.vboNorm);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(trisNorm), gl.DYNAMIC_DRAW);
        gl.drawArrays(gl.TRIANGLES, 0, trisPos.length / 3);
      }
    }

    // 5. Equipped Weapon & Offhand Shield
    if (weapon && pose.weaponWorldMatrix) {
      for (let i = 0; i < weapon.parts.length; i++) {
        const wp = weapon.parts[i];
        drawPrim(`w:${weapon.id}:${i}`, wp, pose.weaponWorldMatrix, hexToRgb01(wp.color));
      }
      if (weapon.offhand_shield && pose.offhandShieldMatrix) {
        for (let i = 0; i < weapon.offhand_shield.parts.length; i++) {
          const sp = weapon.offhand_shield.parts[i];
          drawPrim(`s:${weapon.id}:${i}`, sp, pose.offhandShieldMatrix, hexToRgb01(sp.color));
        }
      }
    }

    // 6. Attack Arc Ribbon (translucent 3D ribbon)
    if (this.overlays.ribbon && this.attackRibbon.length >= 2) {
      const pos = [];
      const norm = [];
      for (let i = 0; i < this.attackRibbon.length - 1; i++) {
        const a = this.attackRibbon[i];
        const b = this.attackRibbon[i + 1];
        const side = [0, 0.035 * rig.scale, 0];
        const a0 = v3Sub(a, side), a1 = v3Add(a, side);
        const b0 = v3Sub(b, side), b1 = v3Add(b, side);
        pos.push(...a0, ...a1, ...b1, ...a0, ...b1, ...b0);
        for (let k = 0; k < 6; k++) norm.push(0, 1, 0);
      }
      gl.depthMask(false);
      gl.uniformMatrix4fv(uModel, false, new Float32Array(mat4Identity()));
      gl.uniform3fv(uColor, new Float32Array([1.0, 0.72, 0.25]));
      gl.uniform1f(uAlpha, 0.48);
      gl.bindVertexArray(this.dynamicMesh.vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.dynamicMesh.vboPos);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(pos), gl.DYNAMIC_DRAW);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.dynamicMesh.vboNorm);
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(norm), gl.DYNAMIC_DRAW);
      gl.drawArrays(gl.TRIANGLES, 0, pos.length / 3);
      gl.depthMask(true);
    }

    // 7. Debug Line Overlays (Skeleton & IK Targets/Step Arcs)
    if (this.overlays.skeleton || this.overlays.ik) {
      const lPos = [];
      const lCol = [];
      if (this.overlays.skeleton) {
        for (const b of rig.bones) {
          if (!b.parent || !pose.boneTransforms[b.parent] || !pose.boneTransforms[b.id]) continue;
          const p0 = mat4Translation(pose.boneTransforms[b.parent]);
          const p1 = mat4Translation(pose.boneTransforms[b.id]);
          lPos.push(...p0, ...p1);
          lCol.push(0.35, 0.9, 1.0, 0.95, 0.35, 0.9, 1.0, 0.95);
        }
      }
      if (this.overlays.ik) {
        for (const arc of pose.stepArcs || []) {
          for (let i = 0; i < arc.length - 1; i++) {
            lPos.push(...arc[i], ...arc[i + 1]);
            lCol.push(0.35, 1.0, 0.55, 0.85, 0.35, 1.0, 0.55, 0.85);
          }
        }
        for (const ik of pose.ikTargets || []) {
          const t = ik.pos;
          const d = 0.045;
          lPos.push(t[0] - d, t[1], t[2], t[0] + d, t[1], t[2]);
          lPos.push(t[0], t[1] - d, t[2], t[0], t[1] + d, t[2]);
          lPos.push(t[0], t[1], t[2] - d, t[0], t[1], t[2] + d);
          for (let k = 0; k < 6; k++) lCol.push(1.0, 0.38, 0.38, 0.95);
        }
      }
      if (lPos.length > 0) {
        gl.disable(gl.DEPTH_TEST);
        gl.useProgram(this.lineProg);
        gl.uniformMatrix4fv(gl.getUniformLocation(this.lineProg, "uViewProj"), false, new Float32Array(viewProj));
        gl.bindVertexArray(this.lineMesh.vao);
        gl.bindBuffer(gl.ARRAY_BUFFER, this.lineMesh.vboPos);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(lPos), gl.DYNAMIC_DRAW);
        gl.bindBuffer(gl.ARRAY_BUFFER, this.lineMesh.vboCol);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(lCol), gl.DYNAMIC_DRAW);
        gl.drawArrays(gl.LINES, 0, lPos.length / 3);
        gl.enable(gl.DEPTH_TEST);
      }
    }
  }

  drawDisc(uModel, uColor, uAlpha, pos, radius, alpha) {
    const m = [
      radius, 0, 0, 0,
      0, 1, 0, 0,
      0, 0, radius, 0,
      pos[0], pos[1], pos[2], 1,
    ];
    this.gl.uniformMatrix4fv(uModel, false, new Float32Array(m));
    this.gl.uniform3fv(uColor, new Float32Array([0.02, 0.025, 0.035]));
    this.gl.uniform1f(uAlpha, alpha);
    this.gl.bindVertexArray(this.shadowDisc.vao);
    this.gl.drawElements(this.gl.TRIANGLES, this.shadowDisc.count, this.gl.UNSIGNED_SHORT, 0);
  }
}

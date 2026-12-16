import * as THREE from 'three';
import { GLTFLoader } from '/vendor/loaders/GLTFLoader.js';

const WIDTH = 856;
const HEIGHT = 480;
const HALF_W = WIDTH / 2;
const HALF_H = HEIGHT / 2;

const canvas = document.getElementById('viewport');
const assetSelect = document.getElementById('asset-select');
const clipSelect = document.getElementById('clip-select');
const playBtn = document.getElementById('play-btn');
const prevBtn = document.getElementById('prev-frame');
const nextBtn = document.getElementById('next-frame');
const frameReadout = document.getElementById('frame-readout');
const armourToggle = document.getElementById('armour-toggle');
const weaponSelect = document.getElementById('weapon-select');
const debugToggle = document.getElementById('debug-axes');
const statsEl = document.getElementById('stats-readout');

const renderer = new THREE.WebGLRenderer({
  canvas,
  antialias: false,
  alpha: false,
  preserveDrawingBuffer: true,
});
renderer.setSize(WIDTH, HEIGHT, false);
renderer.setPixelRatio(1);
renderer.outputColorSpace = THREE.SRGBColorSpace;
renderer.autoClear = false;

const rtParams = {
  minFilter: THREE.NearestFilter,
  magFilter: THREE.NearestFilter,
  format: THREE.RGBAFormat,
  type: THREE.HalfFloatType,
  depthBuffer: true,
};
const rtBg = new THREE.WebGLRenderTarget(WIDTH, HEIGHT, rtParams);

const depthTex = new THREE.DepthTexture(WIDTH, HEIGHT);
depthTex.minFilter = THREE.NearestFilter;
depthTex.magFilter = THREE.NearestFilter;
const rtModel = new THREE.WebGLRenderTarget(WIDTH, HEIGHT, {
  ...rtParams,
  depthTexture: depthTex,
});

// Background scene (y=0 tile grid + mid-dark slate ground)
const bgScene = new THREE.Scene();
bgScene.background = new THREE.Color(0x2a2f3d);
const grid = new THREE.GridHelper(6, 12, 0x475068, 0x353c4f);
grid.position.y = 0;
bgScene.add(grid);

// Lightweight procedural neutral studio PMREM environment (zero external files)
const envScene = new THREE.Scene();
envScene.background = new THREE.Color(0x2e3342);
const addEnvPanel = (pos, rot, color, size) => {
  const mat = new THREE.MeshBasicMaterial({ color, side: THREE.DoubleSide });
  const mesh = new THREE.Mesh(new THREE.PlaneGeometry(size, size), mat);
  mesh.position.set(...pos);
  mesh.rotation.set(...rot);
  envScene.add(mesh);
};
addEnvPanel([0, 6, 0], [Math.PI / 2, 0, 0], 0xd8dce8, 10);
addEnvPanel([0, -6, 0], [-Math.PI / 2, 0, 0], 0x262834, 10);
addEnvPanel([6, 2, 4], [0, -Math.PI / 2, 0], 0xffe8cc, 8);
addEnvPanel([-6, 1, -4], [0, Math.PI / 2, 0], 0x7084c4, 8);
addEnvPanel([0, 1, 6], [0, Math.PI, 0], 0x9aa4bf, 8);
const pmrem = new THREE.PMREMGenerator(renderer);
const envRT = pmrem.fromScene(envScene, 0.04);
pmrem.dispose();

// Model scene (balanced 3-point + hemisphere + neutral PMREM)
const modelScene = new THREE.Scene();
modelScene.environment = envRT.texture;
modelScene.environmentIntensity = 0.45;

const hemiLight = new THREE.HemisphereLight(0xa8b8e6, 0x3e384a, 1.35);
modelScene.add(hemiLight);

const keyLight = new THREE.DirectionalLight(0xffe6c8, 2.0);
keyLight.position.set(2.5, 4.2, 3.0);
modelScene.add(keyLight);

const rimLight = new THREE.DirectionalLight(0x7c96eb, 1.25);
rimLight.position.set(-2.8, 2.4, -2.5);
modelScene.add(rimLight);

const fillLight = new THREE.DirectionalLight(0xc8d2f0, 0.55);
fillLight.position.set(-2.2, 1.4, 2.4);
modelScene.add(fillLight);

// Overlay scene for bone/socket/target debug axes
const debugScene = new THREE.Scene();
const debugGroup = new THREE.Group();
debugScene.add(debugGroup);

// Composite pass with linear->sRGB, 1px dark silhouette & depth-break outline, and quadrant dividers
const compScene = new THREE.Scene();
const compCamera = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 1);
const compMaterial = new THREE.ShaderMaterial({
  uniforms: {
    tBg: { value: rtBg.texture },
    tModel: { value: rtModel.texture },
    tDepth: { value: rtModel.depthTexture },
    uTexel: { value: new THREE.Vector2(1.0 / WIDTH, 1.0 / HEIGHT) },
    uOutlineColor: { value: new THREE.Vector3(0.045, 0.052, 0.075) },
  },
  vertexShader: `
    varying vec2 vUv;
    void main() {
      vUv = uv;
      gl_Position = vec4(position.xy, 0.0, 1.0);
    }
  `,
  fragmentShader: `
    uniform sampler2D tBg;
    uniform sampler2D tModel;
    uniform sampler2D tDepth;
    uniform vec2 uTexel;
    uniform vec3 uOutlineColor;
    varying vec2 vUv;

    vec3 linearToSrgb(vec3 c) {
      c = max(c, vec3(0.0));
      vec3 lo = c * 12.92;
      vec3 hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
      return mix(lo, hi, step(vec3(0.0031308), c));
    }

    void main() {
      vec4 bg = texture2D(tBg, vUv);
      vec4 m = texture2D(tModel, vUv);

      float px = vUv.x / uTexel.x;
      float py = vUv.y / uTexel.y;
      if (abs(px - 428.0) < 0.75 || abs(py - 240.0) < 0.75) {
        gl_FragColor = vec4(0.28, 0.32, 0.42, 1.0);
        return;
      }

      vec2 offL = vec2(-uTexel.x, 0.0);
      vec2 offR = vec2(uTexel.x, 0.0);
      vec2 offD = vec2(0.0, -uTexel.y);
      vec2 offU = vec2(0.0, uTexel.y);

      float aL = texture2D(tModel, vUv + offL).a;
      float aR = texture2D(tModel, vUv + offR).a;
      float aD = texture2D(tModel, vUv + offD).a;
      float aU = texture2D(tModel, vUv + offU).a;

      if (m.a > 0.5) {
        vec3 mapped = m.rgb / (1.0 + m.rgb * 0.20);
        vec3 srgb = linearToSrgb(mapped);

        float dC = texture2D(tDepth, vUv).r;
        float dL = texture2D(tDepth, vUv + offL).r;
        float dR = texture2D(tDepth, vUv + offR).r;
        float dD = texture2D(tDepth, vUv + offD).r;
        float dU = texture2D(tDepth, vUv + offU).r;

        float maxJump = 0.0;
        if (aL > 0.5) maxJump = max(maxJump, dC - dL);
        if (aR > 0.5) maxJump = max(maxJump, dC - dR);
        if (aD > 0.5) maxJump = max(maxJump, dC - dD);
        if (aU > 0.5) maxJump = max(maxJump, dC - dU);

        if (maxJump > 0.0085) {
          srgb = mix(srgb, uOutlineColor, 0.72);
        }

        gl_FragColor = vec4(srgb, 1.0);
        return;
      }

      if (aL > 0.5 || aR > 0.5 || aD > 0.5 || aU > 0.5) {
        gl_FragColor = vec4(uOutlineColor, 1.0);
        return;
      }

      gl_FragColor = vec4(linearToSrgb(bg.rgb), 1.0);
    }
  `,
  depthTest: false,
  depthWrite: false,
});
compScene.add(new THREE.Mesh(new THREE.PlaneGeometry(2, 2), compMaterial));

const loader = new GLTFLoader();
let currentGroup = null;
let currentEntry = null;
let currentAnimations = [];
let mixer = null;
let activeAction = null;
let activeClip = null;
let isPlaying = false;
let currentFrame = 0;
let totalFrames = 0;
let clipFps = 12;
let lastTickMs = 0;
const itemCache = new Map();
let manifest = [];

const cams = [
  new THREE.PerspectiveCamera(36, HALF_W / HALF_H, 0.05, 50),
  new THREE.PerspectiveCamera(36, HALF_W / HALF_H, 0.05, 50),
  new THREE.PerspectiveCamera(36, HALF_W / HALF_H, 0.05, 50),
  new THREE.PerspectiveCamera(32, HALF_W / HALF_H, 0.05, 50),
];

function frameCameras(object) {
  const box = new THREE.Box3().setFromObject(object);
  const center = new THREE.Vector3();
  const size = new THREE.Vector3();
  box.getCenter(center);
  box.getSize(size);
  const maxDim = Math.max(size.x, size.y, size.z, 0.45);
  const dist = maxDim * 1.9;

  cams[0].position.set(center.x + dist * 0.55, center.y + dist * 0.25, center.z + dist * 0.85);
  cams[0].lookAt(center);

  cams[1].position.set(center.x + dist * 1.05, center.y + dist * 0.15, center.z);
  cams[1].lookAt(center);

  cams[2].position.set(center.x - dist * 0.55, center.y + dist * 0.28, center.z - dist * 0.85);
  cams[2].lookAt(center);

  cams[3].position.set(center.x + dist * 0.85, center.y + dist * 0.95, center.z + dist * 0.85);
  cams[3].lookAt(center);
}

function buildDebugVisuals(root) {
  debugGroup.clear();
  if (!debugToggle.checked || !root) return;

  root.updateMatrixWorld(true);
  root.traverse((node) => {
    const kind = node.userData?.kind;
    if (kind === 'root' && Array.isArray(node.userData.strike_targets)) {
      for (const tp of node.userData.strike_targets) {
        const p = new THREE.Vector3(tp[0], tp[1], tp[2]);
        const r = 0.07;
        const mat = new THREE.LineBasicMaterial({ color: 0xff4d5a });
        const pts = [
          p.clone().add(new THREE.Vector3(-r, 0, 0)), p.clone().add(new THREE.Vector3(r, 0, 0)),
          p.clone().add(new THREE.Vector3(0, -r, 0)), p.clone().add(new THREE.Vector3(0, r, 0)),
          p.clone().add(new THREE.Vector3(0, 0, -r)), p.clone().add(new THREE.Vector3(0, 0, r)),
        ];
        const geo = new THREE.BufferGeometry().setFromPoints(pts);
        debugGroup.add(new THREE.LineSegments(geo, mat));
      }
    } else if (kind === 'socket') {
      const axes = new THREE.AxesHelper(0.18);
      node.getWorldPosition(axes.position);
      node.getWorldQuaternion(axes.quaternion);
      debugGroup.add(axes);
    } else if (kind === 'bone') {
      const len = typeof node.userData.length === 'number' ? node.userData.length : 0.15;
      const start = new THREE.Vector3();
      const quat = new THREE.Quaternion();
      node.getWorldPosition(start);
      node.getWorldQuaternion(quat);
      const end = start.clone().add(new THREE.Vector3(0, len, 0).applyQuaternion(quat));

      const geo = new THREE.BufferGeometry().setFromPoints([start, end]);
      const mat = new THREE.LineBasicMaterial({ color: 0xf4c44e });
      debugGroup.add(new THREE.Line(geo, mat));

      const axes = new THREE.AxesHelper(0.06);
      axes.position.copy(start);
      axes.quaternion.copy(quat);
      debugGroup.add(axes);
    }
  });
}

function isVisibleInHierarchy(obj) {
  let cur = obj;
  while (cur) {
    if (!cur.visible) return false;
    cur = cur.parent;
  }
  return true;
}

function updateStatsReadout() {
  if (!currentGroup || !currentEntry) return;
  let tris = 0;
  currentGroup.traverse((obj) => {
    if (obj.isMesh && isVisibleInHierarchy(obj) && obj.geometry) {
      const geo = obj.geometry;
      tris += geo.index ? geo.index.count / 3 : geo.attributes.position.count / 3;
    }
  });
  const box = new THREE.Box3().setFromObject(currentGroup);
  const height = Math.max(0, box.max.y - box.min.y);
  statsEl.textContent = `${currentEntry.kind} | tris: ${Math.round(tris)} | height: ${height.toFixed(3)}u`;
}

function applyArmourVisibility() {
  if (!currentGroup) return;
  let hasArmour = false;
  currentGroup.traverse((obj) => {
    if (obj.userData?.kind === 'armour' || obj.name === 'armour') {
      hasArmour = true;
      obj.visible = armourToggle.checked;
    }
  });
  armourToggle.disabled = !hasArmour;
  updateStatsReadout();
}

function renderAll() {
  if (currentGroup) {
    buildDebugVisuals(currentGroup);
  }

  const viewports = [
    [0, HALF_H, HALF_W, HALF_H],
    [HALF_W, HALF_H, HALF_W, HALF_H],
    [0, 0, HALF_W, HALF_H],
    [HALF_W, 0, HALF_W, HALF_H],
  ];

  renderer.setRenderTarget(rtBg);
  renderer.setScissorTest(false);
  renderer.setClearColor(0x2a2f3d, 1);
  renderer.clear(true, true, false);
  renderer.setScissorTest(true);
  for (let i = 0; i < 4; i++) {
    const [x, y, w, h] = viewports[i];
    renderer.setViewport(x, y, w, h);
    renderer.setScissor(x, y, w, h);
    renderer.render(bgScene, cams[i]);
  }

  renderer.setRenderTarget(rtModel);
  renderer.setScissorTest(false);
  renderer.setClearColor(0x000000, 0);
  renderer.clear(true, true, false);
  renderer.setScissorTest(true);
  for (let i = 0; i < 4; i++) {
    const [x, y, w, h] = viewports[i];
    renderer.setViewport(x, y, w, h);
    renderer.setScissor(x, y, w, h);
    renderer.render(modelScene, cams[i]);
  }

  renderer.setRenderTarget(null);
  renderer.setScissorTest(false);
  renderer.setViewport(0, 0, WIDTH, HEIGHT);
  renderer.render(compScene, compCamera);

  if (debugToggle.checked) {
    renderer.clearDepth();
    renderer.setScissorTest(true);
    for (let i = 0; i < 4; i++) {
      const [x, y, w, h] = viewports[i];
      renderer.setViewport(x, y, w, h);
      renderer.setScissor(x, y, w, h);
      renderer.render(debugScene, cams[i]);
    }
    renderer.setScissorTest(false);
  }
}

async function loadGltf(url) {
  return new Promise((resolve, reject) => {
    loader.load(url, resolve, undefined, reject);
  });
}

function updateFrameReadout() {
  const fStr = String(currentFrame).padStart(2, '0');
  const tStr = String(totalFrames).padStart(2, '0');
  frameReadout.textContent = `F ${fStr}/${tStr}`;
  playBtn.textContent = isPlaying ? 'Pause' : 'Play';
  const hasClip = !!activeClip;
  playBtn.disabled = !hasClip;
  prevBtn.disabled = !hasClip;
  nextBtn.disabled = !hasClip;
}

function applyFramePose(frameIdx) {
  if (!mixer || !activeClip || !currentGroup) {
    if (currentGroup) {
      currentGroup.traverse((o) => {
        if (o.isSkinnedMesh && o.skeleton) o.skeleton.pose();
      });
      currentGroup.updateMatrixWorld(true);
    }
    updateFrameReadout();
    renderAll();
    return;
  }
  currentFrame = ((frameIdx % totalFrames) + totalFrames) % totalFrames;
  const t = totalFrames > 1 ? currentFrame / clipFps : 0;
  mixer.setTime(t);
  currentGroup.updateMatrixWorld(true);
  updateFrameReadout();
  renderAll();
}

function selectClip(clipName, initialFrame = 0) {
  if (activeAction) {
    activeAction.stop();
    activeAction = null;
  }
  activeClip = null;
  currentFrame = 0;
  totalFrames = 0;

  if (clipName !== 'Bind Pose' && mixer && currentAnimations.length > 0) {
    const found = THREE.AnimationClip.findByName(currentAnimations, clipName);
    if (found) {
      activeClip = found;
      const times = found.tracks[0]?.times;
      totalFrames = times ? times.length : 1;
      clipFps = totalFrames > 1 && found.duration > 0 ? (totalFrames - 1) / found.duration : 12;
      activeAction = mixer.clipAction(found);
      activeAction.play();
      currentFrame = Math.max(0, Math.min(totalFrames - 1, initialFrame));
    }
  }
  applyFramePose(currentFrame);
}

function tickPlayback(nowMs) {
  requestAnimationFrame(tickPlayback);
  if (!isPlaying || !mixer || !activeClip || !currentGroup) {
    lastTickMs = nowMs;
    return;
  }
  const dt = Math.min(0.05, Math.max(0, (nowMs - lastTickMs) / 1000));
  lastTickMs = nowMs;
  mixer.update(dt);
  currentGroup.updateMatrixWorld(true);
  if (totalFrames > 0 && activeClip.duration > 0) {
    const t = activeAction.time % activeClip.duration;
    currentFrame = Math.min(totalFrames - 1, Math.round(t * clipFps));
  }
  updateFrameReadout();
  renderAll();
}

async function loadSelectedAsset(requestedClip = null, requestedFrame = 0) {
  const entry = manifest.find((a) => a.id === assetSelect.value);
  if (!entry) return;
  currentEntry = entry;

  if (currentGroup) {
    modelScene.remove(currentGroup);
    currentGroup = null;
  }
  if (mixer) {
    mixer.stopAllAction();
    mixer = null;
  }
  activeAction = null;
  activeClip = null;

  const gltf = await loadGltf(entry.path);
  currentGroup = gltf.scene;
  currentAnimations = gltf.animations || [];
  modelScene.add(currentGroup);

  if (currentAnimations.length > 0) {
    mixer = new THREE.AnimationMixer(currentGroup);
  }

  const prevClip = requestedClip || clipSelect.value || 'Bind Pose';
  clipSelect.innerHTML = '<option value="Bind Pose">Bind Pose</option>';
  for (const anim of currentAnimations) {
    const opt = document.createElement('option');
    opt.value = anim.name;
    opt.textContent = anim.name;
    clipSelect.appendChild(opt);
  }
  if ([...clipSelect.options].some((o) => o.value === prevClip)) {
    clipSelect.value = prevClip;
  } else {
    clipSelect.value = 'Bind Pose';
  }
  clipSelect.disabled = currentAnimations.length === 0;

  // Prefer a socket named "weapon_main", otherwise fall back to the first declared socket node
  let socketNode = currentGroup.getObjectByName('weapon_main');
  if (!socketNode) {
    currentGroup.traverse((n) => {
      if (!socketNode && n.userData?.kind === 'socket') socketNode = n;
    });
  }
  weaponSelect.disabled = !socketNode;
  const weaponId = weaponSelect.value;
  if (weaponId && socketNode) {
    const itemEntry = manifest.find((a) => a.id === weaponId);
    if (itemEntry) {
      if (!itemCache.has(weaponId)) {
        const wGltf = await loadGltf(itemEntry.path);
        itemCache.set(weaponId, wGltf.scene);
      }
      socketNode.add(itemCache.get(weaponId).clone(true));
    }
  }

  applyArmourVisibility();
  frameCameras(currentGroup);
  selectClip(clipSelect.value, requestedFrame);
  window.__forgeReady = true;
}

async function init() {
  const params = new URLSearchParams(window.location.search);
  if (params.get('armour') === '1') armourToggle.checked = true;
  if (params.get('debug') === '1') debugToggle.checked = true;
  const reqClip = params.get('clip');
  const reqFrame = parseInt(params.get('frame') || '0', 10) || 0;
  if (params.get('play') === '1') isPlaying = true;

  const res = await fetch('/api/manifest');
  const data = await res.json();
  manifest = data.assets || [];

  assetSelect.innerHTML = '';
  weaponSelect.innerHTML = '<option value="">None</option>';
  for (const entry of manifest) {
    const opt = document.createElement('option');
    opt.value = entry.id;
    opt.textContent = `${entry.id} (${entry.kind})`;
    assetSelect.appendChild(opt);

    if (entry.kind === 'item') {
      const wOpt = document.createElement('option');
      wOpt.value = entry.id;
      wOpt.textContent = entry.id;
      weaponSelect.appendChild(wOpt);
    }
  }

  const requested = params.get('asset');
  if (requested && manifest.some((a) => a.id === requested)) {
    assetSelect.value = requested;
  }
  const firstItem = manifest.find((a) => a.kind === 'item')?.id || '';
  const reqWeapon = params.get('weapon') || (params.get('mount') === '1' ? firstItem : '');
  if (reqWeapon && manifest.some((a) => a.id === reqWeapon && a.kind === 'item')) {
    weaponSelect.value = reqWeapon;
  }

  assetSelect.addEventListener('change', () => {
    isPlaying = false;
    loadSelectedAsset();
  });
  clipSelect.addEventListener('change', () => {
    selectClip(clipSelect.value, 0);
  });
  playBtn.addEventListener('click', () => {
    if (!activeClip) return;
    isPlaying = !isPlaying;
    lastTickMs = performance.now();
    updateFrameReadout();
  });
  prevBtn.addEventListener('click', () => {
    if (!activeClip) return;
    isPlaying = false;
    applyFramePose(currentFrame - 1);
  });
  nextBtn.addEventListener('click', () => {
    if (!activeClip) return;
    isPlaying = false;
    applyFramePose(currentFrame + 1);
  });
  armourToggle.addEventListener('change', () => {
    applyArmourVisibility();
    renderAll();
  });
  weaponSelect.addEventListener('change', () => loadSelectedAsset(clipSelect.value, currentFrame));
  debugToggle.addEventListener('change', renderAll);

  await loadSelectedAsset(reqClip, reqFrame);
  requestAnimationFrame(tickPlayback);
}

init().catch((err) => {
  console.error('viewer init failed:', err);
  statsEl.textContent = 'error loading manifest';
});

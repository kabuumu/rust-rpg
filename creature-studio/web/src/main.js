import { evaluatePose } from "./animator.js";
import { clamp } from "./ik_solver.js";
import { StudioRenderer } from "./renderer.js";

const state = {
  presets: [],
  limbTemplates: [],
  attacks: [],
  weapons: [],
  currentPresetIdx: 0,
  spec: null,
  rig: null,
  clip: "idle",
  playing: true,
  phase: 0,
  speed: 1.0,
  weaponId: "unarmed",
  attackId: "slash_1h",
  meshResolution: 48,
  compilePending: false,
  compileQueued: false,
};

const el = {
  presetSelect: document.getElementById("presetSelect"),
  compileStatus: document.getElementById("compileStatus"),
  spinePanel: document.getElementById("spinePanel"),
  headPanel: document.getElementById("headPanel"),
  limbPanel: document.getElementById("limbPanel"),
  combatPanel: document.getElementById("combatPanel"),
  phaseSlider: document.getElementById("phaseSlider"),
  phaseLabel: document.getElementById("phaseLabel"),
  speedSlider: document.getElementById("speedSlider"),
  speedLabel: document.getElementById("speedLabel"),
  btnPlayPause: document.getElementById("btnPlayPause"),
};

const renderer = new StudioRenderer(document.getElementById("glCanvas"));

function deepClone(obj) {
  return JSON.parse(JSON.stringify(obj));
}

function setStatus(text, isError = false) {
  el.compileStatus.textContent = text;
  el.compileStatus.classList.toggle("error", isError);
}

async function compileSpec() {
  if (!state.spec) return;
  if (state.compilePending) {
    state.compileQueued = true;
    return;
  }
  state.compilePending = true;
  setStatus("Compiling...");
  try {
    const res = await fetch("/api/compile", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        spec: state.spec,
        mesh_resolution: state.meshResolution,
      }),
    });
    const data = await res.json();
    if (!res.ok) {
      setStatus(data.error || "Compile error", true);
    } else {
      state.rig = data;
      renderer.clearCache();
      const tris = data.skin_mesh?.triangle_count ?? 0;
      const ms = (data.compile_ms ?? 0).toFixed(1);
      setStatus(`${data.bones.length} bones • ${tris} tris (${ms}ms)`);
    }
  } catch (err) {
    setStatus(err.message, true);
  } finally {
    state.compilePending = false;
    if (state.compileQueued) {
      state.compileQueued = false;
      compileSpec();
    }
  }
}

function makeSliderRow(label, value, min, max, step, onChange) {
  const row = document.createElement("div");
  row.className = "row";
  const lbl = document.createElement("span");
  lbl.textContent = label;
  const input = document.createElement("input");
  input.type = "range";
  input.min = min;
  input.max = max;
  input.step = step;
  input.value = value;
  const val = document.createElement("span");
  val.className = "val";
  val.textContent = Number(value).toFixed(2);
  input.addEventListener("input", () => {
    const n = parseFloat(input.value);
    val.textContent = n.toFixed(2);
    onChange(n);
    compileSpec();
  });
  row.append(lbl, input, val);
  return row;
}

function renderSpinePanel() {
  const host = el.spinePanel;
  host.innerHTML = "";
  if (!state.spec) return;

  host.appendChild(
    makeSliderRow("Global Scale", state.spec.scale, 0.3, 2.5, 0.05, (v) => {
      state.spec.scale = v;
    })
  );

  const addBtn = document.createElement("button");
  addBtn.className = "btn-sm";
  addBtn.textContent = "+ Add Spine Node";
  addBtn.onclick = () => {
    const last = state.spec.spine[state.spec.spine.length - 1];
    state.spec.spine.push(deepClone(last));
    renderInspector();
    compileSpec();
  };
  host.appendChild(addBtn);

  state.spec.spine.forEach((node, idx) => {
    const card = document.createElement("div");
    card.className = "card";
    const head = document.createElement("div");
    head.className = "card-head";
    head.innerHTML = `<span>Node ${idx}</span>`;
    if (state.spec.spine.length > 2) {
      const del = document.createElement("button");
      del.className = "btn-sm";
      del.textContent = "Remove";
      del.onclick = () => {
        state.spec.spine.splice(idx, 1);
        for (const c of state.spec.limb_chains) {
          c.spine_index = Math.min(c.spine_index, state.spec.spine.length - 1);
        }
        renderInspector();
        compileSpec();
      };
      head.appendChild(del);
    }
    card.appendChild(head);
    card.appendChild(makeSliderRow("Length", node.length, 0.08, 0.8, 0.01, (v) => (node.length = v)));
    card.appendChild(makeSliderRow("Pitch", node.pitch_deg, -45, 90, 1, (v) => (node.pitch_deg = v)));
    card.appendChild(makeSliderRow("Radius X", node.radius_x, 0.03, 0.5, 0.01, (v) => (node.radius_x = v)));
    card.appendChild(makeSliderRow("Radius Y", node.radius_y, 0.03, 0.5, 0.01, (v) => (node.radius_y = v)));
    card.appendChild(makeSliderRow("Flex", node.flexibility, 0, 1, 0.05, (v) => (node.flexibility = v)));

    const gcRow = document.createElement("label");
    gcRow.className = "row";
    const gcCb = document.createElement("input");
    gcCb.type = "checkbox";
    gcCb.checked = node.ground_contact;
    gcCb.onchange = () => {
      node.ground_contact = gcCb.checked;
      compileSpec();
    };
    gcRow.append("Ground Contact", gcCb);
    card.appendChild(gcRow);
    host.appendChild(card);
  });
}

function renderHeadPanel() {
  const host = el.headPanel;
  host.innerHTML = "";
  if (!state.spec) return;
  const h = state.spec.head;

  const crCard = document.createElement("div");
  crCard.className = "card";
  crCard.innerHTML = `<div class="card-head">Cranium &amp; Snout</div>`;
  crCard.appendChild(makeSliderRow("Width", h.cranium.width, 0.1, 0.5, 0.01, (v) => (h.cranium.width = v)));
  crCard.appendChild(makeSliderRow("Height", h.cranium.height, 0.1, 0.5, 0.01, (v) => (h.cranium.height = v)));
  crCard.appendChild(makeSliderRow("Depth", h.cranium.depth, 0.1, 0.5, 0.01, (v) => (h.cranium.depth = v)));
  crCard.appendChild(makeSliderRow("Brow", h.cranium.brow_scale, 0.8, 1.8, 0.05, (v) => (h.cranium.brow_scale = v)));

  const snRow = document.createElement("label");
  snRow.className = "row";
  const snCb = document.createElement("input");
  snCb.type = "checkbox";
  snCb.checked = h.snout.enabled;
  snCb.onchange = () => {
    h.snout.enabled = snCb.checked;
    compileSpec();
  };
  snRow.append("Snout Enabled", snCb);
  crCard.appendChild(snRow);

  const jawRow = document.createElement("label");
  jawRow.className = "row";
  const jawCb = document.createElement("input");
  jawCb.type = "checkbox";
  jawCb.checked = h.snout.hinged_jaw;
  jawCb.onchange = () => {
    h.snout.hinged_jaw = jawCb.checked;
    compileSpec();
  };
  jawRow.append("Hinged Jaw", jawCb);
  crCard.appendChild(jawRow);

  crCard.appendChild(makeSliderRow("Snout Len", h.snout.length, 0.05, 0.4, 0.01, (v) => (h.snout.length = v)));
  host.appendChild(crCard);

  const addAtt = document.createElement("button");
  addAtt.className = "btn-sm";
  addAtt.textContent = "+ Add Horn / Ear / Fin";
  addAtt.onclick = () => {
    h.attachments.push({
      shape: "cone",
      pos: [0.08, 0.09, 0.0],
      rot_deg: [-20, 15, 15],
      length: 0.16,
      base_radius: 0.03,
      tip_radius: 0.006,
      curve_deg: 15,
      mirrored: true,
    });
    renderHeadPanel();
    compileSpec();
  };
  host.appendChild(addAtt);

  h.attachments.forEach((att, ai) => {
    const card = document.createElement("div");
    card.className = "card";
    const head = document.createElement("div");
    head.className = "card-head";
    head.innerHTML = `<span>Attachment ${ai} (${att.shape})</span>`;
    const del = document.createElement("button");
    del.className = "btn-sm";
    del.textContent = "Remove";
    del.onclick = () => {
      h.attachments.splice(ai, 1);
      renderHeadPanel();
      compileSpec();
    };
    head.appendChild(del);
    card.appendChild(head);
    card.appendChild(makeSliderRow("Length", att.length, 0.03, 0.4, 0.01, (v) => (att.length = v)));
    card.appendChild(makeSliderRow("Curve", att.curve_deg, -45, 45, 1, (v) => (att.curve_deg = v)));
    card.appendChild(makeSliderRow("Pos X", att.pos[0], 0.0, 0.25, 0.01, (v) => (att.pos[0] = v)));
    card.appendChild(makeSliderRow("Pos Y", att.pos[1], -0.15, 0.25, 0.01, (v) => (att.pos[1] = v)));
    host.appendChild(card);
  });
}

function renderLimbPanel() {
  const host = el.limbPanel;
  host.innerHTML = "";
  if (!state.spec) return;

  const stampRow = document.createElement("div");
  stampRow.className = "btn-row";
  for (const tpl of state.limbTemplates) {
    const b = document.createElement("button");
    b.className = "btn-sm";
    b.textContent = `+ ${tpl.label}`;
    b.onclick = () => {
      const clone = deepClone(tpl.template);
      clone.spine_index = Math.min(clone.spine_index, state.spec.spine.length - 1);
      state.spec.limb_chains.push(clone);
      renderLimbPanel();
      compileSpec();
    };
    stampRow.appendChild(b);
  }
  host.appendChild(stampRow);

  state.spec.limb_chains.forEach((chain, ci) => {
    const card = document.createElement("div");
    card.className = "card";
    const head = document.createElement("div");
    head.className = "card-head";
    head.innerHTML = `<span>Chain ${ci}: ${chain.role}</span>`;
    const del = document.createElement("button");
    del.className = "btn-sm";
    del.textContent = "Remove";
    del.onclick = () => {
      state.spec.limb_chains.splice(ci, 1);
      renderLimbPanel();
      compileSpec();
    };
    head.appendChild(del);
    card.appendChild(head);

    card.appendChild(
      makeSliderRow("Spine Idx", chain.spine_index, 0, state.spec.spine.length - 1, 1, (v) => {
        chain.spine_index = Math.round(v);
      })
    );
    card.appendChild(makeSliderRow("Splay", chain.splay_deg, 0, 170, 1, (v) => (chain.splay_deg = v)));
    chain.segments.forEach((seg, si) => {
      card.appendChild(
        makeSliderRow(`Seg ${si} Len`, seg.length, 0.08, 0.9, 0.01, (v) => (seg.length = v))
      );
      card.appendChild(
        makeSliderRow(`Seg ${si} Pitch`, seg.rest_pitch_deg, -135, 85, 1, (v) => (seg.rest_pitch_deg = v))
      );
    });
    host.appendChild(card);
  });
}

function renderCombatPanel() {
  const host = el.combatPanel;
  host.innerHTML = "";
  if (!state.spec) return;

  const wRow = document.createElement("label");
  wRow.className = "row";
  const wSel = document.createElement("select");
  for (const w of state.weapons) {
    const opt = document.createElement("option");
    opt.value = w.id;
    opt.textContent = w.name;
    if (w.id === state.weaponId) opt.selected = true;
    wSel.appendChild(opt);
  }
  wSel.onchange = () => {
    state.weaponId = wSel.value;
    const w = state.weapons.find((x) => x.id === state.weaponId);
    if (w && w.id !== "unarmed") {
      state.attackId = w.attack_id;
      renderCombatPanel();
    }
    renderer.attackRibbon = [];
  };
  wRow.append("Weapon", wSel);
  host.appendChild(wRow);

  const aRow = document.createElement("label");
  aRow.className = "row";
  const aSel = document.createElement("select");
  for (const a of state.attacks) {
    const opt = document.createElement("option");
    opt.value = a.id;
    opt.textContent = a.name;
    if (a.id === state.attackId) opt.selected = true;
    aSel.appendChild(opt);
  }
  aSel.onchange = () => {
    state.attackId = aSel.value;
    renderer.attackRibbon = [];
  };
  aRow.append("Attack Curve", aSel);
  host.appendChild(aRow);

  for (const key of ["primary", "secondary", "accent", "eye"]) {
    const pRow = document.createElement("label");
    pRow.className = "row";
    const inp = document.createElement("input");
    inp.type = "color";
    inp.value = state.spec.palette[key];
    inp.oninput = () => {
      state.spec.palette[key] = inp.value;
      compileSpec();
    };
    pRow.append(`Color ${key}`, inp);
    host.appendChild(pRow);
  }
}

function renderInspector() {
  renderSpinePanel();
  renderHeadPanel();
  renderLimbPanel();
  renderCombatPanel();
}

function selectPreset(idx) {
  state.currentPresetIdx = idx;
  state.spec = deepClone(state.presets[idx]);
  state.attackId = state.spec.default_attack_id;
  renderer.attackRibbon = [];
  renderInspector();
  compileSpec().then(() => {
    renderer.setCameraPreset("3/4", state.rig);
  });
}

function setupCameraControls() {
  const canvas = document.getElementById("glCanvas");
  let dragging = false;
  let panMode = false;
  let lastX = 0;
  let lastY = 0;

  canvas.addEventListener("contextmenu", (e) => e.preventDefault());
  canvas.addEventListener("pointerdown", (e) => {
    dragging = true;
    panMode = e.button === 2 || e.shiftKey;
    lastX = e.clientX;
    lastY = e.clientY;
    canvas.setPointerCapture(e.pointerId);
  });
  window.addEventListener("pointerup", () => {
    dragging = false;
  });
  canvas.addEventListener("pointermove", (e) => {
    if (!dragging) return;
    const dx = e.clientX - lastX;
    const dy = e.clientY - lastY;
    lastX = e.clientX;
    lastY = e.clientY;
    if (panMode) {
      renderer.camera.target[1] = clamp(renderer.camera.target[1] + dy * 0.004, 0, 4);
    } else {
      renderer.camera.yaw -= dx * 0.008;
      renderer.camera.pitch = clamp(renderer.camera.pitch + dy * 0.008, -0.35, 1.48);
    }
  });
  canvas.addEventListener(
    "wheel",
    (e) => {
      e.preventDefault();
      renderer.camera.dist = clamp(renderer.camera.dist * (1 + e.deltaY * 0.001), 0.8, 12);
    },
    { passive: false }
  );

  document.querySelectorAll("[data-cam]").forEach((btn) => {
    btn.onclick = () => renderer.setCameraPreset(btn.dataset.cam, state.rig);
  });
}

function setupUiEvents() {
  el.presetSelect.onchange = () => selectPreset(Number(el.presetSelect.value));

  document.getElementById("btnReset").onclick = () => selectPreset(state.currentPresetIdx);

  document.getElementById("btnRandomize").onclick = () => {
    if (!state.spec) return;
    state.spec.scale = Number((0.75 + Math.random() * 0.7).toFixed(2));
    for (const node of state.spec.spine) {
      node.radius_x = Number((node.radius_x * (0.85 + Math.random() * 0.35)).toFixed(2));
      node.radius_y = Number((node.radius_y * (0.85 + Math.random() * 0.35)).toFixed(2));
    }
    const randHex = () =>
      "#" +
      Math.floor(0x303030 + Math.random() * 0x9f9f9f)
        .toString(16)
        .padStart(6, "0");
    state.spec.palette.primary = randHex();
    state.spec.palette.accent = randHex();
    renderInspector();
    compileSpec();
  };

  const downloadJson = (filename, obj) => {
    const blob = new Blob([JSON.stringify(obj, null, 2)], { type: "application/json" });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = filename;
    a.click();
  };

  document.getElementById("btnExportSpec").onclick = () => {
    if (state.spec) downloadJson(`${state.spec.id}.spec.json`, state.spec);
  };

  document.getElementById("btnExportBlueprint").onclick = async () => {
    if (!state.spec) return;
    const res = await fetch("/api/export-blueprint", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(state.spec),
    });
    const bp = await res.json();
    downloadJson(`${state.spec.id}.blueprint.json`, bp);
  };

  document.getElementById("fileImportSpec").onchange = async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const text = await file.text();
    state.spec = JSON.parse(text);
    state.attackId = state.spec.default_attack_id || state.attackId;
    renderInspector();
    compileSpec();
  };

  document.querySelectorAll(".clip-btn").forEach((btn) => {
    btn.onclick = () => {
      document.querySelectorAll(".clip-btn").forEach((b) => b.classList.remove("active"));
      btn.classList.add("active");
      state.clip = btn.dataset.clip;
      renderer.attackRibbon = [];
    };
  });

  el.btnPlayPause.onclick = () => {
    state.playing = !state.playing;
    el.btnPlayPause.textContent = state.playing ? "Pause" : "Play";
  };

  el.phaseSlider.oninput = () => {
    state.playing = false;
    el.btnPlayPause.textContent = "Play";
    state.phase = parseFloat(el.phaseSlider.value);
    el.phaseLabel.textContent = `${Math.round(state.phase * 100)}%`;
  };

  el.speedSlider.oninput = () => {
    state.speed = parseFloat(el.speedSlider.value);
    el.speedLabel.textContent = `${state.speed.toFixed(1)}x`;
  };

  document.getElementById("ovSkeleton").onchange = (e) => (renderer.overlays.skeleton = e.target.checked);
  document.getElementById("ovIk").onchange = (e) => (renderer.overlays.ik = e.target.checked);
  document.getElementById("ovRibbon").onchange = (e) => (renderer.overlays.ribbon = e.target.checked);
  document.getElementById("ovWire").onchange = (e) => (renderer.overlays.wireframe = e.target.checked);
  document.getElementById("ovClay").onchange = (e) => (renderer.overlays.clayOverride = e.target.checked);
  document.getElementById("sculptQuality").onchange = (e) => {
    state.meshResolution = Number(e.target.value) || 48;
    compileSpec();
  };
}

async function init() {
  const [presets, limbTemplates, attacks, weapons] = await Promise.all([
    fetch("/api/presets").then((r) => r.json()),
    fetch("/api/limb-templates").then((r) => r.json()),
    fetch("/api/attacks").then((r) => r.json()),
    fetch("/api/weapons").then((r) => r.json()),
  ]);
  state.presets = presets;
  state.limbTemplates = limbTemplates;
  state.attacks = attacks;
  state.weapons = weapons;

  presets.forEach((p, idx) => {
    const opt = document.createElement("option");
    opt.value = idx;
    opt.textContent = p.name;
    el.presetSelect.appendChild(opt);
  });

  setupCameraControls();
  setupUiEvents();
  const params = new URLSearchParams(window.location.search);
  const reqPreset = params.get("preset") || "human";
  const presetIdx = presets.findIndex((p) => p.id === reqPreset);
  const startIdx = presetIdx >= 0 ? presetIdx : 0;
  el.presetSelect.value = startIdx;

  if (params.has("clip")) {
    state.clip = params.get("clip");
    document.querySelectorAll(".clip-btn").forEach((b) => {
      b.classList.toggle("active", b.dataset.clip === state.clip);
    });
  }
  if (params.has("phase")) {
    state.phase = clamp(parseFloat(params.get("phase")) || 0, 0, 1);
    el.phaseSlider.value = state.phase;
    el.phaseLabel.textContent = `${Math.round(state.phase * 100)}%`;
  }
  if (params.get("pause") === "1") {
    state.playing = false;
    el.btnPlayPause.textContent = "Play";
  }
  if (params.has("weapon")) {
    state.weaponId = params.get("weapon");
    const w = state.weapons.find((x) => x.id === state.weaponId);
    if (w && w.id !== "unarmed") state.attackId = w.attack_id;
  }
  if (params.get("clay") === "1") {
    renderer.overlays.clayOverride = true;
    document.getElementById("ovClay").checked = true;
  }

  state.currentPresetIdx = startIdx;
  state.spec = deepClone(state.presets[startIdx]);
  if (!params.has("weapon")) {
    state.attackId = state.spec.default_attack_id;
  }
  renderInspector();
  compileSpec().then(() => {
    renderer.setCameraPreset(params.get("cam") || "3/4", state.rig);
    if (params.has("dist")) renderer.camera.dist = parseFloat(params.get("dist"));
    if (params.has("targetY")) renderer.camera.target[1] = parseFloat(params.get("targetY"));
    if (params.has("yaw")) renderer.camera.yaw = parseFloat(params.get("yaw"));
    if (params.has("pitch")) renderer.camera.pitch = parseFloat(params.get("pitch"));
  });

  let lastTs = performance.now();
  function frame(ts) {
    const dt = Math.min(0.05, (ts - lastTs) / 1000);
    lastTs = ts;
    if (state.playing) {
      const rate = state.clip === "run" ? 1.4 : state.clip === "idle" ? 0.45 : 0.95;
      state.phase = (state.phase + dt * rate * state.speed) % 1;
      el.phaseSlider.value = state.phase;
      el.phaseLabel.textContent = `${Math.round(state.phase * 100)}%`;
    }

    if (state.rig) {
      const weapon = state.weapons.find((w) => w.id === state.weaponId) || null;
      const attackCurve =
        state.attacks.find((a) => a.id === state.attackId) || state.attacks[0] || null;
      const pose = evaluatePose(state.rig, {
        clip: state.clip,
        phase: state.phase,
        weapon,
        attackCurve,
      });

      if (state.clip === "attack" && pose.activeStrikeWorld) {
        if (state.phase < 0.08) renderer.attackRibbon = [];
        renderer.attackRibbon.push(pose.activeStrikeWorld);
        if (renderer.attackRibbon.length > 28) renderer.attackRibbon.shift();
      } else if (state.clip !== "attack") {
        renderer.attackRibbon = [];
      }

      renderer.render(state.rig, pose, weapon);
    }
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
}

init().catch((err) => setStatus(err.message, true));

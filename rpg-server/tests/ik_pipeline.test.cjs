const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const root = path.resolve(__dirname, "../..");
const source = fs.readFileSync(path.join(root, "rpg-server/src/sprite_baker.js"), "utf8");
const marker = "  class ModelRegistry";
const vfxMarker = "  function appendBlueprintMesh";
const itemMarker = "  class ItemIconBakerEngine";
const endMarker = "  window.SpriteBaker =";
assert.ok(source.includes(marker));
assert.ok(source.includes(vfxMarker));
assert.ok(source.includes(itemMarker));
assert.ok(source.includes(endMarker));
const context = { window: {} };
vm.runInNewContext(
  source.slice(0, source.indexOf(vfxMarker)) +
    source.slice(source.indexOf(itemMarker), source.indexOf(endMarker)) +
    "globalThis.rig = { compileBlueprint, evaluateProceduralPose, evaluateBoneMatrices, solveWeaponRig, solveActorPose, appendCombatVfx, blendPoses, mat4Identity, mat4Translate, mat4RotateY, applyLocalTransform, transformVec3, renderShapeBlueprint, ItemIconBakerEngine };\n})();",
  context
);
const { compileBlueprint, evaluateProceduralPose, evaluateBoneMatrices, solveWeaponRig, solveActorPose, appendCombatVfx, blendPoses, mat4Identity, mat4Translate, mat4RotateY, applyLocalTransform, transformVec3, renderShapeBlueprint, ItemIconBakerEngine } = context.rig;
const blueprint = compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, "data/models/human.json"), "utf8")));

test("attack recovery returns the hand target to its guard position", () => {
  const idle = evaluateProceduralPose(blueprint, "idle", 1);
  const attack = evaluateProceduralPose(blueprint, "attack", 1);
  assert.deepEqual(Array.from(attack.ikTargets.arm_right), Array.from(idle.ikTargets.arm_right));
});

test("attack windup and follow-through occupy distinct hand positions", () => {
  for (const id of ["human", "ogre"]) {
    const model = compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, `data/models/${id}.json`), "utf8")));
    const chain = model.ik_chains.find((entry) => entry.socket_role === "MainHand");
    const positions = [0.25, 0.75].map((phase) => {
      const pose = evaluateProceduralPose(model, "attack", phase);
      return evaluateBoneMatrices(model, pose, mat4Identity()).get(chain.tip);
    });
    const distance = Math.hypot(...[0, 1, 2].map((i) => positions[0][12 + i] - positions[1][12 + i]));
    assert.ok(distance > 0.2, `${id} attack displacement: ${distance}`);
  }
});

test("re-solving a pose for an offhand grip does not move the main hand", () => {
  const pose = evaluateProceduralPose(blueprint, "idle", 0.25);
  const before = evaluateBoneMatrices(blueprint, pose, mat4Identity()).get("hand_r");
  pose.ikTargets.arm_left = [0.1, 1, 0.25];
  const after = evaluateBoneMatrices(blueprint, pose, mat4Identity()).get("hand_r");
  assert.deepEqual(Array.from(after), Array.from(before));
});

test("walking leg chains follow their reachable targets", () => {
  for (const id of ["human", "ogre", "dog", "bear"]) {
    const model = compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, `data/models/${id}.json`), "utf8")));
    for (const phase of Array.from({ length: 21 }, (_, i) => i / 20)) {
      const pose = evaluateProceduralPose(model, "walk", phase);
      const matrices = evaluateBoneMatrices(model, pose, mat4Identity());
      for (const chain of model.ik_chains.filter((entry) => entry.role === "leg")) {
        const tip = matrices.get(chain.tip);
        const target = pose.ikTargets[chain.id];
        const distance = Math.hypot(...target.map((value, i) => tip[12 + i] - value - pose.rootOffset[i]));
        assert.ok(distance < 0.13, `${id} ${chain.id} at ${phase}: ${distance}`);
      }
    }
  }
});

test("walking feet stay level and planted tips hold their resting height", () => {
  for (const id of ["human", "ogre", "goblin", "dog", "bear"]) {
    const model = compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, `data/models/${id}.json`), "utf8")));
    for (const phase of [0.25, 0.75]) {
      const pose = evaluateProceduralPose(model, "walk", phase);
      const mats = evaluateBoneMatrices(model, pose, mat4RotateY(mat4Identity(), 0.8));
      for (const chain of model.ik_chains.filter((entry) => entry.role === "leg")) {
        const tip = mats.get(chain.tip);
        const up = tip[5] / Math.hypot(tip[4], tip[5], tip[6]);
        assert.ok(up > 0.98, `${id} ${chain.id} tip up: ${up}`);
        const swing = Math.sin((phase + (chain.phase || 0)) * Math.PI * 2);
        if (swing < 0) {
          const targetY = pose.ikTargets[chain.id][1] + pose.rootOffset[1];
          assert.ok(Math.abs(tip[13] - targetY) < 0.03, `${id} ${chain.id} planted height`);
        }
      }
    }
  }
});

test("humanoid lifted legs make a readable stride without excessive flex", () => {
  for (const id of ["human", "ogre"]) {
    const model = compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, `data/models/${id}.json`), "utf8")));
    for (const phase of [0.25, 0.75]) {
      const pose = evaluateProceduralPose(model, "walk", phase);
      const mats = evaluateBoneMatrices(model, pose, mat4Identity());
      const chain = model.ik_chains.find((entry) =>
        entry.role === "leg" && Math.sin((phase + (entry.phase || 0)) * Math.PI * 2) > 0.9);
      const hip = mats.get(chain.root);
      const knee = mats.get(chain.mid);
      const foot = mats.get(chain.tip);
      const planted = model.ik_chains.find((entry) => entry.role === "leg" && entry.id !== chain.id);
      const plantedFoot = mats.get(planted.tip);
      const upper = [0, 1, 2].map((i) => knee[12 + i] - hip[12 + i]);
      const lower = [0, 1, 2].map((i) => foot[12 + i] - knee[12 + i]);
      const hipAngle = Math.atan2(upper[2], -upper[1]) * 180 / Math.PI;
      const dot = upper.reduce((sum, value, i) => sum + value * lower[i], 0);
      const flex = Math.acos(Math.max(-1, Math.min(1, dot / Math.hypot(...upper) / Math.hypot(...lower)))) * 180 / Math.PI;
      assert.ok(hipAngle >= 25 && hipAngle <= 45, `${id} hip swing: ${hipAngle}`);
      assert.ok(flex >= 45 && flex <= 70, `${id} knee flex: ${flex}`);
      const stride = Math.abs(foot[14] - plantedFoot[14]) / (Math.hypot(...upper) + Math.hypot(...lower));
      assert.ok(stride > 0.55, `${id} stride separation: ${stride}`);
      assert.ok(foot[13] - plantedFoot[13] > 0.05, `${id} foot lift`);
    }
  }
});

test("radial legs bend upward and plant or lift close to the floor", () => {
  const model = compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, "data/models/spider_centaur.json"), "utf8")));
  for (const phase of [0, 0.25, 0.5, 0.75]) {
    const pose = evaluateProceduralPose(model, "walk", phase);
    const mats = evaluateBoneMatrices(model, pose, mat4Identity());
    for (const chain of model.ik_chains.filter((entry) => entry.role === "leg")) {
      const hip = mats.get(chain.root);
      const knee = mats.get(chain.mid);
      const tip = mats.get(chain.tip);
      const swing = Math.sin((phase + (chain.phase || 0)) * Math.PI * 2);
      assert.ok(knee[13] >= hip[13] - 0.03, `${chain.id} knee falls below hip at ${phase}`);
      assert.ok(tip[13] > -0.05 && tip[13] < 0.17, `${chain.id} tip height ${tip[13]}`);
      if (swing < -0.001) assert.ok(Math.abs(tip[13]) < 0.05, `${chain.id} planted height ${tip[13]}`);
    }
  }
});

test("articulated poses produce finite matrices for every model", () => {
  const directory = path.join(root, "data/models");
  for (const name of fs.readdirSync(directory).filter((entry) => entry.endsWith(".json"))) {
    const model = compileBlueprint(JSON.parse(fs.readFileSync(path.join(directory, name), "utf8")));
    for (const animation of ["idle", "walk", "attack"]) {
      for (const phase of [0, 0.25, 0.5, 0.75, 1]) {
        const pose = evaluateProceduralPose(model, animation, phase);
        const matrices = evaluateBoneMatrices(model, pose, mat4Identity());
        for (const [bone, matrix] of matrices) {
          assert.ok(Array.from(matrix).every(Number.isFinite), `${name} ${bone} ${animation} ${phase}`);
        }
      }
    }
  }
});

test("armour parts render on their matching segments and support legacy bones", () => {
  const shape = JSON.parse(fs.readFileSync(path.join(root, "data/armour_shapes/legs_plate_greaves.json"), "utf8"));
  const piece = { armour_class: "plate", color_rgb: [100, 100, 100] };
  const render = (segment, selectedShape = shape) => {
    let count = 0;
    const mesh = {
      addFrustum: () => { count++; },
      addEllipsoid: () => { count++; },
      addCone: () => { count++; },
      addChain: () => { count++; },
    };
    renderShapeBlueprint(mesh, mat4Identity(), [1, 1, 1], piece, selectedShape, false, 1, "primary", segment);
    return count;
  };
  assert.equal(render("upper"), shape.parts.filter((part) => part.armour_segment === "upper").length);
  assert.equal(render("lower"), shape.parts.filter((part) => part.armour_segment === "lower").length);
  assert.equal(render(null), shape.parts.length);
  const legacy = { ...shape, parts: shape.parts.map(({ armour_segment, ...part }) => part) };
  assert.equal(render("upper", legacy), shape.parts.length);
  assert.equal(render("lower", legacy), shape.parts.length);
});

test("segmented armour shells span each limb section", () => {
  for (const id of ["legs_mail_chausses", "legs_padded_chausses", "legs_plate_greaves",
    "torso_mail_hauberk", "torso_padded_gambeson", "torso_plate_cuirass"]) {
    const shape = JSON.parse(fs.readFileSync(path.join(root, `data/armour_shapes/${id}.json`), "utf8"));
    for (const segment of ["upper", "lower"]) {
      const shell = shape.parts.find((part) =>
        part.armour_segment === segment && part.kind === "frustum" && part.height === 1);
      assert.ok(shell, `${id} ${segment} shell`);
      assert.equal(shell.offset[1], -0.5, `${id} ${segment} shell bottom`);
      assert.equal(shell.offset[1] + shell.height, 0.5, `${id} ${segment} shell top`);
    }
  }
});

test("sleeve bounds follow the actual upper and lower arm lengths", () => {
  const directory = path.join(root, "data/models");
  for (const name of fs.readdirSync(directory).filter((entry) => entry.endsWith(".json"))) {
    const model = compileBlueprint(JSON.parse(fs.readFileSync(path.join(directory, name), "utf8")));
    for (const chain of model.ik_chains.filter((entry) => entry.role === "arm")) {
      for (const [boneId, childId, segment] of [
        [chain.root, chain.mid, "upper"], [chain.mid, chain.tip, "lower"],
      ]) {
        const bone = model.boneById.get(boneId);
        const child = model.boneById.get(childId);
        if (!bone || !child || bone.armour_segment !== segment || bone.armour_attach !== "sleeve") continue;
        const length = Math.hypot(...child.offset);
        assert.ok(Math.abs(bone.armour_bounds[1] - length) < 0.001, `${name} ${boneId} sleeve length`);
        assert.ok(Math.abs(bone.armour_offset[1] + length / 2) < 0.001, `${name} ${boneId} sleeve center`);
      }
    }
  }
});

test("item grip anchors coincide with the transformed hand socket", () => {
  const baker = new ItemIconBakerEngine();
  const directory = path.join(root, "data/item_models");
  const models = Object.fromEntries(fs.readdirSync(directory).filter((name) => name.endsWith(".json")).map((name) => {
    const model = JSON.parse(fs.readFileSync(path.join(directory, name), "utf8"));
    return [model.id, model];
  }));
  baker.register(models);
  const socket = mat4RotateY(mat4Translate(mat4Identity(), 2, 3, 4), 0.7);
  for (const model of Object.values(models).filter((item) => item.grip_anchor)) {
    const mount = baker.getMountMatrix(socket, { icon_model_id: model.id });
    const actual = transformVec3(mount, ...model.grip_anchor);
    const expected = transformVec3(socket, 0, 0, 0);
    assert.ok(Math.hypot(...actual.map((value, i) => value - expected[i])) < 1e-5, model.id);
  }
});

const loadModel = (id) => compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, `data/models/${id}.json`), "utf8")));
const itemModels = Object.fromEntries(fs.readdirSync(path.join(root, "data/item_models"))
  .filter((name) => name.endsWith(".json"))
  .map((name) => JSON.parse(fs.readFileSync(path.join(root, "data/item_models", name), "utf8")))
  .map((model) => [model.id, model]));
const weaponDefs = (() => {
  const text = fs.readFileSync(path.join(root, "data/weapons.toml"), "utf8");
  return text.split("[[weapons]]").slice(1).map((block) => {
    const field = (key) => (block.match(new RegExp(`^${key} = "([^"]*)"`, "m")) || [])[1];
    return { id: field("id"), name: field("name"), style: field("attack_style"), hand: field("hand_slot"),
      model: field("icon_model_id") || field("silhouette"), weaponClass: field("weapon_class") };
  });
})();
const labGear = JSON.parse(fs.readFileSync(path.join(root, "data/model_lab_gear.json"), "utf8"));
const presetWeapon = (style) => {
  const preset = labGear.presets.find((entry) => {
    const def = weaponDefs.find((w) => w.id === entry.main_hand);
    return def && def.style === style;
  });
  assert.ok(preset, `lab gear preset for ${style}`);
  const main = weaponDefs.find((w) => w.id === preset.main_hand);
  const off = preset.off_hand ? weaponDefs.find((w) => w.id === preset.off_hand) : null;
  return { preset, main, off };
};
const makeBaker = () => {
  const baker = new ItemIconBakerEngine();
  baker.register(itemModels);
  return baker;
};
const labActor = (modelId, style) => {
  const { main, off } = presetWeapon(style);
  return {
    model_id: modelId,
    stance_pose: "balanced",
    attack_style: style,
    visual_main_hand: { icon_model_id: main.model, attack_style: style },
    visual_off_hand: off ? { icon_model_id: off.model } : null,
  };
};
const F3 = 0.42;
const dist = (a, b) => Math.hypot(...[0, 1, 2].map((i) => a[i] - b[i]));
const socketWorld = (model, mats, role) => {
  const bone = model.sortedBones.find((entry) => entry.socket === role);
  const m = applyLocalTransform(mats.get(bone.id), bone.socket_offset, bone.socket_rot_deg);
  return [m[12], m[13], m[14]];
};

const presetStyles = Array.from(
  new Set(
    labGear.presets
      .filter((entry) => entry.main_hand)
      .map((entry) => weaponDefs.find((w) => w.id === entry.main_hand)?.style)
      .filter(Boolean)
  )
);
const presetMeleeStyles = presetStyles.filter((s) => s !== "bow_2h");
const presetTwoHandStyles = presetStyles.filter((s) => s.endsWith("_2h"));

test("every weapon declares an attack_style and its item model a tip_anchor", () => {
  const styles = new Set(["slash_1h", "thrust_1h", "bludgeon_1h", "slash_2h", "thrust_2h", "bludgeon_2h", "bow_2h"]);
  for (const weapon of weaponDefs) {
    assert.ok(styles.has(weapon.style), `${weapon.id} attack_style ${weapon.style}`);
    assert.ok(Array.isArray(itemModels[weapon.model].tip_anchor), `${weapon.model} tip_anchor`);
  }
  for (const style of presetStyles) presetWeapon(style);
});

test("F3 impact points every melee weapon forward along the facing axis", () => {
  const baker = makeBaker();
  const thresholds = { slash_1h: 0.35, bludgeon_1h: 0.35, slash_2h: 0.35, bludgeon_2h: 0.35, thrust_1h: 0.70, thrust_2h: 0.70 };
  for (const id of ["human", "goblin", "ogre", "spider_centaur"]) {
    const model = loadModel(id);
    for (const style of presetMeleeStyles) {
      const minimum = thresholds[style];
      for (const yaw of [0, 0.8]) {
        const rootMat = mat4RotateY(mat4Identity(), yaw);
        const solved = solveActorPose(model, labActor(id, style), "attack", F3, rootMat, baker);
        const { gripWorld, tipWorld } = solved.weapon;
        const d = tipWorld.map((value, i) => value - gripWorld[i]);
        const facing = [Math.sin(yaw), 0, Math.cos(yaw)];
        const forward = (d[0] * facing[0] + d[2] * facing[2]) / Math.hypot(...d);
        assert.ok(forward >= minimum, `${id} ${style} yaw ${yaw}: forward ${forward.toFixed(3)} < ${minimum}`);
      }
    }
  }
});

test("melee strikes pitch toward a low target while still projecting forward", () => {
  const baker = makeBaker();
  const model = loadModel("human");
  const target = { height: 0.25, distance: 1.1 };
  for (const style of presetMeleeStyles) {
    const level = solveActorPose(model, labActor("human", style), "attack", F3, mat4Identity(), baker).weapon;
    const low = solveActorPose(model, labActor("human", style), "attack", F3, mat4Identity(), baker, { strikeTarget: target }).weapon;
    assert.ok(low.tipWorld[1] < level.tipWorld[1] - 0.25, `${style} tip did not drop toward target`);
    assert.ok(Math.abs(low.tipWorld[1] - target.height) <= 0.3, `${style} tip height ${low.tipWorld[1].toFixed(2)}`);
    assert.ok(low.tipWorld[1] > 0.05 && low.tipWorld[2] > low.gripWorld[2], `${style} tip stays above floor and ahead of grip`);
  }
});

test("attack styles move the weapon tip through distinct windup, impact and recovery positions", () => {
  const baker = makeBaker();
  const model = loadModel("human");
  for (const style of presetStyles) {
    const tips = [0.16, F3, 0.70].map((u) => {
      const { weapon } = solveActorPose(model, labActor("human", style), "attack", u, mat4Identity(), baker);
      return style === "bow_2h" ? weapon.secondaryWorld : weapon.tipWorld;
    });
    assert.ok(dist(tips[0], tips[1]) > 0.12, `${style} F1->F3 ${dist(tips[0], tips[1])}`);
    if (style !== "bow_2h") assert.ok(dist(tips[1], tips[2]) > 0.08, `${style} F3->F5 ${dist(tips[1], tips[2])}`);
  }
});

test("impact VFX anchors at the transformed weapon tip on F3", () => {
  const baker = makeBaker();
  for (const id of ["human", "goblin"]) {
    const model = loadModel(id);
    for (const style of presetMeleeStyles) {
      const actor = labActor(id, style);
      const solved = solveActorPose(model, actor, "attack", F3, mat4Identity(), baker);
      const weapon = baker.getItemBlueprint(actor.visual_main_hand);
      const tip = transformVec3(solved.weapon.mount, ...weapon.tip_anchor);
      const emitted = [];
      const mesh = {
        surfaceClass: 0, visState: 1,
        addEllipsoid: (m) => emitted.push([m[12], m[13], m[14]]),
        addFrustum: () => {},
      };
      const anchor = appendCombatVfx(mesh, "attack", F3, { anchor: solved.weapon.tipWorld, trail: [], size: 0.1 });
      assert.ok(dist(anchor, tip) <= 0.15, `${id} ${style} anchor ${dist(anchor, tip)}`);
      assert.ok(emitted.length > 0 && dist(emitted[0], tip) <= 0.15, `${id} ${style} burst`);
      const head = solved.matrices.get(model.sortedBones.find((bone) => !bone.parent).id);
      assert.ok(tip[2] > head[14], `${id} ${style} impact in front of the body`);
    }
  }
});

test("two-handed grips and the bow draw hand stay on their anchors", () => {
  const baker = makeBaker();
  for (const id of ["human", "goblin", "ogre"]) {
    const model = loadModel(id);
    for (const style of presetTwoHandStyles) {
      const actor = labActor(id, style);
      for (const [animation, phases] of [["idle", [0, 0.5]], ["walk", [0, 0.16, 0.3, 0.42, 0.54, 0.7, 0.85]], ["attack", [0.16, F3, 0.7]]]) {
        for (const phase of phases) {
          const solved = solveActorPose(model, actor, animation, phase, mat4Identity(), baker);
          const { weapon } = solved;
          assert.ok(weapon.secondaryRole, `${id} ${style} uses a secondary grip`);
          const blueprint = baker.getItemBlueprint(actor.visual_main_hand);
          assert.equal(weapon.mountRole, blueprint.mount_socket || "MainHand");
          const hand = socketWorld(model, solved.matrices, weapon.secondaryRole);
          const error = dist(hand, weapon.secondaryWorld);
          assert.ok(error <= 0.08, `${id} ${style} ${animation} ${phase}: ${error.toFixed(3)}`);
          const mountHand = socketWorld(model, solved.matrices, weapon.mountRole);
          assert.ok(dist(mountHand, weapon.gripWorld) <= 0.02, `${id} ${style} mount grip`);
        }
      }
    }
  }
});

test("bow draws the string back toward the archer at F3", () => {
  if (!presetStyles.includes("bow_2h")) return;
  const baker = makeBaker();
  const model = loadModel("human");
  const actor = labActor("human", "bow_2h");
  const rest = solveActorPose(model, actor, "attack", 0, mat4Identity(), baker).weapon;
  const drawn = solveActorPose(model, actor, "attack", F3, mat4Identity(), baker).weapon;
  assert.ok(drawn.draw > 0.9 && rest.draw < 0.1);
  const restGap = dist(rest.secondaryWorld, rest.gripWorld);
  const drawnGap = dist(drawn.secondaryWorld, drawn.gripWorld);
  assert.ok(drawnGap - restGap > 0.25, `draw travel ${drawnGap - restGap}`);
  assert.ok(drawn.tipWorld[2] > drawn.secondaryWorld[2] + 0.4, "arrow points at the target");
});

test("spider legs step with alternating tetrapod groups and stay grounded", () => {
  const model = loadModel("spider_centaur");
  const legs = model.ik_chains.filter((entry) => entry.role === "leg");
  assert.equal(legs.length, 8);
  const frames = [0, 0.16, 0.30, 0.42, 0.54, 0.70, 0.85, 1.0];
  const samples = frames.map((u) => {
    const pose = evaluateProceduralPose(model, "walk", u);
    return evaluateBoneMatrices(model, pose, mat4Identity());
  });
  for (const chain of legs) {
    const tips = samples.map((mats) => mats.get(chain.tip));
    const xs = tips.map((m) => m[12]);
    const ys = tips.map((m) => m[13]);
    const zs = tips.map((m) => m[14]);
    const travel = Math.hypot(Math.max(...xs) - Math.min(...xs), Math.max(...zs) - Math.min(...zs));
    assert.ok(travel >= 0.15, `${chain.id} travel ${travel}`);
    assert.ok(Math.max(...ys) - Math.min(...ys) >= 0.06, `${chain.id} lift`);
    assert.ok(Math.abs(Math.min(...ys)) <= 0.08, `${chain.id} floor contact ${Math.min(...ys)}`);
    for (const mats of samples) {
      assert.ok(mats.get(chain.mid)[13] > mats.get(chain.root)[13], `${chain.id} knee arches above hip`);
    }
    const opposite = legs.find((entry) => entry.id === chain.id.replace(/_(left|right)$/, (m, side) => `_${side === "left" ? "right" : "left"}`));
    assert.equal(Math.abs(((chain.phase - opposite.phase) % 1 + 1) % 1), 0.5, `${chain.id} opposite phase`);
    assert.ok([0, 0.5].includes(chain.phase), `${chain.id} tetrapod phase`);
  }
});

test("bear hind knees bend forward while front elbows bend backward", () => {
  const model = loadModel("bear");
  const kneeOffset = (mats, chain) => {
    const hip = mats.get(chain.root), knee = mats.get(chain.mid), paw = mats.get(chain.tip);
    const s = (knee[13] - hip[13]) / (paw[13] - hip[13]);
    return knee[14] - (hip[14] + (paw[14] - hip[14]) * s);
  };
  for (const phase of [0, 0.16, 0.30, 0.42, 0.54, 0.70, 0.85]) {
    const pose = evaluateProceduralPose(model, "walk", phase);
    const mats = evaluateBoneMatrices(model, pose, mat4Identity());
    for (const chain of model.ik_chains.filter((entry) => entry.role === "leg")) {
      const offset = kneeOffset(mats, chain);
      const hind = mats.get(chain.root)[14] < 0;
      if (hind) assert.ok(offset > 0.005, `${chain.id} hind knee forward at ${phase}: ${offset}`);
      else assert.ok(offset < -0.005, `${chain.id} front elbow backward at ${phase}: ${offset}`);
    }
  }
});

test("door leaves rotate on their hinge between closed and open states", () => {
  const door = compileBlueprint(JSON.parse(fs.readFileSync(path.join(root, "data/tile_models/door_double_wood.json"), "utf8")));
  const leafYaw = (stateName, t = null) => {
    const poseOf = (name) => door.poses[door.states[name].pose];
    const pose = t === null
      ? blendPoses(door, poseOf(stateName), poseOf(stateName), 0, null)
      : blendPoses(door, poseOf("closed"), poseOf("open"), t, null);
    const mats = evaluateBoneMatrices(door, pose, mat4Identity());
    return door.sortedBones.filter((bone) => bone.parent).map((bone) => {
      const m = mats.get(bone.id);
      return Math.atan2(m[8], m[10]) * 180 / Math.PI;
    });
  };
  const closed = leafYaw("closed");
  const open = leafYaw("open");
  const half = leafYaw(null, 0.5);
  assert.ok(closed.length >= 2);
  closed.forEach((yaw, i) => {
    assert.ok(Math.abs(open[i] - yaw) >= 60, `leaf ${i} swing ${open[i] - yaw}`);
    assert.ok(Math.abs(half[i] - yaw) > 20 && Math.abs(half[i] - yaw) < Math.abs(open[i] - yaw), `leaf ${i} eases`);
  });
});

test("quaternius weapon manifest maps every droppable weapon to a unique glTF pointing forward in hand_r", () => {
  const manifest = JSON.parse(fs.readFileSync(path.join(root, "assets/quaternius/quaternius_manifest.json"), "utf8"));
  const wMap = manifest.weapons_by_silhouette || {};
  const weaponsToml = fs.readFileSync(path.join(root, "data/weapons.toml"), "utf8");
  const blocks = weaponsToml.split("[[weapons]]").slice(1);

  const seenUrls = new Map();
  for (const [sil, entry] of Object.entries(wMap)) {
    if (entry.url.startsWith("/api/forge/item/") && entry.url.endsWith(".glb")) {
      const id = entry.url.slice("/api/forge/item/".length, -4);
      const recipePath = path.join(root, "asset-forge/recipes/items", `${id}.toml`);
      assert.ok(fs.existsSync(recipePath), `Missing asset-forge item recipe for ${sil}: ${recipePath}`);
    } else {
      const gltfPath = path.join(root, entry.url.replace(/^\//, ""));
      assert.ok(fs.existsSync(gltfPath), `Missing weapon glTF for ${sil}: ${gltfPath}`);
    }
    assert.ok(!seenUrls.has(entry.url), `Duplicate weapon glTF ${entry.url} for ${sil} and ${seenUrls.get(entry.url)}`);
    seenUrls.set(entry.url, sil);
  }

  for (const block of blocks) {
    const id = (block.match(/^id = "([^"]*)"/m) || [])[1];
    const sil = (block.match(/^silhouette = "([^"]*)"/m) || [])[1];
    const droppable = !/^droppable = false/m.test(block);
    if (droppable) {
      assert.ok(wMap[sil], `Droppable weapon ${id} silhouette "${sil}" missing from quaternius_manifest.json`);
    }
  }

  const deg2rad = Math.PI / 180;
  const mat4Mul = (a, b) => {
    const out = new Float32Array(16);
    for (let c = 0; c < 4; c++) {
      const b0 = b[c * 4], b1 = b[c * 4 + 1], b2 = b[c * 4 + 2], b3 = b[c * 4 + 3];
      out[c * 4] = a[0] * b0 + a[4] * b1 + a[8] * b2 + a[12] * b3;
      out[c * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9] * b2 + a[13] * b3;
      out[c * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
      out[c * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
    }
    return out;
  };
  const mat4FromTRS = (t, q, s) => {
    const [x, y, z, w] = q, [sx, sy, sz] = s;
    const x2 = x + x, y2 = y + y, z2 = z + z;
    const xx = x * x2, xy = x * y2, xz = x * z2, yy = y * y2, yz = y * z2, zz = z * z2;
    const wx = w * x2, wy = w * y2, wz = w * z2;
    return new Float32Array([
      (1 - (yy + zz)) * sx, (xy + wz) * sx, (xz - wy) * sx, 0,
      (xy - wz) * sy, (1 - (xx + zz)) * sy, (yz + wx) * sy, 0,
      (xz + wy) * sz, (yz - wx) * sz, (1 - (xx + yy)) * sz, 0,
      t[0], t[1], t[2], 1,
    ]);
  };
  const applyTRS = (offset, rotDeg, scale) => {
    let m = mat4Identity();
    if (offset) m = mat4Translate(m, offset[0] || 0, offset[1] || 0, offset[2] || 0);
    if (rotDeg) {
      if (rotDeg[1]) m = mat4RotateY(m, rotDeg[1] * deg2rad);
      if (rotDeg[0]) {
        const c = Math.cos(rotDeg[0] * deg2rad), s = Math.sin(rotDeg[0] * deg2rad);
        m = mat4Mul(m, new Float32Array([1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 0, 1]));
      }
      if (rotDeg[2]) {
        const c = Math.cos(rotDeg[2] * deg2rad), s = Math.sin(rotDeg[2] * deg2rad);
        m = mat4Mul(m, new Float32Array([c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]));
      }
    }
    if (scale) {
      m = mat4Mul(m, new Float32Array([scale[0] ?? 1, 0, 0, 0, 0, scale[1] ?? 1, 0, 0, 0, 0, scale[2] ?? 1, 0, 0, 0, 0, 1]));
    }
    return m;
  };

  for (const sil of ["sword", "dagger", "axe", "pickaxe"]) {
    const entry = wMap[sil];
    assert.ok(entry, `Missing handheld melee weapon ${sil}`);
    if (entry.url.startsWith("/api/forge/item/") && entry.url.endsWith(".glb")) {
      const id = entry.url.slice("/api/forge/item/".length, -4);
      const recipeText = fs.readFileSync(path.join(root, "asset-forge/recipes/items", `${id}.toml`), "utf8");
      assert.ok(recipeText.includes("[[parts]]"), `Forge item ${id} must define [[parts]]`);
      assert.ok(recipeText.includes("[contact]"), `Forge item ${id} must define [contact]`);
      continue;
    }
    const gltfPath = path.join(root, entry.url.replace(/^\//, ""));
    const gltf = JSON.parse(fs.readFileSync(gltfPath, "utf8"));
    const bin = fs.readFileSync(gltfPath.replace(/\.gltf$/, ".bin"));
    const n = gltf.nodes[0];
    const nodeRest = mat4FromTRS(n.translation || [0, 0, 0], n.rotation || [0, 0, 0, 1], n.scale || [1, 1, 1]);
    const m = mat4Mul(applyTRS(entry.hand_offset, entry.hand_rot_deg, entry.hand_scale), nodeRest);
    let minZ = Infinity, maxZ = -Infinity;
    for (const pr of gltf.meshes[0].primitives) {
      const acc = gltf.accessors[pr.attributes.POSITION];
      const bv = gltf.bufferViews[acc.bufferView];
      const off = (bv.byteOffset || 0) + (acc.byteOffset || 0);
      for (let i = 0; i < acc.count; i++) {
        const x = bin.readFloatLE(off + i * 12);
        const y = bin.readFloatLE(off + i * 12 + 4);
        const z = bin.readFloatLE(off + i * 12 + 8);
        const wz = m[2] * x + m[6] * y + m[10] * z + m[14];
        if (wz < minZ) minZ = wz;
        if (wz > maxZ) maxZ = wz;
      }
    }
    assert.ok(maxZ > 0.25, `${sil} tip must point forward along +Z in hand_r (maxZ=${maxZ.toFixed(3)})`);
    assert.ok(maxZ > Math.abs(minZ), `${sil} blade/head must extend further forward than pommel (minZ=${minZ.toFixed(3)}, maxZ=${maxZ.toFixed(3)})`);
  }
});

test("quaternius outfit retargeting aligns boots to base body and geometric masking preserves exposed limbs", () => {
  const ql = require("../src/quaternius_loader.js");

  const loadGltfModel = (relPath) => {
    const absPath = path.join(root, relPath);
    const gltf = JSON.parse(fs.readFileSync(absPath, "utf8"));
    const dir = path.dirname(absPath);
    const bufs = (gltf.buffers || []).map((b) => fs.readFileSync(path.join(dir, decodeURIComponent(b.uri))));
    const readAcc = (idx) => {
      const acc = gltf.accessors[idx];
      const bv = gltf.bufferViews[acc.bufferView];
      const buf = bufs[bv.buffer || 0];
      const tc = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT4: 16 }[acc.type];
      const cs = { 5121: 1, 5123: 2, 5125: 4, 5126: 4 }[acc.componentType];
      const off = (bv.byteOffset || 0) + (acc.byteOffset || 0);
      const stride = bv.byteStride && bv.byteStride > 0 ? bv.byteStride : tc * cs;
      const out = new Float32Array(acc.count * tc);
      for (let i = 0; i < acc.count; i++) {
        for (let k = 0; k < tc; k++) {
          const p0 = off + i * stride + k * cs;
          if (acc.componentType === 5126) out[i * tc + k] = buf.readFloatLE(p0);
          else if (acc.componentType === 5123) out[i * tc + k] = buf.readUInt16LE(p0);
          else if (acc.componentType === 5121) out[i * tc + k] = buf.readUInt8(p0);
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
      mesh: n.mesh,
      skin: n.skin,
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
    const skin = { joints, jointByName: new Map(joints.map((j) => [j.name, j])) };

    const primitives = [];
    for (const n of nodes) {
      if (n.mesh === undefined) continue;
      for (const pr of gltf.meshes[n.mesh].primitives) {
        primitives.push({
          nodeName: n.name,
          pos: readAcc(pr.attributes.POSITION),
          jointsData: readAcc(pr.attributes.JOINTS_0),
          weightsData: readAcc(pr.attributes.WEIGHTS_0),
        });
      }
    }
    const pelvis = nodes.find((n) => n.name === "pelvis");
    return {
      url: relPath,
      nodes,
      sceneRoots,
      skin,
      primitives,
      pelvisHeight: pelvis ? (pelvis.translation[2] || 0.9) : 0.9,
    };
  };

  const base = loadGltfModel("assets/quaternius/characters/Base Characters/Superhero_Male_FullBody.gltf");
  const peasant = loadGltfModel("assets/quaternius/outfits/Outfits/Male_Peasant.gltf");
  const ranger = loadGltfModel("assets/quaternius/outfits/Outfits/Male_Ranger.gltf");

  const mgr = new ql.QuaterniusAssetManager();
  const basePose = mgr.evaluatePose(base, "Idle_Loop", 0, true);
  const retargeted = mgr.buildRetargetedJointMats(base, basePose, ranger);

  const skinnedCentroid = (model, nodeName, boneName, jointMats) => {
    const pr = model.primitives.find((p) => p.nodeName === nodeName);
    const targetJi = model.skin.jointByName.get(boneName).index;
    let sx = 0, sy = 0, sz = 0, cnt = 0;
    for (let v = 0; v < pr.pos.length / 3; v++) {
      if (ql.getDominantJoint(pr.jointsData, pr.weightsData, v) !== targetJi) continue;
      const vx = pr.pos[v * 3], vy = pr.pos[v * 3 + 1], vz = pr.pos[v * 3 + 2];
      let x = 0, y = 0, z = 0;
      for (let k = 0; k < 4; k++) {
        const w = pr.weightsData[v * 4 + k];
        if (w <= 0) continue;
        const ji = pr.jointsData[v * 4 + k] | 0;
        const o = ji * 16;
        x += w * (jointMats[o] * vx + jointMats[o + 4] * vy + jointMats[o + 8] * vz + jointMats[o + 12]);
        y += w * (jointMats[o + 1] * vx + jointMats[o + 5] * vy + jointMats[o + 9] * vz + jointMats[o + 13]);
        z += w * (jointMats[o + 2] * vx + jointMats[o + 6] * vy + jointMats[o + 10] * vz + jointMats[o + 14]);
      }
      sx += x; sy += y; sz += z; cnt++;
    }
    return [sx / cnt, sy / cnt, sz / cnt];
  };

  for (const bone of ["foot_l", "foot_r", "calf_l", "calf_r"]) {
    const cb = skinnedCentroid(base, "SuperHero_Male", bone, basePose.jointMats);
    const co = skinnedCentroid(ranger, "Male_Ranger_Feet_Boots", bone, retargeted);
    const xzErr = Math.hypot(cb[0] - co[0], cb[2] - co[2]);
    assert.ok(xzErr < 0.025, `Retargeted boot ${bone} XZ misalignment too large: ${(xzErr * 100).toFixed(2)}cm`);
  }

  const bodyPr = base.primitives.find((p) => p.nodeName === "SuperHero_Male");
  const isHidden = (res, boneName, lySample) => {
    const bj = base.skin.jointByName.get(boneName);
    const iv = res.hideIntervals.get(bj.index);
    return !!(iv && lySample >= iv[0] && lySample <= iv[1]);
  };

  // Padded Arming Gloves (short sleeves): distal forearm and hands must remain visible
  const paddedHandsMask = ql.computeBaseBodyMaskIntervals(base, bodyPr, [
    { zone: "Hands", outfitKey: "light", oModel: peasant, nodeNames: ["Male_Peasant_Arms"] },
  ]);
  assert.ok(!isHidden(paddedHandsMask, "lowerarm_l", 0.15), "Padded Hands must not hide distal lowerarm_l");
  assert.ok(!isHidden(paddedHandsMask, "lowerarm_r", 0.15), "Padded Hands must not hide distal lowerarm_r");
  assert.ok(!isHidden(paddedHandsMask, "hand_l", 0.04), "Padded Hands must not hide bare hand_l");

  // Padded Chausses & Mail Chausses: lower shins and feet must remain visible
  for (const [label, oModel, nodes] of [
    ["Padded Legs", peasant, ["Male_Peasant_Legs"]],
    ["Mail Legs", ranger, ["Male_Ranger_Legs", "Male_Ranger_Feet_KneePads"]],
  ]) {
    const legMask = ql.computeBaseBodyMaskIntervals(base, bodyPr, [
      { zone: "Legs", outfitKey: "test", oModel, nodeNames: nodes },
    ]);
    assert.ok(!isHidden(legMask, "calf_l", 0.25), `${label} must not hide lower calf_l shin`);
    assert.ok(!isHidden(legMask, "calf_r", 0.25), `${label} must not hide lower calf_r shin`);
    assert.ok(!isHidden(legMask, "foot_l", 0.05), `${label} must not hide foot_l`);
  }

  // Plate Torso with asymmetric single-shoulder pauldron: must not hide bare upperarm_l
  const plateTorsoMask = ql.computeBaseBodyMaskIntervals(base, bodyPr, [
    { zone: "Torso", outfitKey: "heavy", oModel: ranger, nodeNames: ["Male_Ranger_Body", "Male_Ranger_Body_Belts", "Male_Ranger_Acc_Pauldron"] },
  ]);
  assert.ok(!isHidden(plateTorsoMask, "upperarm_l", 0.10), "Asymmetric pauldron on Plate Torso must not hide upperarm_l");
});

test("asset-forge GLB embedded clips and tagged modular armour slots toggle cleanly", () => {
  const ql = require("../src/quaternius_loader.js");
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
    url: "/api/forge/creature/human_fighter.glb",
    nodes: [
      { idx: 0, name: "human_fighter", translation: [0, 0, 0], rotation: [0, 0, 0, 1], scale: [1, 1, 1], children: [1], parent: -1 },
      { idx: 1, name: "torso_0", translation: [0, 0.9, 0], rotation: [0, 0, 0, 1], scale: [1, 1, 1], children: [], parent: 0 },
    ],
    sceneRoots: [0],
    skin: {
      joints: [{ index: 0, nodeIdx: 1, name: "torso_0", ibm: ql.mat4Identity(), restPos: [0, 0.9, 0] }],
      jointByName: new Map(),
    },
    primitives: [
      { nodeName: "human_fighter", nodeKind: "root", layerTag: null, isSkinned: true, metalness: 0.0 },
      { nodeName: "armour_Head", nodeKind: "armour", layerTag: "Head", isSkinned: true, metalness: 0.2 },
      { nodeName: "armour_Torso", nodeKind: "armour", layerTag: "Torso", isSkinned: true, metalness: 0.2 },
      { nodeName: "armour_Cloak", nodeKind: "armour", layerTag: "Cloak", isSkinned: true, metalness: 0.0 },
    ],
    embeddedClips: new Map([
      ["Idle", { name: "Idle", duration: 1.0, tracks: new Map([["torso_0", { translation: { times: new Float32Array([0, 1]), values: new Float32Array([0, 0.9, 0, 0, 0.95, 0]) } }]]) }],
      ["Attack", { name: "Attack", duration: 0.9, tracks: new Map([["torso_0", { translation: { times: new Float32Array([0, 0.9]), values: new Float32Array([0, 0.9, 0, 0, 0.85, 0.25]) } }]]) }],
      ["Hit", { name: "Hit", duration: 0.6, tracks: new Map() }],
      ["Death", { name: "Death", duration: 0.8, tracks: new Map() }],
    ]),
    minY: 0,
    maxY: 1.7,
    height: 1.7,
    pelvisHeight: 0.9,
  };
  mgr.models.set(mockModel.url, mockModel);

  // Naked player -> only Base body primitive draws
  const nakedDraws = mgr.buildActorDraws(
    { is_player: true, facing: [0, 1], visual_armour: [], visual_cloak: null },
    ql.mat4Identity(),
    1.0,
    { animType: "idle", timeSec: 0.5 }
  );
  assert.strictEqual(nakedDraws.length, 1, "Naked actor should draw only base body mesh");

  // Equipped Head + Cloak -> Base + Head + Cloak draw (Torso stays hidden)
  const partialDraws = mgr.buildActorDraws(
    {
      is_player: true,
      facing: [0, 1],
      visual_armour: [{ zone: "Head", color_rgb: [180, 185, 195], metalness: 0.7 }],
      visual_cloak: { color_rgb: [60, 95, 130], metalness: 0.0 },
    },
    ql.mat4Identity(),
    1.0,
    { animType: "attack", animProgress: 0.5 }
  );
  const tagsDrawn = partialDraws.map((d) => d.prim.layerTag);
  assert.deepStrictEqual(tagsDrawn, [null, "Head", "Cloak"], "Only equipped armour slots should render");

  // Embedded Attack translation track should displace torso_0 forward in Z
  const atkPose = mgr.evaluatePose(mockModel, "Attack", 0.9, false);
  const torsoMat = atkPose.nodeWorldMats.get("torso_0");
  assert.ok(Math.abs(torsoMat[14] - 0.25) < 1e-4, `Embedded translation track not applied: z=${torsoMat[14]}`);
});

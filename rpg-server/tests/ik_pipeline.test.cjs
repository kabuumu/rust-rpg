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

test("every weapon declares an attack_style and its item model a tip_anchor", () => {
  const styles = new Set(["slash_1h", "thrust_1h", "bludgeon_1h", "slash_2h", "thrust_2h", "bludgeon_2h", "bow_2h"]);
  for (const weapon of weaponDefs) {
    assert.ok(styles.has(weapon.style), `${weapon.id} attack_style ${weapon.style}`);
    assert.ok(Array.isArray(itemModels[weapon.model].tip_anchor), `${weapon.model} tip_anchor`);
  }
  for (const style of styles) presetWeapon(style);
});

test("F3 impact points every melee weapon forward along the facing axis", () => {
  const baker = makeBaker();
  const thresholds = { slash_1h: 0.35, bludgeon_1h: 0.35, slash_2h: 0.35, bludgeon_2h: 0.35, thrust_1h: 0.70, thrust_2h: 0.70 };
  for (const id of ["human", "goblin", "ogre", "spider_centaur"]) {
    const model = loadModel(id);
    for (const [style, minimum] of Object.entries(thresholds)) {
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
  for (const style of ["slash_1h", "thrust_1h", "bludgeon_1h", "slash_2h", "thrust_2h", "bludgeon_2h"]) {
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
  for (const style of ["slash_1h", "thrust_1h", "bludgeon_1h", "slash_2h", "thrust_2h", "bludgeon_2h", "bow_2h"]) {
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
    for (const style of ["slash_1h", "thrust_1h", "bludgeon_1h", "slash_2h", "thrust_2h", "bludgeon_2h"]) {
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
    for (const style of ["slash_2h", "thrust_2h", "bludgeon_2h", "bow_2h"]) {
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

(() => {
  "use strict";

  const DEG2RAD = Math.PI / 180;
  const MAX_JOINTS = 72;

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

  function mat4Translate(m, x, y, z) {
    const t = mat4Identity();
    t[12] = x; t[13] = y; t[14] = z;
    return mat4Mul(m, t);
  }

  function mat4Scale(m, sx, sy, sz) {
    const s = mat4Identity();
    s[0] = sx; s[5] = sy; s[10] = sz;
    return mat4Mul(m, s);
  }

  function mat4RotateX(m, rad) {
    const c = Math.cos(rad), s = Math.sin(rad);
    const r = new Float32Array([1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 0, 1]);
    return mat4Mul(m, r);
  }

  function mat4RotateY(m, rad) {
    const c = Math.cos(rad), s = Math.sin(rad);
    const r = new Float32Array([c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, 0, 0, 0, 1]);
    return mat4Mul(m, r);
  }

  function mat4RotateZ(m, rad) {
    const c = Math.cos(rad), s = Math.sin(rad);
    const r = new Float32Array([c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
    return mat4Mul(m, r);
  }

  function applyLocalTRS(parentMat, offset, rotDeg, scale) {
    let m = parentMat;
    if (offset && (offset[0] || offset[1] || offset[2])) {
      m = mat4Translate(m, offset[0] || 0, offset[1] || 0, offset[2] || 0);
    }
    if (rotDeg) {
      if (rotDeg[1]) m = mat4RotateY(m, rotDeg[1] * DEG2RAD);
      if (rotDeg[0]) m = mat4RotateX(m, rotDeg[0] * DEG2RAD);
      if (rotDeg[2]) m = mat4RotateZ(m, rotDeg[2] * DEG2RAD);
    }
    if (scale && (scale[0] !== 1 || scale[1] !== 1 || scale[2] !== 1)) {
      m = mat4Scale(m, scale[0] ?? 1, scale[1] ?? 1, scale[2] ?? 1);
    }
    return m;
  }

  function mat4FromTRS(t, q, s) {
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

  function quatSlerp(a, b, t) {
    let ax = a[0], ay = a[1], az = a[2], aw = a[3];
    let bx = b[0], by = b[1], bz = b[2], bw = b[3];
    let dot = ax * bx + ay * by + az * bz + aw * bw;
    if (dot < 0) {
      dot = -dot;
      bx = -bx; by = -by; bz = -bz; bw = -bw;
    }
    if (dot > 0.9995) {
      const rx = ax + t * (bx - ax);
      const ry = ay + t * (by - ay);
      const rz = az + t * (bz - az);
      const rw = aw + t * (bw - aw);
      const inv = 1 / (Math.hypot(rx, ry, rz, rw) || 1);
      return [rx * inv, ry * inv, rz * inv, rw * inv];
    }
    const theta0 = Math.acos(Math.min(1, Math.max(-1, dot)));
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

  function vec3Lerp(a, b, t) {
    return [
      a[0] + (b[0] - a[0]) * t,
      a[1] + (b[1] - a[1]) * t,
      a[2] + (b[2] - a[2]) * t,
    ];
  }

  function facingToYaw(facing) {
    if (!facing) return 0;
    const fx = facing[0] || 0;
    const fy = facing[1] || 0;
    if (fx === 0 && fy === 0) return 0;
    return Math.atan2(fx, fy);
  }

  function resolveUrl(baseUrl, rel) {
    if (!rel) return null;
    if (rel.startsWith("data:") || rel.startsWith("http://") || rel.startsWith("https://") || rel.startsWith("/")) {
      return rel;
    }
    const idx = baseUrl.lastIndexOf("/");
    const dir = idx >= 0 ? baseUrl.slice(0, idx + 1) : "/";
    return dir + encodeURI(decodeURIComponent(rel));
  }

  const COMPONENT_BYTES = { 5120: 1, 5121: 1, 5122: 2, 5123: 2, 5125: 4, 5126: 4 };
  const TYPE_COUNTS = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT2: 4, MAT3: 9, MAT4: 16 };

  function readAccessor(gltf, buffers, accIdx) {
    const acc = gltf.accessors[accIdx];
    const bv = gltf.bufferViews[acc.bufferView];
    const buf = buffers[bv.buffer || 0];
    const numComp = TYPE_COUNTS[acc.type] || 1;
    const compSize = COMPONENT_BYTES[acc.componentType] || 4;
    const baseOffset = (bv.byteOffset || 0) + (acc.byteOffset || 0);
    const stride = bv.byteStride && bv.byteStride > 0 ? bv.byteStride : numComp * compSize;
    const count = acc.count;
    const view = new DataView(buf);

    let out;
    if (acc.componentType === 5126) {
      out = new Float32Array(count * numComp);
    } else if (acc.componentType === 5123) {
      out = new Uint16Array(count * numComp);
    } else if (acc.componentType === 5125) {
      out = new Uint32Array(count * numComp);
    } else if (acc.componentType === 5121) {
      out = new Uint8Array(count * numComp);
    } else if (acc.componentType === 5122) {
      out = new Int16Array(count * numComp);
    } else {
      out = new Int8Array(count * numComp);
    }

    for (let i = 0; i < count; i++) {
      const off = baseOffset + i * stride;
      for (let k = 0; k < numComp; k++) {
        const p = off + k * compSize;
        let v = 0;
        if (acc.componentType === 5126) v = view.getFloat32(p, true);
        else if (acc.componentType === 5123) v = view.getUint16(p, true);
        else if (acc.componentType === 5125) v = view.getUint32(p, true);
        else if (acc.componentType === 5121) v = view.getUint8(p);
        else if (acc.componentType === 5122) v = view.getInt16(p, true);
        else v = view.getInt8(p);
        out[i * numComp + k] = v;
      }
    }
    return out;
  }

  function toFloat32Joints(arr) {
    const out = new Float32Array(arr.length);
    for (let i = 0; i < arr.length; i++) out[i] = arr[i];
    return out;
  }

  async function fetchGltfOrGlb(url) {
    const res = await fetch(url);
    if (!res.ok) throw new Error(`Failed to fetch ${url}: ${res.status}`);
    if (url.toLowerCase().endsWith(".glb")) {
      const ab = await res.arrayBuffer();
      const dv = new DataView(ab);
      if (dv.getUint32(0, true) !== 0x46546c67) {
        throw new Error(`Invalid GLB magic in ${url}`);
      }
      const totalLen = dv.getUint32(8, true);
      let offset = 12;
      let gltf = null;
      let binBuf = null;
      while (offset < totalLen) {
        const chunkLen = dv.getUint32(offset, true);
        const chunkType = dv.getUint32(offset + 4, true);
        const chunkStart = offset + 8;
        if (chunkType === 0x4e4f534a) {
          const text = new TextDecoder().decode(new Uint8Array(ab, chunkStart, chunkLen));
          gltf = JSON.parse(text);
        } else if (chunkType === 0x004e4942) {
          binBuf = ab.slice(chunkStart, chunkStart + chunkLen);
        }
        offset = chunkStart + chunkLen;
      }
      return { gltf, buffers: binBuf ? [binBuf] : [], baseUrl: url };
    }
    const gltf = await res.json();
    const buffers = await Promise.all(
      (gltf.buffers || []).map(async (b) => {
        const bufUrl = resolveUrl(url, b.uri);
        const r = await fetch(bufUrl);
        if (!r.ok) throw new Error(`Failed to fetch buffer ${bufUrl}: ${r.status}`);
        return r.arrayBuffer();
      })
    );
    return { gltf, buffers, baseUrl: url };
  }

  async function decodeImageFromGltf(gltf, buffers, baseUrl, imgIdx) {
    const imgDef = gltf.images && gltf.images[imgIdx];
    if (!imgDef) return null;
    if (imgDef.bufferView !== undefined) {
      const bv = gltf.bufferViews[imgDef.bufferView];
      const buf = buffers[bv.buffer || 0];
      const slice = new Uint8Array(buf, bv.byteOffset || 0, bv.byteLength);
      const blob = new Blob([slice], { type: imgDef.mimeType || "image/png" });
      return createImageBitmap(blob);
    }
    if (imgDef.uri) {
      const imgUrl = resolveUrl(baseUrl, imgDef.uri);
      const res = await fetch(imgUrl);
      if (!res.ok) throw new Error(`Failed to fetch image ${imgUrl}: ${res.status}`);
      const blob = await res.blob();
      return createImageBitmap(blob);
    }
    return null;
  }

  function createTexture(gl, bitmap) {
    if (!gl || !bitmap) return null;
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, bitmap);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT);
    return tex;
  }

  async function loadModel(gl, url) {
    const { gltf, buffers, baseUrl } = await fetchGltfOrGlb(url);

    // Load baseColor textures referenced by materials
    const imgCache = new Map();
    const matTextures = new Map();
    const materials = gltf.materials || [];
    for (let mi = 0; mi < materials.length; mi++) {
      const mat = materials[mi];
      const texInfo = mat.pbrMetallicRoughness && mat.pbrMetallicRoughness.baseColorTexture;
      if (texInfo && gltf.textures && gltf.textures[texInfo.index]) {
        const imgIdx = gltf.textures[texInfo.index].source;
        if (imgIdx !== undefined) {
          if (!imgCache.has(imgIdx)) {
            const bmp = await decodeImageFromGltf(gltf, buffers, baseUrl, imgIdx);
            imgCache.set(imgIdx, createTexture(gl, bmp));
          }
          matTextures.set(mi, imgCache.get(imgIdx));
        }
      }
    }

    // Build node hierarchy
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
      extras: n.extras || null,
    }));
    const nodeByName = new Map();
    for (const n of nodes) {
      nodeByName.set(n.name, n);
      for (const c of n.children) {
        if (nodes[c]) nodes[c].parent = n.idx;
      }
    }

    // Compute rest world matrices
    const restWorld = new Array(nodes.length);
    const visitRest = (idx, parentMat) => {
      const n = nodes[idx];
      const local = mat4FromTRS(n.translation, n.rotation, n.scale);
      const world = mat4Mul(parentMat, local);
      restWorld[idx] = world;
      for (const c of n.children) visitRest(c, world);
    };
    const sceneRoots = (gltf.scenes && gltf.scenes[gltf.scene || 0]?.nodes) || [];
    for (const r of sceneRoots) visitRest(r, mat4Identity());

    // Skin setup
    let skin = null;
    if (gltf.skins && gltf.skins[0]) {
      const sDef = gltf.skins[0];
      const ibmData = sDef.inverseBindMatrices !== undefined
        ? readAccessor(gltf, buffers, sDef.inverseBindMatrices)
        : null;
      const jointNodeSet = new Set(sDef.joints);
      const joints = sDef.joints.map((nodeIdx, ji) => {
        const ibm = ibmData ? ibmData.subarray(ji * 16, ji * 16 + 16) : mat4Identity();
        const rw = restWorld[nodeIdx] || mat4Identity();
        const n = nodes[nodeIdx];
        let pIdx = n ? n.parent : -1;
        while (pIdx >= 0 && !jointNodeSet.has(pIdx)) {
          pIdx = nodes[pIdx] ? nodes[pIdx].parent : -1;
        }
        const parentJointName = pIdx >= 0 && nodes[pIdx] ? nodes[pIdx].name : null;
        const childJointNames = [];
        if (n) {
          for (const cIdx of n.children) {
            if (jointNodeSet.has(cIdx) && nodes[cIdx]) {
              childJointNames.push(nodes[cIdx].name);
            }
          }
        }
        return {
          index: ji,
          nodeIdx,
          name: n ? n.name : `joint_${ji}`,
          ibm: new Float32Array(ibm),
          restPos: [rw[12], rw[13], rw[14]],
          parentJointName,
          childJointNames,
        };
      });
      const jointByName = new Map(joints.map((j) => [j.name, j]));
      skin = { joints, jointByName };
    }

    // Build GPU primitives and bounding box
    let minX = Infinity, minY = Infinity, minZ = Infinity;
    let maxX = -Infinity, maxY = -Infinity, maxZ = -Infinity;
    const primitives = [];

    for (const n of nodes) {
      if (n.mesh === undefined) continue;
      const meshDef = gltf.meshes[n.mesh];
      if (!meshDef) continue;
      const nodeRest = restWorld[n.idx] || mat4Identity();
      const isSkinned = n.skin !== undefined && skin !== null;

      for (const pr of (meshDef.primitives || [])) {
        const attrs = pr.attributes || {};
        if (attrs.POSITION === undefined) continue;
        const pos = readAccessor(gltf, buffers, attrs.POSITION);
        const vertCount = pos.length / 3;
        const norm = attrs.NORMAL !== undefined
          ? readAccessor(gltf, buffers, attrs.NORMAL)
          : new Float32Array(vertCount * 3);
        const uv = attrs.TEXCOORD_0 !== undefined
          ? readAccessor(gltf, buffers, attrs.TEXCOORD_0)
          : new Float32Array(vertCount * 2);
        const joints = attrs.JOINTS_0 !== undefined
          ? toFloat32Joints(readAccessor(gltf, buffers, attrs.JOINTS_0))
          : new Float32Array(vertCount * 4);
        const weights = attrs.WEIGHTS_0 !== undefined
          ? readAccessor(gltf, buffers, attrs.WEIGHTS_0)
          : new Float32Array(vertCount * 4);
        let colors;
        if (attrs.COLOR_0 !== undefined) {
          const rawC = readAccessor(gltf, buffers, attrs.COLOR_0);
          const accC = gltf.accessors[attrs.COLOR_0];
          const compCount = TYPE_COUNTS[accC.type] || 4;
          const normDiv = accC.componentType === 5121 ? 255.0 : (accC.componentType === 5123 ? 65535.0 : 1.0);
          if (compCount === 4 && normDiv === 1.0 && rawC instanceof Float32Array) {
            colors = rawC;
          } else {
            colors = new Float32Array(vertCount * 4);
            for (let i = 0; i < vertCount; i++) {
              colors[i * 4] = (rawC[i * compCount] ?? 1.0) / normDiv;
              colors[i * 4 + 1] = (rawC[i * compCount + 1] ?? 1.0) / normDiv;
              colors[i * 4 + 2] = (rawC[i * compCount + 2] ?? 1.0) / normDiv;
              colors[i * 4 + 3] = compCount >= 4 ? (rawC[i * compCount + 3] ?? 1.0) / normDiv : 1.0;
            }
          }
        } else {
          colors = new Float32Array(vertCount * 4);
          colors.fill(1.0);
        }

        for (let i = 0; i < pos.length; i += 3) {
          const lx = pos[i], ly = pos[i + 1], lz = pos[i + 2];
          const wx = nodeRest[0] * lx + nodeRest[4] * ly + nodeRest[8] * lz + nodeRest[12];
          const wy = nodeRest[1] * lx + nodeRest[5] * ly + nodeRest[9] * lz + nodeRest[13];
          const wz = nodeRest[2] * lx + nodeRest[6] * ly + nodeRest[10] * lz + nodeRest[14];
          if (wx < minX) minX = wx;
          if (wx > maxX) maxX = wx;
          if (wy < minY) minY = wy;
          if (wy > maxY) maxY = wy;
          if (wz < minZ) minZ = wz;
          if (wz > maxZ) maxZ = wz;
        }

        const indices = pr.indices !== undefined
          ? readAccessor(gltf, buffers, pr.indices)
          : null;

        const vao = gl.createVertexArray();
        gl.bindVertexArray(vao);

        const bindAttr = (loc, data, size) => {
          const buf = gl.createBuffer();
          gl.bindBuffer(gl.ARRAY_BUFFER, buf);
          gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
          gl.enableVertexAttribArray(loc);
          gl.vertexAttribPointer(loc, size, gl.FLOAT, false, 0, 0);
        };
        bindAttr(0, pos, 3);
        bindAttr(1, norm, 3);
        bindAttr(2, uv, 2);
        bindAttr(3, joints, 4);
        bindAttr(4, weights, 4);
        bindAttr(5, colors, 4);

        let ibo = null;
        let indexType = gl.UNSIGNED_SHORT;
        let drawCount = vertCount;
        if (indices) {
          ibo = gl.createBuffer();
          gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ibo);
          gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);
          indexType = indices instanceof Uint32Array ? gl.UNSIGNED_INT : gl.UNSIGNED_SHORT;
          drawCount = indices.length;
        }
        gl.bindVertexArray(null);

        const matIdx = pr.material;
        const matDef = matIdx !== undefined ? materials[matIdx] : null;
        const pbr = (matDef && matDef.pbrMetallicRoughness) || {};
        const baseColorFactor = pbr.baseColorFactor || [1, 1, 1, 1];
        const metalness = pbr.metallicFactor !== undefined ? pbr.metallicFactor : 0.0;
        const tex = matIdx !== undefined ? (matTextures.get(matIdx) || null) : null;

        primitives.push({
          nodeName: n.name,
          nodeKind: (n.extras && n.extras.kind) || null,
          layerTag: (n.extras && n.extras.layer_tag) || null,
          materialName: (matDef && matDef.name) || null,
          vao,
          ibo,
          indexType,
          drawCount,
          hasIndices: !!indices,
          isSkinned,
          nodeRest,
          tex,
          baseColorFactor,
          metalness,
          pos, // kept for tight rigid icon bounds computation
          indicesData: indices,
          jointsData: joints,
          weightsData: weights,
          maskedIboCache: new Map(),
        });
      }
    }

    if (!Number.isFinite(minY)) {
      minX = -0.5; maxX = 0.5; minY = 0; maxY = 1.7; minZ = -0.5; maxZ = 0.5;
    }

    const pelvisNode = nodeByName.get("pelvis");
    const pelvisHeight = pelvisNode ? Math.max(0.1, pelvisNode.translation[2] || pelvisNode.translation[1] || 0.9) : 0.9;
    const embeddedClips = extractEmbeddedClips(gltf, buffers, nodes);

    return {
      url,
      nodes,
      nodeByName,
      sceneRoots,
      skin,
      primitives,
      embeddedClips,
      minY,
      maxY,
      height: Math.max(0.1, maxY - minY),
      pelvisHeight,
    };
  }

  function extractEmbeddedClips(gltf, buffers, nodes) {
    const clips = new Map();
    for (const anim of (gltf.animations || [])) {
      const tracks = new Map();
      let duration = 0.05;
      for (const ch of (anim.channels || [])) {
        const node = nodes[ch.target.node];
        if (!node || !node.name) continue;
        const path = ch.target.path;
        if (path !== "rotation" && path !== "translation") continue;
        const samp = anim.samplers[ch.sampler];
        const times = readAccessor(gltf, buffers, samp.input);
        const values = readAccessor(gltf, buffers, samp.output);
        if (times.length > 0) {
          duration = Math.max(duration, times[times.length - 1]);
        }
        let entry = tracks.get(node.name);
        if (!entry) {
          entry = {};
          tracks.set(node.name, entry);
        }
        entry[path] = { times, values };
      }
      clips.set(anim.name, { name: anim.name, duration, tracks });
    }
    return clips;
  }

  async function loadAnimations(url) {
    const { gltf, buffers } = await fetchGltfOrGlb(url);
    const nodes = gltf.nodes || [];
    const pelvisNode = nodes.find((n) => n.name === "pelvis");
    const restPelvisT = pelvisNode && pelvisNode.translation ? [...pelvisNode.translation] : [0, 0, 0.9];
    const animPelvisH = Math.max(0.1, restPelvisT[2] || restPelvisT[1] || 0.9);

    const clips = new Map();
    for (const anim of (gltf.animations || [])) {
      const tracks = new Map();
      let duration = 0.1;
      for (const ch of (anim.channels || [])) {
        const node = nodes[ch.target.node];
        if (!node || !node.name) continue;
        const path = ch.target.path;
        if (path !== "rotation" && path !== "translation") continue;
        const samp = anim.samplers[ch.sampler];
        const times = readAccessor(gltf, buffers, samp.input);
        const values = readAccessor(gltf, buffers, samp.output);
        if (times.length > 0) {
          duration = Math.max(duration, times[times.length - 1]);
        }
        let entry = tracks.get(node.name);
        if (!entry) {
          entry = {};
          tracks.set(node.name, entry);
        }
        entry[path] = { times, values };
      }
      clips.set(anim.name, { name: anim.name, duration, tracks });
    }
    return { clips, restPelvisT, animPelvisH };
  }

  function sampleTrack(track, t, stride, isQuat) {
    const times = track.times;
    const vals = track.values;
    const n = times.length;
    if (n === 0) return null;
    if (n === 1 || t <= times[0]) {
      return isQuat ? [vals[0], vals[1], vals[2], vals[3]] : [vals[0], vals[1], vals[2]];
    }
    if (t >= times[n - 1]) {
      const o = (n - 1) * stride;
      return isQuat ? [vals[o], vals[o + 1], vals[o + 2], vals[o + 3]] : [vals[o], vals[o + 1], vals[o + 2]];
    }
    let lo = 0, hi = n - 1;
    while (hi - lo > 1) {
      const mid = (lo + hi) >> 1;
      if (times[mid] <= t) lo = mid;
      else hi = mid;
    }
    const dt = times[hi] - times[lo];
    const alpha = dt > 1e-6 ? (t - times[lo]) / dt : 0;
    const o0 = lo * stride;
    const o1 = hi * stride;
    if (isQuat) {
      return quatSlerp(
        [vals[o0], vals[o0 + 1], vals[o0 + 2], vals[o0 + 3]],
        [vals[o1], vals[o1 + 1], vals[o1 + 2], vals[o1 + 3]],
        alpha
      );
    }
    return vec3Lerp(
      [vals[o0], vals[o0 + 1], vals[o0 + 2]],
      [vals[o1], vals[o1 + 1], vals[o1 + 2]],
      alpha
    );
  }

  const FINGER_BONE_RE = /^(thumb|index|middle|ring|pinky)_/;
  const ZONE_ALLOWED_BONES = {
    Torso: new Set(["pelvis", "spine_01", "spine_02", "spine_03", "clavicle_l", "clavicle_r", "upperarm_l", "upperarm_r"]),
    Hands: new Set(["upperarm_l", "upperarm_r", "lowerarm_l", "lowerarm_r", "hand_l", "hand_r"]),
    Legs: new Set(["pelvis", "thigh_l", "thigh_r", "calf_l", "calf_r"]),
    Feet: new Set(["calf_l", "calf_r", "foot_l", "foot_r", "ball_l", "ball_r", "ball_leaf_l", "ball_leaf_r"]),
  };

  function getDominantJoint(jointsData, weightsData, vi) {
    const o = vi * 4;
    let maxW = -1;
    let domJ = 0;
    for (let k = 0; k < 4; k++) {
      if (weightsData[o + k] > maxW) {
        maxW = weightsData[o + k];
        domJ = jointsData[o + k] | 0;
      }
    }
    return domJ;
  }

  function ensureBaseVertMeta(baseModel, pr) {
    if (pr.baseVertMeta) return pr.baseVertMeta;
    const pos = pr.pos;
    const jData = pr.jointsData;
    const wData = pr.weightsData;
    const vertCount = pos.length / 3;
    const domJoints = new Uint16Array(vertCount);
    const localY = new Float32Array(vertCount);
    const boneSpans = new Map();
    const joints = baseModel.skin ? baseModel.skin.joints : [];
    for (let v = 0; v < vertCount; v++) {
      const dj = getDominantJoint(jData, wData, v);
      domJoints[v] = dj;
      const j = joints[dj];
      if (!j) continue;
      const m = j.ibm;
      const vx = pos[v * 3], vy = pos[v * 3 + 1], vz = pos[v * 3 + 2];
      const ly = m[1] * vx + m[5] * vy + m[9] * vz + m[13];
      localY[v] = ly;
      let span = boneSpans.get(j.name);
      if (!span) {
        span = { minY: ly, maxY: ly };
        boneSpans.set(j.name, span);
      } else {
        if (ly < span.minY) span.minY = ly;
        if (ly > span.maxY) span.maxY = ly;
      }
    }
    pr.baseVertMeta = { domJoints, localY, boneSpans };
    return pr.baseVertMeta;
  }

  function isBoneAllowedInZone(zone, boneName) {
    if (boneName === "Head" || boneName === "neck_01") return false;
    if (zone === "Hands" && FINGER_BONE_RE.test(boneName)) return true;
    const set = ZONE_ALLOWED_BONES[zone];
    return set ? set.has(boneName) : false;
  }

  function popcount8(mask) {
    let c = 0;
    for (let k = 0; k < 8; k++) if (mask & (1 << k)) c++;
    return c;
  }

  function computeBaseBodyMaskIntervals(baseModel, pr, equippedPieces) {
    if (!baseModel.skin || !equippedPieces || equippedPieces.length === 0) return null;
    const coveredBones = new Map();

    for (const piece of equippedPieces) {
      if (!ZONE_ALLOWED_BONES[piece.zone]) continue;
      const oModel = piece.oModel;
      if (!oModel || !oModel.skin) continue;
      const wanted = new Set(piece.nodeNames || []);
      const pieceCov = new Map();

      for (const oPr of oModel.primitives) {
        if (!wanted.has(oPr.nodeName) || !oPr.pos || !oPr.jointsData || !oPr.weightsData) continue;
        const vertCount = oPr.pos.length / 3;
        for (let v = 0; v < vertCount; v++) {
          const domJ = getDominantJoint(oPr.jointsData, oPr.weightsData, v);
          const oj = oModel.skin.joints[domJ];
          if (!oj || !isBoneAllowedInZone(piece.zone, oj.name)) continue;
          const bj = baseModel.skin.jointByName.get(oj.name);
          if (!bj) continue;

          const sx = oPr.pos[v * 3] + (bj.restPos[0] - oj.restPos[0]);
          const sy = oPr.pos[v * 3 + 1] + (bj.restPos[1] - oj.restPos[1]);
          const sz = oPr.pos[v * 3 + 2] + (bj.restPos[2] - oj.restPos[2]);
          const bm = bj.ibm;
          const lx = bm[0] * sx + bm[4] * sy + bm[8] * sz + bm[12];
          const ly = bm[1] * sx + bm[5] * sy + bm[9] * sz + bm[13];
          const lz = bm[2] * sx + bm[6] * sy + bm[10] * sz + bm[14];

          let entry = pieceCov.get(oj.name);
          if (!entry) {
            entry = { minY: ly, maxY: ly, count: 0, octants: 0 };
            pieceCov.set(oj.name, entry);
          }
          if (ly < entry.minY) entry.minY = ly;
          if (ly > entry.maxY) entry.maxY = ly;
          entry.count++;
          const ang = Math.atan2(lx, lz);
          const oct = Math.floor(((ang + Math.PI) / (2 * Math.PI)) * 8) & 7;
          entry.octants |= (1 << oct);
        }
      }

      const qualifies = (e) => e && e.count >= 12 && popcount8(e.octants) >= 6;
      const skipTorsoArms = piece.zone === "Torso"
        && !(qualifies(pieceCov.get("upperarm_l")) && qualifies(pieceCov.get("upperarm_r")));

      for (const [bName, e] of pieceCov.entries()) {
        if (!qualifies(e)) continue;
        if (skipTorsoArms && (bName === "upperarm_l" || bName === "upperarm_r")) continue;
        const prev = coveredBones.get(bName);
        if (!prev) {
          coveredBones.set(bName, { minY: e.minY, maxY: e.maxY });
        } else {
          if (e.minY < prev.minY) prev.minY = e.minY;
          if (e.maxY > prev.maxY) prev.maxY = e.maxY;
        }
      }
    }

    if (coveredBones.size === 0) return null;
    const meta = ensureBaseVertMeta(baseModel, pr);
    const hideIntervals = new Map();
    const margin = 0.015;
    const endEps = 0.035;

    for (const [bName, cov] of coveredBones.entries()) {
      const bj = baseModel.skin.jointByName.get(bName);
      const bs = meta.boneSpans.get(bName);
      if (!bj || !bs) continue;
      const lo = (cov.minY <= bs.minY + endEps || (bj.parentJointName && coveredBones.has(bj.parentJointName)))
        ? -Infinity
        : cov.minY + margin;
      const hi = (cov.maxY >= bs.maxY - endEps || bj.childJointNames.some((c) => coveredBones.has(c)))
        ? Infinity
        : cov.maxY - margin;
      if (lo < hi) {
        hideIntervals.set(bj.index, [lo, hi]);
      }
    }
    return { meta, hideIntervals };
  }

  class QuaterniusAssetManager {
    constructor() {
      this.manifest = null;
      this.animBank = null;
      this.models = new Map();
      this.ready = false;
      this.loadingPromise = null;
    }

    isReady() {
      return this.ready;
    }

    isPlayerModel(modelId) {
      return !!(this.manifest && this.manifest.player && this.manifest.player.model_id === modelId);
    }

    async preload(gl) {
      this.gl = gl;
      if (this.ready) return;
      if (this.loadingPromise) return this.loadingPromise;
      this.loadingPromise = (async () => {
        try {
          const manifestUrl = (typeof window !== "undefined" && window.ASSET_MANIFEST_URL)
            ? window.ASSET_MANIFEST_URL
            : "/assets/quaternius/quaternius_manifest.json";
          const mRes = await fetch(manifestUrl);
          if (!mRes.ok) throw new Error(`Manifest fetch failed: ${mRes.status}`);
          this.manifest = await mRes.json();

          const modelUrls = new Set();
          if (this.manifest.player) {
            if (this.manifest.player.url) modelUrls.add(this.manifest.player.url);
            if (this.manifest.player.base_body_url) modelUrls.add(this.manifest.player.base_body_url);
            for (const u of Object.values(this.manifest.player.outfit_urls || {})) {
              if (u) modelUrls.add(u);
            }
          }
          if (this.manifest.default_enemy && this.manifest.default_enemy.url) modelUrls.add(this.manifest.default_enemy.url);
          for (const e of Object.values(this.manifest.enemies_by_role || {})) {
            if (e && e.url) modelUrls.add(e.url);
          }
          for (const e of Object.values(this.manifest.enemies_by_model_id || {})) {
            if (e && e.url) modelUrls.add(e.url);
          }
          for (const w of Object.values(this.manifest.weapons_by_silhouette || {})) {
            if (w && w.url) modelUrls.add(w.url);
          }

          const [animBank, ...loaded] = await Promise.all([
            this.manifest.animations ? loadAnimations(this.manifest.animations) : Promise.resolve(null),
            ...[...modelUrls].map((u) => loadModel(gl, u).then((m) => [u, m])),
          ]);
          this.animBank = animBank;
          for (const [u, m] of loaded) {
            this.models.set(u, m);
          }
          this.ready = true;
        } catch (err) {
          this.loadingPromise = null;
          console.error("Quaternius preload error:", err);
        }
      })();
      return this.loadingPromise;
    }

    async preloadStaticUrls(gl, urls) {
      if (!gl) return;
      this.gl = gl;
      const missing = [];
      for (const u of (urls || [])) {
        if (u && !this.models.has(u)) missing.push(u);
      }
      const unique = [...new Set(missing)];
      if (unique.length === 0) return;
      const loaded = await Promise.all(
        unique.map((u) => loadModel(gl, u).then((m) => [u, m]))
      );
      for (const [u, m] of loaded) {
        this.models.set(u, m);
      }
    }

    buildStaticMeshDraws(placement, visState = 1.0, opts = {}) {
      const model = this.models.get(placement.url);
      if (!model) return [];
      const sc = placement.scale || [1, 1, 1];
      const sx = sc[0] ?? 1;
      const sy = (sc[1] ?? 1) * (opts.scaleYMult ?? 1);
      const sz = sc[2] ?? 1;
      let py = placement.y || 0;
      if (placement.ground_to_y !== null && placement.ground_to_y !== undefined) {
        py = placement.ground_to_y - model.minY * sy;
      }
      let baseMat = mat4Translate(mat4Identity(), placement.x || 0, py, placement.z || 0);
      const rotDeg = (placement.rot_y_deg || 0) + (opts.extraRotYDeg || 0);
      if (rotDeg) {
        baseMat = mat4RotateY(baseMat, rotDeg * DEG2RAD);
      }
      if (sx !== 1 || sy !== 1 || sz !== 1) {
        baseMat = mat4Scale(baseMat, sx, sy, sz);
      }
      const surfClass = placement.surf_class ?? 0.0;
      const canOcclude = !!(opts.allowOcclusion && (model.height * sy) >= 1.25);
      return model.primitives.map((pr) => ({
        prim: pr,
        modelMat: mat4Mul(baseMat, pr.nodeRest),
        useSkinning: false,
        jointMats: null,
        tint: [1, 1, 1],
        recolorStrength: 0.0,
        normalOffset: 0.0,
        metalness: pr.metalness ?? 0.0,
        visState,
        surfClass,
        occlusionEnabled: canOcclude,
      }));
    }

    getMaskedIbo(baseModel, pr, equippedPieces) {
      if (!this.gl || !pr.hasIndices || !pr.indicesData || !baseModel.skin) return null;
      if (pr.nodeName === "Eyes" || pr.nodeName === "Eyebrows") return null;
      if (!equippedPieces || equippedPieces.length === 0) return null;

      const cacheKey = equippedPieces
        .map((p) => `${p.zone}:${p.outfitKey}:${(p.nodeNames || []).join(",")}`)
        .sort()
        .join("|");
      if (!cacheKey) return null;
      if (pr.maskedIboCache.has(cacheKey)) return pr.maskedIboCache.get(cacheKey);

      const res = computeBaseBodyMaskIntervals(baseModel, pr, equippedPieces);
      if (!res || res.hideIntervals.size === 0) {
        pr.maskedIboCache.set(cacheKey, null);
        return null;
      }

      const { meta, hideIntervals } = res;
      const idx = pr.indicesData;
      const kept = [];
      const isVertHidden = (vi) => {
        const iv = hideIntervals.get(meta.domJoints[vi]);
        if (!iv) return false;
        const ly = meta.localY[vi];
        return ly >= iv[0] && ly <= iv[1];
      };

      for (let i = 0; i < idx.length; i += 3) {
        const a = idx[i], b = idx[i + 1], c = idx[i + 2];
        if (isVertHidden(a) && isVertHidden(b) && isVertHidden(c)) continue;
        kept.push(a, b, c);
      }

      const typed = idx instanceof Uint32Array ? new Uint32Array(kept) : new Uint16Array(kept);
      const ibo = this.gl.createBuffer();
      // Unbind any active VAO so ELEMENT_ARRAY_BUFFER binding does not mutate an unrelated VAO.
      if (this.gl.bindVertexArray) this.gl.bindVertexArray(null);
      this.gl.bindBuffer(this.gl.ELEMENT_ARRAY_BUFFER, ibo);
      this.gl.bufferData(this.gl.ELEMENT_ARRAY_BUFFER, typed, this.gl.STATIC_DRAW);
      this.gl.bindBuffer(this.gl.ELEMENT_ARRAY_BUFFER, null);
      const entry = { ibo, drawCount: typed.length };
      pr.maskedIboCache.set(cacheKey, entry);
      return entry;
    }

    buildRetargetedJointMats(baseModel, basePose, oModel) {
      const out = new Float32Array(MAX_JOINTS * 16);
      for (let i = 0; i < MAX_JOINTS; i++) {
        out[i * 16] = 1; out[i * 16 + 5] = 1; out[i * 16 + 10] = 1; out[i * 16 + 15] = 1;
      }
      if (!baseModel.skin || !oModel.skin) return out;
      const oJoints = oModel.skin.joints;
      const limit = Math.min(MAX_JOINTS, oJoints.length);
      for (let i = 0; i < limit; i++) {
        const oj = oJoints[i];
        const bj = baseModel.skin.jointByName.get(oj.name);
        if (!bj) continue;
        const baseSkinMat = basePose.jointMats.subarray(bj.index * 16, bj.index * 16 + 16);
        const dx = bj.restPos[0] - oj.restPos[0];
        const dy = bj.restPos[1] - oj.restPos[1];
        const dz = bj.restPos[2] - oj.restPos[2];
        const retargeted = mat4Translate(baseSkinMat, dx, dy, dz);
        out.set(retargeted, i * 16);
      }
      return out;
    }

    evaluatePose(model, clipName, timeSec, loop = true) {
      const hasEmbedded = !!(model.embeddedClips && model.embeddedClips.size > 0);
      const clip = hasEmbedded
        ? (model.embeddedClips.get(clipName) || model.embeddedClips.get("Idle") || model.embeddedClips.values().next().value || null)
        : (this.animBank ? (this.animBank.clips.get(clipName) || this.animBank.clips.get("Idle_Loop")) : null);
      const t = clip ? (loop ? ((timeSec % clip.duration) + clip.duration) % clip.duration : Math.max(0, Math.min(clip.duration, timeSec))) : 0;

      const worldMats = new Array(model.nodes.length);
      const pelvisScale = (!hasEmbedded && this.animBank) ? (model.pelvisHeight / this.animBank.animPelvisH) : 1.0;
      const animRestPelvis = (!hasEmbedded && this.animBank) ? this.animBank.restPelvisT : [0, 0, 0.9];

      const visit = (idx, parentMat) => {
        const n = model.nodes[idx];
        let trans = n.translation;
        let rot = n.rotation;
        const scale = n.scale;
        if (clip) {
          const track = clip.tracks.get(n.name);
          if (track) {
            if (track.rotation) {
              const r = sampleTrack(track.rotation, t, 4, true);
              if (r) rot = r;
            }
            if (track.translation) {
              if (hasEmbedded) {
                const pt = sampleTrack(track.translation, t, 3, false);
                if (pt) trans = pt;
              } else if (n.name === "pelvis") {
                const pt = sampleTrack(track.translation, t, 3, false);
                if (pt) {
                  trans = [
                    n.translation[0] + (pt[0] - animRestPelvis[0]) * pelvisScale,
                    n.translation[1] + (pt[1] - animRestPelvis[1]) * pelvisScale,
                    n.translation[2] + (pt[2] - animRestPelvis[2]) * pelvisScale,
                  ];
                }
              }
            }
          }
        }
        const local = mat4FromTRS(trans, rot, scale);
        const world = mat4Mul(parentMat, local);
        worldMats[idx] = world;
        for (const c of n.children) visit(c, world);
      };
      for (const r of model.sceneRoots) visit(r, mat4Identity());

      const jointMats = new Float32Array(MAX_JOINTS * 16);
      for (let i = 0; i < MAX_JOINTS; i++) {
        jointMats[i * 16] = 1; jointMats[i * 16 + 5] = 1; jointMats[i * 16 + 10] = 1; jointMats[i * 16 + 15] = 1;
      }
      if (model.skin) {
        const joints = model.skin.joints;
        const limit = Math.min(MAX_JOINTS, joints.length);
        for (let i = 0; i < limit; i++) {
          const j = joints[i];
          const wm = worldMats[j.nodeIdx] || mat4Identity();
          const jm = mat4Mul(wm, j.ibm);
          jointMats.set(jm, i * 16);
        }
      }

      const nodeWorldMats = new Map();
      for (let i = 0; i < model.nodes.length; i++) {
        nodeWorldMats.set(model.nodes[i].name, worldMats[i]);
      }
      return { jointMats, nodeWorldMats };
    }

    getWeaponEntry(itemView) {
      if (!this.ready || !this.manifest || !itemView) return null;
      const map = this.manifest.weapons_by_silhouette || {};
      return map[itemView.def_id] || map[itemView.silhouette] || map[itemView.icon_model_id] || null;
    }

    hasWeaponModel(itemView) {
      const entry = this.getWeaponEntry(itemView);
      return !!(entry && this.models.has(entry.url));
    }

    buildWeaponDraw(itemView, baseMat, mode = "ground", visState = 1.0, opts = {}) {
      const entry = this.getWeaponEntry(itemView);
      if (!entry) return null;
      const model = this.models.get(entry.url);
      if (!model) return null;

      let mat = baseMat;
      if (mode === "hand") {
        mat = applyLocalTRS(baseMat, entry.hand_offset, entry.hand_rot_deg, entry.hand_scale);
      } else if (mode === "offhand") {
        mat = applyLocalTRS(baseMat, entry.offhand_offset, entry.offhand_rot_deg, entry.offhand_scale);
      } else if (mode === "ground") {
        mat = applyLocalTRS(baseMat, [0, 0, 0], entry.ground_rot_deg, entry.ground_scale);
      }

      const tint = Array.isArray(itemView.color_rgb)
        ? [itemView.color_rgb[0] / 255, itemView.color_rgb[1] / 255, itemView.color_rgb[2] / 255]
        : [1, 1, 1];
      const metalness = typeof itemView.metalness === "number" ? itemView.metalness : 0.25;
      const hideMat = opts && opts.hideMaterialName ? opts.hideMaterialName : null;

      return model.primitives
        .filter((pr) => !(hideMat && pr.materialName === hideMat))
        .map((pr) => ({
          prim: pr,
          modelMat: pr.isSkinned ? mat : mat4Mul(mat, pr.nodeRest),
          useSkinning: false,
          jointMats: null,
          tint,
          metalness,
          visState,
          surfClass: 1.0, // SURF_PROP
        }));
    }

    buildWeaponIconDraw(itemView, outW, outH) {
      const entry = this.getWeaponEntry(itemView);
      if (!entry) return null;
      const model = this.models.get(entry.url);
      if (!model) return null;

      let rot = entry.icon_rot_deg ? [...entry.icon_rot_deg] : [12, -22, 22];
      const aspect = outW / outH;
      if (aspect < 0.44 && Math.abs(rot[2] || 0) > 11) {
        const maxRoll = Math.max(8, Math.round(aspect * 30));
        rot = [rot[0], rot[1], Math.sign(rot[2]) * maxRoll];
      }
      const rotMat = applyLocalTRS(mat4Identity(), [0, 0, 0], rot, [1, 1, 1]);

      let minX = Infinity, maxX = -Infinity;
      let minY = Infinity, maxY = -Infinity;
      let minZ = Infinity, maxZ = -Infinity;
      const draws = [];

      for (const pr of model.primitives) {
        const m = mat4Mul(rotMat, pr.nodeRest);
        const pos = pr.pos;
        for (let i = 0; i < pos.length; i += 3) {
          const x = pos[i], y = pos[i + 1], z = pos[i + 2];
          const wx = m[0] * x + m[4] * y + m[8] * z + m[12];
          const wy = m[1] * x + m[5] * y + m[9] * z + m[13];
          const wz = m[2] * x + m[6] * y + m[10] * z + m[14];
          if (wx < minX) minX = wx;
          if (wx > maxX) maxX = wx;
          if (wy < minY) minY = wy;
          if (wy > maxY) maxY = wy;
          if (wz < minZ) minZ = wz;
          if (wz > maxZ) maxZ = wz;
        }
        const tint = Array.isArray(itemView.color_rgb)
          ? [
              Math.min(232, Math.round(itemView.color_rgb[0] * 0.94 + (1 - itemView.color_rgb[0] / 255) * 28)) / 255,
              Math.min(232, Math.round(itemView.color_rgb[1] * 0.94 + (1 - itemView.color_rgb[1] / 255) * 28)) / 255,
              Math.min(232, Math.round(itemView.color_rgb[2] * 0.94 + (1 - itemView.color_rgb[2] / 255) * 28)) / 255,
            ]
          : [1, 1, 1];
        draws.push({
          prim: pr,
          modelMat: m,
          useSkinning: false,
          jointMats: null,
          tint,
          metalness: typeof itemView.metalness === "number" ? itemView.metalness : 0.25,
          visState: 1.0,
          surfClass: 1.0,
        });
      }

      return {
        draws,
        bounds: { minX, maxX, minY, maxY, minZ, maxZ },
      };
    }

    getActorEntry(actor) {
      if (!this.ready || !this.manifest || !actor) return null;
      return actor.is_player
        ? this.manifest.player
        : ((this.manifest.enemies_by_role && this.manifest.enemies_by_role[actor.role])
          || (this.manifest.enemies_by_model_id && this.manifest.enemies_by_model_id[actor.model_id])
          || this.manifest.default_enemy);
    }

    getActorModel(actor) {
      const entry = this.getActorEntry(actor);
      if (!entry) return null;
      const model = this.models.get(entry.url) || null;
      if (!model) return null;
      const baseModel = (entry.armour_zones && entry.base_body_url)
        ? this.models.get(entry.base_body_url)
        : null;
      return baseModel || model;
    }

    buildActorDraws(actor, rootMat, visState = 1.0, opts = {}) {
      if (!this.ready || !this.manifest) return [];
      const entry = this.getActorEntry(actor);
      if (!entry) return [];
      const model = this.models.get(entry.url);
      if (!model) return [];

      const baseModel = (entry.armour_zones && entry.base_body_url)
        ? this.models.get(entry.base_body_url)
        : null;
      const primaryModel = baseModel || model;

      const yaw = opts.yawOverride !== undefined ? opts.yawOverride : facingToYaw(actor.facing);
      const baseHeight = opts.idleHeight || 1.7;
      const scale = entry.use_native_scale
        ? (actor.model_scale || 1.0) * (entry.scale_mult || 1.0)
        : (baseHeight * (actor.model_scale || 1.0) * (entry.scale_mult || 1.0)) / primaryModel.height;

      let modelMat = mat4RotateY(rootMat, yaw);
      modelMat = mat4Translate(modelMat, 0, -primaryModel.minY * scale, 0);
      modelMat = mat4Scale(modelMat, scale, scale, scale);

      const isCorpse = !!opts.isCorpse;
      const ragEngine = (typeof window !== "undefined" && window.RagdollPhysics && window.RagdollPhysics.isAvailable())
        ? window.RagdollPhysics
        : null;
      const canRagdoll = !!(isCorpse && ragEngine && primaryModel.skin);
      let ragInstance = canRagdoll ? ragEngine.get(actor.id) : null;

      let primaryPose = null;
      if (!ragInstance) {
        if (opts.poseOverride && opts.poseOverride.jointMats) {
          primaryPose = opts.poseOverride;
        } else {
        const animType = opts.animType || null;
        const animProg = opts.animProgress || 0;
        const timeSec = opts.timeSec || 0;
        const phaseOffset = opts.phaseOffset || 0;

        const hasEmbedded = !!(primaryModel.embeddedClips && primaryModel.embeddedClips.size > 0);
        const lookupClip = (name) => hasEmbedded
          ? primaryModel.embeddedClips.get(name)
          : (this.animBank && this.animBank.clips.get(name));
        const cm = entry.clip_map || {};

        let clipName = hasEmbedded
          ? (cm.idle || "Idle")
          : (actor.is_player && actor.visual_main_hand ? "Sword_Idle" : "Idle_Loop");
        let clipTime = canRagdoll ? 0 : (timeSec + phaseOffset);
        let loop = !canRagdoll;

        if (!canRagdoll) {
          if (animType === "walk" && animProg < 0.999) {
            clipName = hasEmbedded ? (cm.walk || "Walk") : "Walk_Loop";
            const clip = lookupClip(clipName);
            clipTime = animProg * (clip ? clip.duration : 1.0);
            loop = false;
          } else if (animType === "attack" && animProg < 0.999) {
            clipName = hasEmbedded ? (cm.attack || "Attack") : "Sword_Attack";
            const clip = lookupClip(clipName);
            clipTime = animProg * (clip ? clip.duration : 1.0);
            loop = false;
          } else if (animType === "windup") {
            clipName = hasEmbedded ? (cm.windup || cm.attack || "Attack") : "Sword_Attack";
            const clip = lookupClip(clipName);
            clipTime = (hasEmbedded ? 0.28 : 0.22) * (clip ? clip.duration : 1.0);
            loop = false;
          } else if (animType === "stagger" && animProg < 0.999) {
            clipName = hasEmbedded ? (cm.stagger || "Hit") : "Hit_Chest";
            const clip = lookupClip(clipName);
            clipTime = animProg * (clip ? clip.duration : 1.0);
            loop = false;
          } else if (actor.anim_state === "dead") {
            clipName = hasEmbedded ? (cm.dead || "Death") : "Death01";
            const clip = lookupClip(clipName);
            clipTime = clip ? clip.duration : 1.0;
            loop = false;
          }
        }

        primaryPose = this.evaluatePose(primaryModel, clipName, clipTime, loop);
        }
        if (canRagdoll) {
          ragInstance = ragEngine.ensureForGltf(actor, primaryModel, modelMat, primaryPose, opts.sceneState, {
            fastForward: !!opts.fastForwardCorpse,
          });
        }
      }

      const drawModelMat = ragInstance ? mat4Identity() : modelMat;
      const drawJointMats = ragInstance ? ragInstance.jointMats : primaryPose.jointMats;
      const poseForRetarget = ragInstance ? { jointMats: ragInstance.jointMats } : primaryPose;
      const drawSurfClass = isCorpse ? 1.0 : 2.0; // Corpses use SURF_PROP so living actors pop crisply
      const corpseMute = isCorpse ? 0.86 : 1.0;

      const poseCache = new Map();
      const getPose = (m) => {
        if (m === primaryModel && primaryPose) return primaryPose;
        let p = poseCache.get(m.url);
        if (!p) {
          p = this.evaluatePose(m, "Idle_Loop", 0, false);
          poseCache.set(m.url, p);
        }
        return p;
      };

      const baseTint = opts.tintOverride || entry.tint || null;
      const tint = baseTint
        ? [(baseTint[0] / 255) * corpseMute, (baseTint[1] / 255) * corpseMute, (baseTint[2] / 255) * corpseMute]
        : [corpseMute, corpseMute, corpseMute];
      const draws = [];

      if (entry.layer_mode === "tagged") {
        const equippedByZone = new Map();
        for (const piece of (actor.visual_armour || [])) {
          if (piece && piece.zone) {
            equippedByZone.set(piece.zone, piece);
          }
        }
        if (actor.visual_cloak) {
          equippedByZone.set("Cloak", actor.visual_cloak);
        }
        const availableVariantsByZone = new Map();
        for (const pr of model.primitives) {
          if (pr.layerTag && pr.layerTag.includes(":")) {
            const [z, v] = pr.layerTag.split(":");
            if (!availableVariantsByZone.has(z)) availableVariantsByZone.set(z, new Set());
            availableVariantsByZone.get(z).add(v);
          }
        }
        const classFallbacks = entry.class_fallbacks || {
          padded: "padded",
          leather: "padded",
          mail: "plate",
          plate: "plate",
        };
        const hasAnyArmour = equippedByZone.size > 0;
        for (const pr of model.primitives) {
          const isArmourNode = pr.nodeKind === "armour" || pr.nodeName === "armour" || (pr.nodeName && pr.nodeName.startsWith("armour_"));
          if (!isArmourNode) {
            draws.push({
              prim: pr,
              modelMat: drawModelMat,
              useSkinning: pr.isSkinned,
              jointMats: drawJointMats,
              tint,
              recolorStrength: 0.0,
              normalOffset: 0.0,
              metalness: pr.metalness ?? 0.05,
              visState,
              surfClass: drawSurfClass,
            });
            continue;
          }
          let piece = null;
          if (pr.layerTag) {
            if (pr.layerTag.includes(":")) {
              const [tagZone, tagVariant] = pr.layerTag.split(":");
              piece = equippedByZone.get(tagZone) || null;
              if (!piece) continue;
              const avail = availableVariantsByZone.get(tagZone);
              const cls = piece.armour_class || "padded";
              const desired = (avail && avail.has(cls)) ? cls : (classFallbacks[cls] || cls);
              if (tagVariant !== desired) continue;
            } else {
              piece = equippedByZone.get(pr.layerTag) || null;
              if (!piece) continue;
            }
          } else {
            if (!hasAnyArmour) continue;
            piece = (actor.visual_armour && actor.visual_armour[0]) || null;
          }
          const pieceTint = (piece && Array.isArray(piece.color_rgb))
            ? [(piece.color_rgb[0] / 255) * corpseMute, (piece.color_rgb[1] / 255) * corpseMute, (piece.color_rgb[2] / 255) * corpseMute]
            : tint;
          draws.push({
            prim: pr,
            modelMat: drawModelMat,
            useSkinning: pr.isSkinned,
            jointMats: drawJointMats,
            tint: pieceTint,
            recolorStrength: (piece && Array.isArray(piece.color_rgb)) ? 0.68 : 0.0,
            normalOffset: 0.0,
            metalness: (piece && typeof piece.metalness === "number") ? piece.metalness : (pr.metalness ?? 0.15),
            visState,
            surfClass: drawSurfClass,
          });
        }
      } else if (entry.armour_zones) {
        const equippedPieces = [];
        for (const piece of (actor.visual_armour || [])) {
          const zoneMap = entry.armour_zones[piece.zone];
          if (!zoneMap) continue;
          const spec = zoneMap[piece.armour_class] || zoneMap.padded || Object.values(zoneMap)[0];
          if (!spec) continue;
          const oUrl = entry.outfit_urls && entry.outfit_urls[spec.outfit];
          const oModel = oUrl ? this.models.get(oUrl) : null;
          if (!oModel) continue;
          equippedPieces.push({
            zone: piece.zone,
            outfitKey: spec.outfit,
            oModel,
            nodeNames: spec.nodes || [],
            rgb: piece.color_rgb,
            metalness: piece.metalness,
          });
        }

        if (actor.visual_cloak && entry.cloak_layer) {
          const oUrl = entry.outfit_urls && entry.outfit_urls[entry.cloak_layer.outfit];
          const oModel = oUrl ? this.models.get(oUrl) : null;
          if (oModel) {
            equippedPieces.push({
              zone: "Cloak",
              outfitKey: entry.cloak_layer.outfit,
              oModel,
              nodeNames: entry.cloak_layer.nodes || [],
              rgb: actor.visual_cloak.color_rgb,
              metalness: actor.visual_cloak.metalness,
            });
          }
        }

        if (baseModel) {
          for (const pr of baseModel.primitives) {
            const masked = this.getMaskedIbo(baseModel, pr, equippedPieces);
            if (masked && masked.drawCount === 0) continue;
            draws.push({
              prim: pr,
              modelMat: drawModelMat,
              useSkinning: pr.isSkinned,
              jointMats: drawJointMats,
              tint: [corpseMute, corpseMute, corpseMute],
              recolorStrength: 0.0,
              normalOffset: 0.0,
              metalness: 0.0,
              visState,
              surfClass: drawSurfClass,
              iboOverride: masked ? masked.ibo : null,
              drawCountOverride: masked ? masked.drawCount : 0,
            });
          }
        }

        const retargetedCache = new Map();
        const drawnNodes = new Set();
        for (const piece of equippedPieces) {
          const oModel = piece.oModel;
          let jointMats = retargetedCache.get(oModel.url);
          if (!jointMats) {
            jointMats = baseModel
              ? this.buildRetargetedJointMats(baseModel, poseForRetarget, oModel)
              : (ragInstance ? drawJointMats : getPose(oModel).jointMats);
            retargetedCache.set(oModel.url, jointMats);
          }
          const wanted = new Set(piece.nodeNames);
          const pieceTint = Array.isArray(piece.rgb)
            ? [(piece.rgb[0] / 255) * corpseMute, (piece.rgb[1] / 255) * corpseMute, (piece.rgb[2] / 255) * corpseMute]
            : [corpseMute, corpseMute, corpseMute];
          for (const pr of oModel.primitives) {
            if (!wanted.has(pr.nodeName)) continue;
            const key = `${piece.outfitKey}:${pr.nodeName}`;
            if (drawnNodes.has(key)) continue;
            drawnNodes.add(key);
            draws.push({
              prim: pr,
              modelMat: drawModelMat,
              useSkinning: pr.isSkinned,
              jointMats,
              tint: pieceTint,
              recolorStrength: 0.92,
              normalOffset: 0.008,
              metalness: piece.metalness ?? 0.0,
              visState,
              surfClass: drawSurfClass,
            });
          }
        }
      } else {
        for (const pr of model.primitives) {
          draws.push({
            prim: pr,
            modelMat: drawModelMat,
            useSkinning: pr.isSkinned,
            jointMats: drawJointMats,
            tint,
            recolorStrength: 0.0,
            metalness: 0.05,
            visState,
            surfClass: drawSurfClass,
          });
        }
      }

      if (entry.attach_weapons && !isCorpse && primaryPose) {
        if (actor.visual_main_hand && this.hasWeaponModel(actor.visual_main_hand)) {
          const isBow = actor.visual_main_hand.attack_style === "bow_2h";
          const handWorld = isBow && entry.hand_l
            ? (primaryPose.weaponOffWorld
              || (primaryPose.nodeWorldMats && primaryPose.nodeWorldMats.get(entry.hand_l)))
            : (primaryPose.weaponMainWorld
              || (primaryPose.nodeWorldMats && primaryPose.nodeWorldMats.get(entry.hand_r || "hand_r")));
          if (handWorld) {
            const wBase = mat4Mul(modelMat, handWorld);
            const weaponEntry = this.getWeaponEntry(actor.visual_main_hand);
            const wOpts = (isBow && primaryPose.archery && weaponEntry && weaponEntry.dynamic_string_material)
              ? { hideMaterialName: weaponEntry.dynamic_string_material }
              : {};
            const wDraws = this.buildWeaponDraw(actor.visual_main_hand, wBase, isBow ? "offhand" : "hand", visState, wOpts);
            if (wDraws) draws.push(...wDraws);
          }
        }
        if (actor.visual_off_hand && this.hasWeaponModel(actor.visual_off_hand)) {
          const offWorld = primaryPose.weaponOffWorld
            || (primaryPose.nodeWorldMats && primaryPose.nodeWorldMats.get(entry.hand_l || "hand_l"));
          if (offWorld) {
            const wBase = mat4Mul(modelMat, offWorld);
            const wDraws = this.buildWeaponDraw(actor.visual_off_hand, wBase, "offhand", visState);
            if (wDraws) draws.push(...wDraws);
          }
        }
      }

      return draws;
    }
  }

  if (typeof window !== "undefined") {
    window.QuaterniusAssets = new QuaterniusAssetManager();
  }
  if (typeof module !== "undefined" && module.exports) {
    module.exports = {
      QuaterniusAssetManager,
      extractEmbeddedClips,
      computeBaseBodyMaskIntervals,
      ensureBaseVertMeta,
      getDominantJoint,
      mat4Identity,
      mat4Mul,
      mat4Translate,
      mat4FromTRS,
    };
  }
})();

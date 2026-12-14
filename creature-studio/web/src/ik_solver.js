// Pure 3D math & constrained N-segment FABRIK solver (zero DOM/creature-specific dependencies).

export function clamp(v, lo, hi) {
  return v < lo ? lo : v > hi ? hi : v;
}

export function lerp(a, b, t) {
  return a + (b - a) * t;
}

export function v3(x = 0, y = 0, z = 0) {
  return [x, y, z];
}

export function v3Add(a, b) {
  return [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
}

export function v3Sub(a, b) {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
}

export function v3Scale(a, s) {
  return [a[0] * s, a[1] * s, a[2] * s];
}

export function v3Dot(a, b) {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

export function v3Cross(a, b) {
  return [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0],
  ];
}

export function v3Len(a) {
  return Math.hypot(a[0], a[1], a[2]);
}

export function v3Dist(a, b) {
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
}

export function v3Norm(a, fallback = [0, 1, 0]) {
  const l = Math.hypot(a[0], a[1], a[2]);
  if (l > 1e-6) {
    return [a[0] / l, a[1] / l, a[2] / l];
  }
  return [fallback[0], fallback[1], fallback[2]];
}

export function v3Lerp(a, b, t) {
  return [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)];
}

export function quatIdentity() {
  return [0, 0, 0, 1];
}

export function quatMul(a, b) {
  const ax = a[0], ay = a[1], az = a[2], aw = a[3];
  const bx = b[0], by = b[1], bz = b[2], bw = b[3];
  return [
    aw * bx + ax * bw + ay * bz - az * by,
    aw * by - ax * bz + ay * bw + az * bx,
    aw * bz + ax * by - ay * bx + az * bw,
    aw * bw - ax * bx - ay * by - az * bz,
  ];
}

export function quatNorm(q) {
  const l = Math.hypot(q[0], q[1], q[2], q[3]);
  if (l > 1e-6) {
    return [q[0] / l, q[1] / l, q[2] / l, q[3] / l];
  }
  return [0, 0, 0, 1];
}

export function quatFromAxisAngle(axis, rad) {
  const n = v3Norm(axis, [0, 1, 0]);
  const half = rad * 0.5;
  const s = Math.sin(half);
  return [n[0] * s, n[1] * s, n[2] * s, Math.cos(half)];
}

export function quatFromEulerDeg(rxDeg, ryDeg, rzDeg) {
  const d2r = Math.PI / 180;
  const qx = quatFromAxisAngle([1, 0, 0], rxDeg * d2r);
  const qy = quatFromAxisAngle([0, 1, 0], ryDeg * d2r);
  const qz = quatFromAxisAngle([0, 0, 1], rzDeg * d2r);
  return quatNorm(quatMul(qy, quatMul(qx, qz)));
}

export function quatFromTo(fromDir, toDir) {
  const f = v3Norm(fromDir, [0, 0, 1]);
  const t = v3Norm(toDir, [0, 0, 1]);
  const d = clamp(v3Dot(f, t), -1, 1);
  if (d > 0.99999) {
    return [0, 0, 0, 1];
  }
  if (d < -0.99999) {
    let ortho = v3Cross([1, 0, 0], f);
    if (v3Len(ortho) < 1e-4) {
      ortho = v3Cross([0, 1, 0], f);
    }
    ortho = v3Norm(ortho);
    return [ortho[0], ortho[1], ortho[2], 0];
  }
  const c = v3Cross(f, t);
  return quatNorm([c[0], c[1], c[2], 1 + d]);
}

export function quatRotateVec(q, v) {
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

// Column-major 4x4 matrix
export function mat4Identity() {
  return [
    1, 0, 0, 0,
    0, 1, 0, 0,
    0, 0, 1, 0,
    0, 0, 0, 1,
  ];
}

export function mat4FromQuatTranslation(q, t) {
  const x = q[0], y = q[1], z = q[2], w = q[3];
  const x2 = x + x, y2 = y + y, z2 = z + z;
  const xx = x * x2, xy = x * y2, xz = x * z2;
  const yy = y * y2, yz = y * z2, zz = z * z2;
  const wx = w * x2, wy = w * y2, wz = w * z2;
  return [
    1 - (yy + zz), xy + wz, xz - wy, 0,
    xy - wz, 1 - (xx + zz), yz + wx, 0,
    xz + wy, yz - wx, 1 - (xx + yy), 0,
    t[0], t[1], t[2], 1,
  ];
}

export function mat4FromTranslation(t) {
  return [
    1, 0, 0, 0,
    0, 1, 0, 0,
    0, 0, 1, 0,
    t[0], t[1], t[2], 1,
  ];
}

export function mat4Mul(a, b) {
  const out = new Array(16);
  for (let c = 0; c < 4; c++) {
    const b0 = b[c * 4], b1 = b[c * 4 + 1], b2 = b[c * 4 + 2], b3 = b[c * 4 + 3];
    out[c * 4] = a[0] * b0 + a[4] * b1 + a[8] * b2 + a[12] * b3;
    out[c * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9] * b2 + a[13] * b3;
    out[c * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
    out[c * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
  }
  return out;
}

export function mat4TransformPoint(m, p) {
  return [
    m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
    m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
    m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
  ];
}

export function mat4TransformDir(m, d) {
  return [
    m[0] * d[0] + m[4] * d[1] + m[8] * d[2],
    m[1] * d[0] + m[5] * d[1] + m[9] * d[2],
    m[2] * d[0] + m[6] * d[1] + m[10] * d[2],
  ];
}

export function mat4Translation(m) {
  return [m[12], m[13], m[14]];
}

/**
 * Unified constrained N-segment FABRIK solver.
 * Handles 1, 2, 3, or N segments identically using per-segment bend_dir and angular limits.
 *
 * @param {number[]} rootPos - [x, y, z] world root position
 * @param {number[]} targetPos - [x, y, z] desired end-effector position
 * @param {Array<{length:number, bend_dir:number[], min_deg:number, max_deg:number, rest_dir:number[]}>} segments
 * @param {number[][]|null} initialPoints - optional initial joint positions [0..n]
 * @param {number[]} bodyQuat - body/parent orientation quaternion for transforming bend_dir
 * @returns {{ points: number[][], segmentQuats: number[][] }}
 */
export function solveConstrainedFabrik(
  rootPos,
  targetPos,
  segments,
  initialPoints = null,
  bodyQuat = [0, 0, 0, 1]
) {
  const n = segments.length;
  if (n === 0) {
    return { points: [rootPos], segmentQuats: [] };
  }

  const lengths = segments.map((s) => Math.max(1e-4, s.length));
  const totalLen = lengths.reduce((acc, l) => acc + l, 0);

  // Clamp target within reachable sphere
  let toTarget = v3Sub(targetPos, rootPos);
  let targetDist = v3Len(toTarget);
  let clampedTarget = targetPos;
  const maxReach = totalLen * 0.998;
  if (targetDist > maxReach) {
    clampedTarget = v3Add(rootPos, v3Scale(v3Norm(toTarget), maxReach));
  } else if (targetDist < 0.02) {
    const fallbackDir = quatRotateVec(bodyQuat, segments[0].rest_dir);
    clampedTarget = v3Add(rootPos, v3Scale(v3Norm(fallbackDir), 0.02));
  }

  // Transform segment bend_dirs into current body frame
  const bendDirs = segments.map((s) => v3Norm(quatRotateVec(bodyQuat, s.bend_dir)));

  // Initialize joint positions
  const P = new Array(n + 1);
  P[0] = [rootPos[0], rootPos[1], rootPos[2]];
  if (initialPoints && initialPoints.length === n + 1) {
    for (let i = 1; i <= n; i++) {
      P[i] = [initialPoints[i][0], initialPoints[i][1], initialPoints[i][2]];
    }
  } else {
    for (let i = 0; i < n; i++) {
      const dir = v3Norm(quatRotateVec(bodyQuat, segments[i].rest_dir));
      P[i + 1] = v3Add(P[i], v3Scale(dir, lengths[i]));
    }
  }

  // Small pre-bias along each interior joint's bend_dir to prevent collinear lock
  for (let j = 1; j < n; j++) {
    P[j] = v3Add(P[j], v3Scale(bendDirs[j - 1], 0.03 * totalLen));
  }

  const iterations = 14;
  for (let iter = 0; iter < iterations; iter++) {
    // Backward pass: pin end-effector to clampedTarget
    P[n] = [clampedTarget[0], clampedTarget[1], clampedTarget[2]];
    for (let i = n - 1; i >= 0; i--) {
      const dir = v3Norm(v3Sub(P[i], P[i + 1]), [0, 1, 0]);
      P[i] = v3Add(P[i + 1], v3Scale(dir, lengths[i]));
    }

    // Forward pass: pin root to rootPos
    P[0] = [rootPos[0], rootPos[1], rootPos[2]];
    for (let i = 0; i < n; i++) {
      let dir = v3Norm(v3Sub(P[i + 1], P[i]), [0, -1, 0]);
      P[i + 1] = v3Add(P[i], v3Scale(dir, lengths[i]));
    }

    // Enforce pole-plane & bend_dir at every interior joint j = 1..n-1
    for (let j = 1; j < n; j++) {
      const prev = P[j - 1];
      const next = P[j + 1];
      const chord = v3Sub(next, prev);
      const chordLen = v3Len(chord);
      if (chordLen > 1e-4) {
        const cDir = v3Scale(chord, 1 / chordLen);
        const bd = bendDirs[j - 1];
        let bdPerp = v3Sub(bd, v3Scale(cDir, v3Dot(bd, cDir)));
        const perpLen = v3Len(bdPerp);
        if (perpLen > 1e-4) {
          bdPerp = v3Scale(bdPerp, 1 / perpLen);
          const mid = v3Scale(v3Add(prev, next), 0.5);
          const offset = v3Sub(P[j], mid);
          const proj = v3Dot(offset, bdPerp);
          if (proj < 0) {
            P[j] = v3Sub(P[j], v3Scale(bdPerp, 2 * proj));
          }
        }
      }

      // Enforce joint angular bounds [min_deg, max_deg] between incoming and outgoing vectors
      const vIn = v3Norm(v3Sub(P[j], P[j - 1]));
      const vOut = v3Norm(v3Sub(P[j + 1], P[j]));
      const cosA = clamp(v3Dot(vIn, vOut), -1, 1);
      const angleDeg = Math.acos(cosA) * (180 / Math.PI);
      const minDeg = Math.max(0, segments[j].min_deg);
      const maxDeg = Math.min(175, Math.max(minDeg, segments[j].max_deg));
      if (angleDeg < minDeg || angleDeg > maxDeg) {
        const clampedRad = clamp(angleDeg, minDeg, maxDeg) * (Math.PI / 180);
        const bd = bendDirs[j - 1];
        let ortho = v3Sub(bd, v3Scale(vIn, v3Dot(bd, vIn)));
        if (v3Len(ortho) < 1e-4) {
          ortho = v3Sub(vOut, v3Scale(vIn, v3Dot(vOut, vIn)));
        }
        if (v3Len(ortho) > 1e-4) {
          ortho = v3Norm(ortho);
          const newOut = v3Add(
            v3Scale(vIn, Math.cos(clampedRad)),
            v3Scale(ortho, Math.sin(clampedRad))
          );
          P[j + 1] = v3Add(P[j], v3Scale(v3Norm(newOut), lengths[j]));
        }
      }
    }
  }

  // Final forward length pass preserving segment lengths exactly
  P[0] = [rootPos[0], rootPos[1], rootPos[2]];
  for (let i = 0; i < n; i++) {
    const dir = v3Norm(v3Sub(P[i + 1], P[i]), [0, -1, 0]);
    P[i + 1] = v3Add(P[i], v3Scale(dir, lengths[i]));
  }

  // Compute segment world orientation quaternions
  const segmentQuats = new Array(n);
  for (let i = 0; i < n; i++) {
    const segDir = v3Norm(v3Sub(P[i + 1], P[i]), segments[i].rest_dir);
    segmentQuats[i] = quatFromTo(segments[i].rest_dir, segDir);
  }

  return { points: P, segmentQuats };
}

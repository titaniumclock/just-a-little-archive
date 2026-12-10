// Little-endian BHMM v1 binary decoder and circular spherical fog-of-war minimap renderer.

const HEADER_BYTES = 24;

// Base RGB palette for minimap terrain classes 1..=13 (lit variants; unlit shaded 0.62x).
const CLASS_COLORS = Object.freeze({
  1: [130, 186, 232],  // Explored open sky
  2: [42, 128, 206],   // Water / ocean
  3: [224, 240, 248],  // Ice / snow
  4: [76, 158, 72],    // Grass / foliage / trees
  5: [138, 96, 60],    // Dirt / clay / compost
  6: [212, 186, 122],  // Sand / sandstone
  7: [122, 128, 138],  // Stone / limestone / marble
  8: [58, 52, 48],     // Explored underground cave air
  9: [232, 178, 52],   // Ore veins & gems
  10: [214, 72, 40],   // Magma / bedrock
  11: [188, 148, 94],  // Built structures / stations / rails
  12: [144, 212, 174], // Floating sky islands
  13: [158, 92, 238],  // Portals & chests
});

function tintByBiome(rgb, biomeBits, cls) {
  let [r, g, b] = rgb;
  if (cls === 1) {
    if (biomeBits === 1) return [168, 204, 230]; // Desert sky
    if (biomeBits === 2) return [114, 198, 238]; // Tropical sky
    if (biomeBits === 3) return [142, 174, 210]; // Polar sky
    return rgb;
  }
  if (cls === 4) {
    if (biomeBits === 1) return [156, 166, 78];  // Arid scrub
    if (biomeBits === 2) return [56, 168, 86];   // Lush tropical
    if (biomeBits === 3) return [124, 174, 152]; // Pine frost
  }
  if (cls === 6 && biomeBits === 2) {
    r = Math.min(255, r + 14);
    g = Math.min(255, g + 10);
  }
  return [r, g, b];
}

export function parseMinimapBytes(rawBytes) {
  if (!(rawBytes instanceof Uint8Array) || rawBytes.byteLength < HEADER_BYTES) {
    return null;
  }
  if (
    rawBytes[0] !== 0x42 ||
    rawBytes[1] !== 0x48 ||
    rawBytes[2] !== 0x4d ||
    rawBytes[3] !== 0x4d
  ) {
    return null;
  }
  const view = new DataView(rawBytes.buffer, rawBytes.byteOffset, rawBytes.byteLength);
  const version = view.getUint8(4);
  if (version !== 1) return null;

  const hasSkyIslands = view.getUint8(5) !== 0;
  const worldW = view.getUint16(6, true);
  const worldH = view.getUint16(8, true);
  const sampleW = view.getUint16(10, true);
  const sampleH = view.getUint16(12, true);
  const seaLevelY = view.getUint16(14, true);
  const spaceY = view.getUint16(16, true);
  const spawnX = view.getUint16(18, true);
  const bhCount = view.getUint8(20);
  const portalCount = view.getUint8(21);

  const gridLen = sampleW * sampleH;
  const expectedLen = HEADER_BYTES + gridLen + bhCount * 6 + portalCount * 5;
  if (worldW === 0 || worldH === 0 || sampleW === 0 || sampleH === 0 || rawBytes.byteLength < expectedLen) {
    return null;
  }

  const cells = rawBytes.subarray(HEADER_BYTES, HEADER_BYTES + gridLen);
  const blockheads = [];
  let offset = HEADER_BYTES + gridLen;
  for (let i = 0; i < bhCount; i += 1) {
    const tx = view.getUint16(offset, true);
    const ty = view.getUint16(offset + 2, true);
    const flags = view.getUint8(offset + 4);
    const healthPct = view.getUint8(offset + 5);
    blockheads.push({
      tx,
      ty,
      id: flags & 0x07,
      active: (flags & 0x08) !== 0,
      sleeping: (flags & 0x10) !== 0,
      dying: (flags & 0x20) !== 0,
      flying: (flags & 0x40) !== 0,
      healthPct,
    });
    offset += 6;
  }

  const portals = [];
  for (let i = 0; i < portalCount; i += 1) {
    const tx = view.getUint16(offset, true);
    const ty = view.getUint16(offset + 2, true);
    const levelFlags = view.getUint8(offset + 4);
    portals.push({
      tx,
      ty,
      level: levelFlags & 0x0f,
      isSpawn: (levelFlags & 0x80) !== 0,
    });
    offset += 5;
  }

  let exploredCells = 0;
  for (let i = 0; i < gridLen; i += 1) {
    if (cells[i] !== 0) exploredCells += 1;
  }

  return {
    version,
    hasSkyIslands,
    worldW,
    worldH,
    sampleW,
    sampleH,
    seaLevelY,
    spaceY,
    spawnX,
    cells,
    blockheads,
    portals,
    exploredPct: gridLen > 0 ? Math.round((exploredCells / gridLen) * 1000) / 10 : 0,
  };
}

function wrapInt(value, mod) {
  return ((value % mod) + mod) % mod;
}

const DISC_MARGIN = 0.98;
const SQRT2_X2 = 2 * Math.SQRT2;

function clampUnit(value) {
  return Math.max(-1, Math.min(1, value));
}

function squareToDisc(su, sv) {
  const x = clampUnit(su);
  const y = clampUnit(sv);
  return {
    u: x * Math.sqrt(Math.max(0, 1 - 0.5 * y * y)) * DISC_MARGIN,
    v: y * Math.sqrt(Math.max(0, 1 - 0.5 * x * x)) * DISC_MARGIN,
  };
}

function discToSquare(dxRaw, dyRaw) {
  let dx = dxRaw / DISC_MARGIN;
  let dy = dyRaw / DISC_MARGIN;
  const r = Math.hypot(dx, dy);
  if (r > 1) {
    dx /= r;
    dy /= r;
  }
  const u2 = dx * dx;
  const v2 = dy * dy;
  const su =
    0.5 * Math.sqrt(Math.max(0, 2 + u2 - v2 + dx * SQRT2_X2)) -
    0.5 * Math.sqrt(Math.max(0, 2 + u2 - v2 - dx * SQRT2_X2));
  const sv =
    0.5 * Math.sqrt(Math.max(0, 2 - u2 + v2 + dy * SQRT2_X2)) -
    0.5 * Math.sqrt(Math.max(0, 2 - u2 + v2 - dy * SQRT2_X2));
  return { su: clampUnit(su), sv: clampUnit(sv) };
}

export function tileToGlobeNorm(parsed, tx, ty) {
  if (!parsed || !Number.isFinite(tx) || !Number.isFinite(ty)) return null;
  const halfW = parsed.worldW * 0.5;
  let deltaX = wrapInt(Math.round(tx) - parsed.spawnX, parsed.worldW);
  if (deltaX > halfW) deltaX -= parsed.worldW;
  const su = clampUnit(deltaX / Math.max(1, halfW));

  const sea = Math.max(1, Math.min(parsed.worldH - 2, parsed.seaLevelY));
  let sv = 0;
  if (ty <= sea) {
    sv = (ty - sea) / sea;
  } else {
    sv = (ty - sea) / Math.max(1, parsed.worldH - 1 - sea);
  }
  return squareToDisc(su, clampUnit(sv));
}

function globeNormToTile(parsed, dx, dy) {
  if (!parsed || !Number.isFinite(dx) || !Number.isFinite(dy)) return null;
  const { su, sv } = discToSquare(dx, dy);
  const halfW = parsed.worldW * 0.5;
  const rawX = Math.round(parsed.spawnX + su * halfW);
  const tx = wrapInt(rawX, parsed.worldW);

  const sea = Math.max(1, Math.min(parsed.worldH - 2, parsed.seaLevelY));
  let ty;
  if (sv <= 0) {
    ty = Math.round(sea + sv * sea);
  } else {
    ty = Math.round(sea + sv * (parsed.worldH - 1 - sea));
  }
  ty = Math.max(0, Math.min(parsed.worldH - 1, ty));
  return { tx, ty };
}

const MINIMAP_RADIUS_RATIO = 0.39;

export function minimapPointToTile(canvas, parsed, offsetX, offsetY) {
  if (!canvas || !parsed) return null;
  if (!Number.isFinite(offsetX) || !Number.isFinite(offsetY)) return null;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return null;
  const cx = rect.width * 0.5;
  const cy = rect.height * 0.5;
  const radius = Math.min(rect.width, rect.height) * MINIMAP_RADIUS_RATIO;
  if (radius <= 1) return null;

  const dx = (offsetX - cx) / radius;
  const dy = (offsetY - cy) / radius;
  const dist = Math.hypot(dx, dy);
  if (!Number.isFinite(dist) || dist > 1.08) return null;

  return globeNormToTile(parsed, dx, dy);
}

export function renderCircularMinimap(canvas, parsed, cameraX, cameraY) {
  if (!canvas || !parsed) return;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  const w = canvas.width;
  const h = canvas.height;
  const cx = w * 0.5;
  const cy = h * 0.5;
  const radius = Math.min(w, h) * MINIMAP_RADIUS_RATIO;

  ctx.clearRect(0, 0, w, h);

  // Outer stone cartography plate
  ctx.fillStyle = '#f4f2ee';
  ctx.fillRect(0, 0, w, h);

  // Dark bezel ring
  ctx.beginPath();
  ctx.arc(cx, cy, radius + 5, 0, Math.PI * 2);
  ctx.fillStyle = '#18181b';
  ctx.fill();

  ctx.beginPath();
  ctx.arc(cx, cy, radius + 1.5, 0, Math.PI * 2);
  ctx.strokeStyle = '#686870';
  ctx.lineWidth = 1.5;
  ctx.stroke();

  // Render spherical disc fog-of-war + explored terrain directly into ImageData
  const imgData = ctx.createImageData(w, h);
  const data = imgData.data;
  const r2Max = radius * radius;
  const strideX = parsed.worldW / parsed.sampleW;
  const strideY = parsed.worldH / parsed.sampleH;

  for (let py = 0; py < h; py += 1) {
    const dyPx = py - cy;
    const dy2 = dyPx * dyPx;
    if (dy2 > r2Max) continue;
    const v = dyPx / radius;

    for (let px = 0; px < w; px += 1) {
      const dxPx = px - cx;
      const dist2 = dxPx * dxPx + dy2;
      if (dist2 > r2Max) continue;

      const u = dxPx / radius;
      const tile = globeNormToTile(parsed, u, v);
      if (!tile) continue;
      const { tx, ty } = tile;
      const sx = Math.min(parsed.sampleW - 1, Math.floor(tx / strideX));
      const sy = Math.min(parsed.sampleH - 1, Math.floor(ty / strideY));
      const cell = parsed.cells[sy * parsed.sampleW + sx];

      const idx = (py * w + px) * 4;
      const edgeShade = 1 - 0.16 * (dist2 / r2Max);

      if (cell === 0) {
        // Unexplored fog-of-war: calm banded slate-night cartography without spoilers
        let baseR = 26;
        let baseG = 31;
        let baseB = 42;
        if (ty < parsed.spaceY) {
          baseR = 16;
          baseG = 20;
          baseB = 34;
        } else if (ty < parsed.seaLevelY) {
          baseR = 32;
          baseG = 40;
          baseB = 54;
        } else if (ty > parsed.worldH - 22) {
          baseR = 38;
          baseG = 26;
          baseB = 30;
        }
        data[idx] = Math.round(baseR * edgeShade);
        data[idx + 1] = Math.round(baseG * edgeShade);
        data[idx + 2] = Math.round(baseB * edgeShade);
        data[idx + 3] = 255;
      } else {
        const lit = (cell & 0x80) !== 0;
        const biomeBits = (cell >> 4) & 0x03;
        const cls = cell & 0x0f;
        const baseRgb = tintByBiome(CLASS_COLORS[cls] || [122, 128, 138], biomeBits, cls);
        const shade = (lit ? 1.0 : 0.64) * edgeShade;
        data[idx] = Math.min(255, Math.round(baseRgb[0] * shade));
        data[idx + 1] = Math.min(255, Math.round(baseRgb[1] * shade));
        data[idx + 2] = Math.min(255, Math.round(baseRgb[2] * shade));
        data[idx + 3] = 255;
      }
    }
  }

  // Blit disc via offscreen canvas or putImageData with clipping mask
  const off = document.createElement('canvas');
  off.width = w;
  off.height = h;
  const offCtx = off.getContext('2d');
  if (offCtx) {
    offCtx.putImageData(imgData, 0, 0);
    ctx.save();
    ctx.beginPath();
    ctx.arc(cx, cy, radius, 0, Math.PI * 2);
    ctx.clip();
    ctx.drawImage(off, 0, 0);

    // Subtle horizon (sea level) & meridian guide lines
    ctx.strokeStyle = 'rgba(244, 242, 238, 0.22)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(cx - radius, cy);
    ctx.lineTo(cx + radius, cy);
    ctx.moveTo(cx, cy - radius);
    ctx.lineTo(cx, cy + radius);
    ctx.stroke();

    // Camera viewport marker
    if (Number.isFinite(cameraX) && Number.isFinite(cameraY)) {
      const camPos = tileToGlobeNorm(parsed, cameraX, cameraY);
      if (camPos) {
        const camPx = cx + camPos.u * radius;
        const camPy = cy + camPos.v * radius;
        ctx.strokeStyle = '#f8fafc';
        ctx.lineWidth = 1.5;
        ctx.strokeRect(camPx - 9, camPy - 6, 18, 12);
      }
    }

    // Portal pins
    for (const portal of parsed.portals) {
      const pos = tileToGlobeNorm(parsed, portal.tx, portal.ty);
      if (!pos) continue;
      const px = cx + pos.u * radius;
      const py = cy + pos.v * radius;
      ctx.save();
      ctx.translate(px, py);
      ctx.rotate(Math.PI / 4);
      ctx.fillStyle = portal.isSpawn ? '#c084fc' : '#38bdf8';
      ctx.strokeStyle = '#ffffff';
      ctx.lineWidth = 1.5;
      const size = portal.isSpawn ? 6 : 4.5;
      ctx.fillRect(-size * 0.5, -size * 0.5, size, size);
      ctx.strokeRect(-size * 0.5, -size * 0.5, size, size);
      ctx.restore();
    }

    // Blockhead pins
    for (const bh of parsed.blockheads) {
      const pos = tileToGlobeNorm(parsed, bh.tx, bh.ty);
      if (!pos) continue;
      const px = cx + pos.u * radius;
      const py = cy + pos.v * radius;
      let fill = '#22c55e';
      if (bh.dying) fill = '#ef4444';
      else if (bh.flying) fill = '#38bdf8';
      else if (bh.sleeping) fill = '#818cf8';
      else if (bh.active) fill = '#facc15';

      ctx.beginPath();
      ctx.arc(px, py, bh.active ? 5 : 3.8, 0, Math.PI * 2);
      ctx.fillStyle = fill;
      ctx.fill();
      ctx.lineWidth = bh.active ? 2 : 1.2;
      ctx.strokeStyle = '#18181b';
      ctx.stroke();
    }

    ctx.restore();
  }

  // Cardinal compass labels around bezel (high-contrast on #f4f2ee)
  ctx.fillStyle = '#18181b';
  ctx.font = '700 11px ui-monospace, SFMono-Regular, Menlo, monospace';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText('우주', cx, Math.max(8, cy - radius - 14));
  ctx.fillText('지하', cx, Math.min(h - 8, cy + radius + 14));
  ctx.fillText('서', Math.max(9, cx - radius - 14), cy);
  ctx.fillText('동', Math.min(w - 9, cx + radius + 14), cy);
}

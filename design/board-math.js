// Pure camera, viewport culling, label scaling, and image-tier logic for Lointain's user paths board.
// Inlined into design/board.html by scripts/board.py and imported directly by unit/property tests.

export const MIN_ZOOM = 0.03;
export const MAX_ZOOM = 3;
export const TILE_W = 1320;
export const TILE_H = 860;
export const MID_PX = 360;
export const FULL_PX = 1050;

function requireFinite(name, v) {
  if (typeof v !== 'number' || !Number.isFinite(v)) {
    throw new RangeError(`${name} must be a finite number`);
  }
  return v;
}

function requirePositive(name, v) {
  requireFinite(name, v);
  if (v <= 0) throw new RangeError(`${name} must be positive`);
  return v;
}

export function clampZoom(k, minZoom = MIN_ZOOM) {
  requirePositive('k', k);
  requirePositive('minZoom', minZoom);
  const lo = Math.min(minZoom, MAX_ZOOM);
  return Math.min(MAX_ZOOM, Math.max(lo, k));
}

export function zoomAround(cam, by, fx, fy, minZoom = MIN_ZOOM) {
  const k0 = requirePositive('cam.k', cam?.k);
  const x0 = requireFinite('cam.x', cam?.x);
  const y0 = requireFinite('cam.y', cam?.y);
  requirePositive('by', by);
  requireFinite('fx', fx);
  requireFinite('fy', fy);
  const k = clampZoom(k0 * by, minZoom);
  const f = k / k0;
  return { k, x: fx - (fx - x0) * f, y: fy - (fy - y0) * f };
}

export function panBy(cam, dx, dy) {
  const k = requirePositive('cam.k', cam?.k);
  const x = requireFinite('cam.x', cam?.x);
  const y = requireFinite('cam.y', cam?.y);
  requireFinite('dx', dx);
  requireFinite('dy', dy);
  return { k, x: x + dx, y: y + dy };
}

/**
 * Clamps camera translation so at least one step's width (or 25% of the viewport) of the board
 * always remains visible on screen during free panning.
 */
export function clampCamera(cam, worldSize, viewport) {
  const k = requirePositive('cam.k', cam?.k);
  const x = requireFinite('cam.x', cam?.x);
  const y = requireFinite('cam.y', cam?.y);
  const ww = requirePositive('worldSize.w', worldSize?.w);
  const wh = requirePositive('worldSize.h', worldSize?.h);
  const vw = requirePositive('viewport.w', viewport?.w);
  const vh = requirePositive('viewport.h', viewport?.h);
  const keepX = Math.min(TILE_W * k, vw * 0.3, ww * k);
  const keepY = Math.min(TILE_H * k, vh * 0.3, wh * k);
  const minX = keepX - ww * k;
  const maxX = vw - keepX;
  const minY = keepY - wh * k;
  const maxY = vh - keepY;
  return {
    k,
    x: minX <= maxX ? Math.min(maxX, Math.max(minX, x)) : (minX + maxX) * 0.5,
    y: minY <= maxY ? Math.min(maxY, Math.max(minY, y)) : (minY + maxY) * 0.5,
  };
}

/**
 * Fits `rect` inside `viewport` minus `insets`, never zooming past `most` or `MAX_ZOOM`.
 * Allows zoom below `MIN_ZOOM` on narrow phones so the entire multi-column board stays visible.
 */
export function fitRect(rect, viewport, insets, most) {
  const rx = requireFinite('rect.x', rect?.x);
  const ry = requireFinite('rect.y', rect?.y);
  const rw = requirePositive('rect.w', rect?.w);
  const rh = requirePositive('rect.h', rect?.h);
  const vw = requirePositive('viewport.w', viewport?.w);
  const vh = requirePositive('viewport.h', viewport?.h);
  const left = requireFinite('insets.left', insets?.left ?? 0);
  const right = requireFinite('insets.right', insets?.right ?? 0);
  const top = requireFinite('insets.top', insets?.top ?? 0);
  const bottom = requireFinite('insets.bottom', insets?.bottom ?? 0);
  requirePositive('most', most);
  const roomW = Math.max(1, vw - left - right);
  const roomH = Math.max(1, vh - top - bottom);
  const k = Math.min(roomW / rw, roomH / rh, most, MAX_ZOOM);
  return {
    k,
    x: left + (roomW - rw * k) / 2 - rx * k,
    y: top + (roomH - rh * k) / 2 - ry * k,
  };
}

/**
 * Pure scale multipliers for journey/row/step headings so labels stay legible across zooms
 * via GPU `transform: scale(...)` instead of layout-thrashing `font-size` recalculation.
 * Base CSS sizes are h1=21px (cap 460px), h2=17px (cap 120px), step=12.5px (cap 82px).
 */
export function labelScales(k) {
  requirePositive('k', k);
  const inv = 1 / k;
  return {
    h1: Math.min(460 / 21, Math.max(20 / 21, inv)),
    h2: Math.min(120 / 17, Math.max(16 / 17, inv)),
    step: Math.min(82 / 12.5, Math.max(12 / 12.5, inv)),
  };
}

/**
 * Image tier needed for a tile at zoom `k` and device pixel ratio `dpr`:
 *   1 = overview sprite sheet (320px wide)
 *   2 = mid-resolution WebP (960px wide)
 *   3 = full-resolution WebP (2640px wide, @2x)
 */
export function neededTier(k, dpr, tileW = TILE_W) {
  requirePositive('k', k);
  requirePositive('dpr', dpr);
  requirePositive('tileW', tileW);
  const screenPx = tileW * k * dpr;
  if (screenPx >= FULL_PX) return 3;
  if (screenPx >= MID_PX) return 2;
  return 1;
}

/** Monotonic upgrade: a decoded higher-resolution tile never downgrades back to a blurry tier. */
export function nextStepTier(currentTier, requiredTier) {
  requirePositive('currentTier', currentTier);
  requirePositive('requiredTier', requiredTier);
  if (!Number.isInteger(currentTier) || currentTier > 3) throw new RangeError('currentTier must be 1..3');
  if (!Number.isInteger(requiredTier) || requiredTier > 3) throw new RangeError('requiredTier must be 1..3');
  return Math.max(currentTier, requiredTier);
}

/**
 * Returns steps intersecting the viewport expanded by `marginPx` on each edge,
 * ordered closest-to-viewport-center first so on-screen tiles decode first.
 * Uses pure coordinate math (zero DOM layout reads).
 */
export function visibleSteps(steps, cam, viewport, marginPx = 220) {
  const k = requirePositive('cam.k', cam?.k);
  const cx = requireFinite('cam.x', cam?.x);
  const cy = requireFinite('cam.y', cam?.y);
  const vw = requirePositive('viewport.w', viewport?.w);
  const vh = requirePositive('viewport.h', viewport?.h);
  requireFinite('marginPx', marginPx);
  if (marginPx < 0) throw new RangeError('marginPx must be non-negative');
  const tw = TILE_W * k;
  const th = TILE_H * k;
  const midX = vw * 0.5;
  const midY = vh * 0.5;
  const hits = [];
  for (let i = 0; i < steps.length; i++) {
    const s = steps[i];
    const left = cx + s.x * k;
    const top = cy + s.y * k;
    if (left + tw < -marginPx || top + th < -marginPx || left > vw + marginPx || top > vh + marginPx) {
      continue;
    }
    const dx = left + tw * 0.5 - midX;
    const dy = top + th * 0.5 - midY;
    hits.push({ step: s, dist2: dx * dx + dy * dy });
  }
  hits.sort((a, b) => a.dist2 - b.dist2);
  return hits.map(h => h.step);
}

/** Only mutate zoom CSS variables when zoom actually changed (never while panning). */
export function shouldUpdateScaleVar(lastK, nextK) {
  requirePositive('nextK', nextK);
  if (lastK === null || lastK === undefined) return true;
  requirePositive('lastK', lastK);
  return Math.abs(nextK - lastK) > 1e-6;
}

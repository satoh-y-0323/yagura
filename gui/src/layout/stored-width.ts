import { createGuardedLocalStorage } from '../storage/guarded-storage';

/** Pixels one arrow key press moves a resize handle. */
const KEYBOARD_STEP = 16;

/**
 * How one resizable column keeps its width on this machine: where it is
 * stored, and the range it is drawn in.
 */
export interface StoredWidthSpec {
  /** The `localStorage` key the width is persisted under. */
  readonly key: string;
  /** The narrowest width, in CSS pixels, unless the maximum is smaller. */
  readonly min: number;
  /** The width used when nothing usable is stored, in CSS pixels. */
  readonly defaultWidth: number;
  /** The widest width: fixed CSS pixels, or a fraction of the width the column shares. */
  readonly max: number | { readonly fraction: number };
}

/** The range a width is drawn in; `min` never exceeds `max`. */
export interface StoredWidthRange {
  min: number;
  max: number;
}

/**
 * The range `spec` allows in a context `contextWidth` wide. A fractional
 * maximum is `floor(contextWidth * fraction)`, and has no upper bound when the
 * context is not given. When the maximum is below `spec.min`, the maximum wins,
 * so a separator never reports a minimum above its maximum. Never throws.
 */
export function storedWidthRange(spec: StoredWidthSpec, contextWidth?: number): StoredWidthRange {
  const max =
    typeof spec.max === 'number'
      ? spec.max
      : contextWidth === undefined
        ? Infinity
        : Math.floor(contextWidth * spec.max.fraction);
  return { min: Math.min(spec.min, max), max };
}

/**
 * Brings `px` into {@link storedWidthRange}. A non-finite width carries no
 * position to round towards, so the default goes through the same range
 * instead. Never throws.
 */
export function clampStoredWidth(spec: StoredWidthSpec, px: number, contextWidth?: number): number {
  const { min, max } = storedWidthRange(spec, contextWidth);
  const width = Number.isFinite(px) ? px : spec.defaultWidth;
  return Math.min(Math.max(width, min), max);
}

/**
 * Reads a persisted width back. Absent, blank and non-numeric values give the
 * default; a number is clamped without a context, as the context is applied
 * when drawing. Never throws, so a corrupted value cannot keep the column
 * from being drawn.
 */
export function readStoredWidth(spec: StoredWidthSpec, raw: string | null): number {
  if (raw === null || raw.trim() === '') {
    return spec.defaultWidth;
  }
  const parsed = Number(raw);
  return Number.isFinite(parsed) ? clampStoredWidth(spec, parsed) : spec.defaultWidth;
}

/**
 * The width one keyboard step away from `px`, through the same range as a
 * drag. Which arrow widens is the caller's call, as it depends on the side the
 * handle sits on. Never throws.
 */
export function stepStoredWidth(
  spec: StoredWidthSpec,
  px: number,
  direction: 'wider' | 'narrower',
  contextWidth?: number
): number {
  const step = direction === 'wider' ? KEYBOARD_STEP : -KEYBOARD_STEP;
  return clampStoredWidth(spec, px + step, contextWidth);
}

/** A width as it survives a restart. */
export interface StoredWidth {
  /** The persisted width, or the default when none is readable. */
  load: () => number;
  /** Persists a width, clamped without a context. Best effort, like the storage under it. */
  save: (px: number) => void;
}

/**
 * Builds a {@link StoredWidth} for `spec` over `localStorage`.
 *
 * A width is how one machine shows the application, not part of the restored
 * session, so it lives here rather than in the session store. Storage failures
 * degrade in `createGuardedLocalStorage`, which is the one place that guard is
 * written.
 *
 * @param override storage to use instead of `globalThis.localStorage`, for tests and embedders.
 */
export function createStoredWidth(
  spec: StoredWidthSpec,
  override?: Pick<Storage, 'getItem' | 'setItem'>
): StoredWidth {
  const storage = createGuardedLocalStorage(spec.key, override);
  return {
    load: () => readStoredWidth(spec, storage.read()),
    save: (px) => {
      storage.write(String(clampStoredWidth(spec, px)));
    },
  };
}

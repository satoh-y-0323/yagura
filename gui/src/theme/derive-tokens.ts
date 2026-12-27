import type { Palette } from './palette';

/** The semantic (L1) tokens derived from a palette, and whether it is light or dark. */
export interface DerivedTokens {
  /** CSS custom property name (with the `--` prefix) to value. */
  tokens: Record<string, string>;
  scheme: 'light' | 'dark';
}

type Rgb = readonly [number, number, number];

const BLACK: Rgb = [0, 0, 0];
const NEAR_BLACK: Rgb = [0x11, 0x12, 0x14];
const WHITE: Rgb = [255, 255, 255];

// Relative luminance at which black and white text have the same contrast.
const LIGHT_BACKGROUND_LUMINANCE = 0.179;

// Margin over the 3:1 non-text contrast that `--line-strong` and the quiet
// status icon must keep.
const LINE_STRONG_TARGET_RATIO = 3.2;

const TEXT_TARGET_RATIO = 4.5;

// Percent of the way to the background that `--fg-faint` goes at most, however strong the source.
const FAINT_TEXT_MAX_STEP = 35;

function parseHex(value: string | undefined): Rgb {
  const match = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(value ?? '');
  if (!match) {
    // Palettes are validated as #RRGGBB before they reach the applier.
    return BLACK;
  }
  return [
    parseInt(match[1] ?? '0', 16),
    parseInt(match[2] ?? '0', 16),
    parseInt(match[3] ?? '0', 16),
  ];
}

function hex2(v: number): string {
  return Math.round(Math.min(255, Math.max(0, v)))
    .toString(16)
    .padStart(2, '0');
}

function toHex(c: Rgb): string {
  return `#${hex2(c[0])}${hex2(c[1])}${hex2(c[2])}`;
}

function withAlpha(c: Rgb, alpha: number): string {
  return `${toHex(c)}${hex2(alpha * 255)}`;
}

/** `amount` of the way from `from` to `to`. */
function mix(from: Rgb, to: Rgb, amount: number): Rgb {
  return [
    from[0] + (to[0] - from[0]) * amount,
    from[1] + (to[1] - from[1]) * amount,
    from[2] + (to[2] - from[2]) * amount,
  ];
}

/** The color as `toHex` writes it, so a ratio is measured on what is drawn. */
function rounded(c: Rgb): Rgb {
  return [Math.round(c[0]), Math.round(c[1]), Math.round(c[2])];
}

/** What `withAlpha(fill, alpha)` looks like over `surface`. */
function filled(surface: Rgb, fill: Rgb, alpha: number): Rgb {
  return rounded(mix(surface, fill, Math.round(alpha * 255) / 255));
}

function luminance(c: Rgb): number {
  const channel = (v: number): number => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2]);
}

function contrast(a: Rgb, b: Rgb): number {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

function readableOn(fill: Rgb): Rgb {
  return contrast(NEAR_BLACK, fill) >= contrast(WHITE, fill) ? NEAR_BLACK : WHITE;
}

/**
 * The weakest mix of background toward foreground that keeps the target
 * contrast against every surface, so a border stays visible on each of them.
 */
function strongLine(background: Rgb, foreground: Rgb, surfaces: readonly Rgb[]): Rgb {
  for (let step = 30; step <= 100; step += 1) {
    const candidate = mix(background, foreground, step / 100);
    if (surfaces.every((surface) => contrast(candidate, surface) >= LINE_STRONG_TARGET_RATIO)) {
      return candidate;
    }
  }
  return foreground;
}

/**
 * The faintest mix of `muted` toward the background, at most `maxStep` percent
 * of the way, that keeps `ratio` against every ground. `muted` itself when no
 * mix qualifies: it is the readable end of the scale, and a palette whose own
 * color is weaker than `ratio` is not corrected.
 */
function faintestMix(
  muted: Rgb,
  background: Rgb,
  grounds: readonly Rgb[],
  ratio: number,
  maxStep: number
): Rgb {
  for (let step = maxStep; step >= 1; step -= 1) {
    const candidate = rounded(mix(muted, background, step / 100));
    if (grounds.every((ground) => contrast(candidate, ground) >= ratio)) {
      return candidate;
    }
  }
  return muted;
}

/**
 * Derives the semantic tokens from the required keys of a palette. Keys a
 * palette may leave out are never read here.
 */
export function deriveTokens(palette: Palette): DerivedTokens {
  const background = parseHex(palette['color-background']);
  const foreground = parseHex(palette['color-foreground']);
  const surface = parseHex(palette['color-surface']);
  const primary = parseHex(palette['color-primary']);
  const success = parseHex(palette['color-success']);
  const warning = parseHex(palette['color-warning']);
  const error = parseHex(palette['color-error']);
  const textSecondary = parseHex(palette['color-text-secondary']);

  const light = luminance(background) > LIGHT_BACKGROUND_LUMINANCE;

  const chrome = light ? mix(background, foreground, 0.045) : mix(background, BLACK, 0.25);
  const muted = textSecondary;
  const [hover, pressed, selected] = light ? [0.05, 0.09, 0.08] : [0.07, 0.11, 0.1];
  const tintAlpha = light ? 0.12 : 0.16;

  const surfaces = [background, chrome, surface];
  // Quiet text also sits in rows that are pointed at or chosen, where the contrast is lower.
  const textGrounds = surfaces
    .map(rounded)
    .flatMap((ground) => [
      ground,
      filled(ground, foreground, hover),
      filled(ground, foreground, selected),
    ]);
  const faint = faintestMix(muted, background, textGrounds, TEXT_TARGET_RATIO, FAINT_TEXT_MAX_STEP);
  const quietIcon = faintestMix(muted, background, surfaces, LINE_STRONG_TARGET_RATIO, 100);

  const tokens: Record<string, string> = {
    '--bg-canvas': toHex(background),
    '--bg-chrome': toHex(chrome),
    '--bg-raised': toHex(surface),
    '--bg-hover': withAlpha(foreground, hover),
    '--bg-pressed': withAlpha(foreground, pressed),
    '--bg-selected': withAlpha(foreground, selected),
    // Its own token, though the value matches the input tint: a search match is not a status.
    '--bg-mark': withAlpha(primary, tintAlpha),
    '--line': toHex(parseHex(palette['color-border'])),
    '--line-strong': toHex(strongLine(background, foreground, surfaces)),
    '--fg-default': toHex(parseHex(palette['color-text-primary'])),
    '--fg-muted': toHex(muted),
    '--fg-faint': toHex(faint),
    '--ring': toHex(mix(foreground, background, 0.2)),
    '--accent': toHex(primary),
    '--on-accent': toHex(readableOn(primary)),
    '--danger': toHex(error),
    '--on-danger': toHex(readableOn(error)),
    // Marks that are not a window status read these, not `--st-*`, even where the value matches.
    '--fg-warning': toHex(warning),
    '--fg-success': toHex(success),
    '--backdrop': light ? 'rgb(20 20 24 / 0.32)' : 'rgb(0 0 0 / 0.55)',
    '--shadow-popover': `0 8px 24px rgb(0 0 0 / ${light ? '0.12' : '0.40'})`,
    '--shadow-dialog': `0 20px 48px rgb(0 0 0 / ${light ? '0.18' : '0.50'})`,
    // Lightness and chroma of a window mark's cells; the hue comes from the mark. They aim at
    // 3:1 against the raised ground for every hue: darker on a light ground, lighter on a dark one.
    '--window-mark-l': light ? '0.55' : '0.76',
    '--window-mark-c': light ? '0.14' : '0.12',
  };

  const statuses: [string, Rgb][] = [
    ['approval', warning],
    ['input', primary],
    ['running', success],
    ['halted', muted],
    ['unknown', muted],
    ['idle', quietIcon],
  ];
  for (const [name, color] of statuses) {
    tokens[`--st-${name}`] = toHex(color);
    tokens[`--st-${name}-tint`] = withAlpha(color, tintAlpha);
  }

  return { tokens, scheme: light ? 'light' : 'dark' };
}

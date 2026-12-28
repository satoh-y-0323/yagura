/** Color arithmetic for deriving tokens from a palette. Channels are 0 to 255. */
export type Rgb = readonly [number, number, number];

/** OKLCH: perceived lightness 0 to 1, chroma, hue in degrees. */
export interface Lch {
  l: number;
  c: number;
  h: number;
}

export const BLACK: Rgb = [0, 0, 0];
export const WHITE: Rgb = [255, 255, 255];

export function parseHex(value: string | undefined): Rgb {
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

export function toHex(c: Rgb): string {
  return `#${hex2(c[0])}${hex2(c[1])}${hex2(c[2])}`;
}

export function withAlpha(c: Rgb, alpha: number): string {
  return `${toHex(c)}${hex2(alpha * 255)}`;
}

/** The color as `toHex` writes it, so a ratio is measured on what is drawn. */
function drawn(c: Rgb): Rgb {
  const channel = (v: number): number => Math.round(Math.min(255, Math.max(0, v)));
  return [channel(c[0]), channel(c[1]), channel(c[2])];
}

/** `amount` of the way from `from` to `to`. */
export function mix(from: Rgb, to: Rgb, amount: number): Rgb {
  return drawn([
    from[0] + (to[0] - from[0]) * amount,
    from[1] + (to[1] - from[1]) * amount,
    from[2] + (to[2] - from[2]) * amount,
  ]);
}

function toLinear(v: number): number {
  const s = v / 255;
  return s <= 0.04045 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
}

function fromLinear(v: number): number {
  return 255 * (v <= 0.0031308 ? v * 12.92 : 1.055 * Math.pow(v, 1 / 2.4) - 0.055);
}

export function toLch(color: Rgb): Lch {
  const r = toLinear(color[0]);
  const g = toLinear(color[1]);
  const b = toLinear(color[2]);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return {
    l: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    c: Math.hypot(a, bb),
    h: (Math.atan2(bb, a) * 180) / Math.PI,
  };
}

/** A color outside sRGB is clipped channel by channel. */
export function fromLch({ l: lightness, c, h }: Lch): Rgb {
  const a = c * Math.cos((h * Math.PI) / 180);
  const b = c * Math.sin((h * Math.PI) / 180);
  const l = (lightness + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (lightness - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (lightness - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return drawn([
    fromLinear(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
    fromLinear(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
    fromLinear(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s),
  ]);
}

/** Relative luminance as WCAG defines it. */
export function luminance(c: Rgb): number {
  return 0.2126 * toLinear(c[0]) + 0.7152 * toLinear(c[1]) + 0.0722 * toLinear(c[2]);
}

export function contrast(a: Rgb, b: Rgb): number {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** The lowest contrast `color` has against any of the grounds. */
export function lowestContrast(color: Rgb, grounds: readonly Rgb[]): number {
  return Math.min(...grounds.map((ground) => contrast(color, ground)));
}

/**
 * `color`, moved toward black or white only as far as it takes to keep `ratio`
 * against every ground. On a single ground 4.5 can always be kept, as black or
 * white has at least that on any color. Grounds too far apart for any color
 * get the end that does best.
 */
export function readableOn(color: Rgb, grounds: readonly Rgb[], ratio: number): Rgb {
  const end = lowestContrast(BLACK, grounds) >= lowestContrast(WHITE, grounds) ? BLACK : WHITE;
  for (let step = 0; step < 100; step += 1) {
    const candidate = mix(color, end, step / 100);
    if (lowestContrast(candidate, grounds) >= ratio) {
      return candidate;
    }
  }
  return end;
}

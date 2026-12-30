import {
  BLACK,
  WHITE,
  contrast,
  fromLch,
  luminance,
  mix,
  parseHex,
  readableOn,
  toHex,
  toLch,
  withAlpha,
  type Rgb,
} from './color';
import type { Palette } from './palette';

/** The semantic (L1) tokens derived from a palette, and whether it is light or dark. */
export interface DerivedTokens {
  /** CSS custom property name (with the `--` prefix) to value. */
  tokens: Record<string, string>;
  scheme: 'light' | 'dark';
}

// Relative luminance at which black and white text have the same contrast.
const LIGHT_BACKGROUND_LUMINANCE = 0.179;

const TEXT_RATIO = 4.5;
const NON_TEXT_RATIO = 3;

// How far a fill stands out from what is around it: a control, one that is pointed at or chosen,
// and the two from each other. The built-in palettes have a little more than each of these.
const CONTROL_RATIO = 1.1;
const CONTROL_STRONG_RATIO = 1.2;
const POINTED_AT_RATIO = 1.1;
/** How far, in lightness, a fill is moved from the color the palette gives. */
const FILL_REACH = 0.15;
/** The share of their contrast the words on a moved fill keep: all of it if that can be had. */
const WORDS_KEPT = [1, 0.98, 0.96, 0.94, 0.92, 0.9, 0.88, 0.86, 0.84, 0.82, 0.8];

/** A color made from another: a new lightness, its chroma scaled and its hue turned a little. */
interface Shade {
  lightness: number;
  chroma: number;
  hue: number;
}

interface Recipe {
  /** The window's own ground: how far the background goes toward black, or toward the control fill. */
  chrome: number;
  /** Added to the lightness of the color a shade is made from, or of the background. */
  controlStrong: Shade;
  lineStrong: Shade;
  lampWeak: Shade;
  /** Lightness as it is. */
  onLamp: Shade;
  onLampWeak: Shade;
  lampWeakLine: Shade;
  /** Opacity of a translucent tint, a shadow, a backdrop. */
  tint: number;
  shadow: string;
  backdrop: string;
}

// With the built-in palettes these give the colors listed in docs/design.md exactly.
const RECIPES: Record<'light' | 'dark', Recipe> = {
  dark: {
    chrome: 0.238,
    controlStrong: { lightness: 0.058, chroma: 1.25, hue: 0 },
    lineStrong: { lightness: -0.134, chroma: 1.5, hue: 3 },
    lampWeak: { lightness: 0.098, chroma: 0.28, hue: 0 },
    onLamp: { lightness: 0.209, chroma: 0.3, hue: 1 },
    onLampWeak: { lightness: 0.89, chroma: 0.73, hue: 0 },
    lampWeakLine: { lightness: 0.55, chroma: 0.6, hue: 2 },
    tint: 0.16,
    shadow: '#000000a6',
    backdrop: '#05070cb8',
  },
  light: {
    chrome: 0.53,
    controlStrong: { lightness: -0.037, chroma: 1.28, hue: 0 },
    lineStrong: { lightness: 0.135, chroma: 0.95, hue: 0 },
    lampWeak: { lightness: -0.06, chroma: 0.53, hue: 4 },
    onLamp: { lightness: 0.217, chroma: 0.27, hue: 2 },
    onLampWeak: { lightness: 0.337, chroma: 0.43, hue: 0 },
    lampWeakLine: { lightness: 0.601, chroma: 0.722, hue: 3 },
    tint: 0.12,
    shadow: '#1a223340',
    backdrop: '#1a223359',
  },
};

/** `source` in the lightness, chroma and hue `shade` asks for; `from` is what its lightness is added to. */
function shaded(source: Rgb, shade: Shade, from = 0): Rgb {
  const { c, h } = toLch(source);
  return fromLch({
    l: Math.min(1, Math.max(0, from + shade.lightness)),
    c: c * shade.chroma,
    h: h + shade.hue,
  });
}

/**
 * `fill`, moved in lightness only when it does not stand out from everything in `apart`, or when
 * the `words` on it would be harder to read than on `base`; words that keep 4.5:1 are fine. Where
 * no lightness nearby gives both, the words may lose a little.
 */
function standingOut(
  fill: Rgb,
  base: Rgb,
  apart: readonly (readonly [Rgb, number])[],
  words: readonly Rgb[]
): Rgb {
  const { l, c, h } = toLch(fill);
  const nearby = [fill];
  for (let step = 0.01; step <= FILL_REACH; step += 0.01) {
    for (const lightness of [l - step, l + step]) {
      if (lightness >= 0 && lightness <= 1) {
        nearby.push(fromLch({ l: lightness, c, h }));
      }
    }
  }
  const distinct = nearby.filter((color) =>
    apart.every(([other, ratio]) => contrast(color, other) >= ratio)
  );
  for (const kept of WORDS_KEPT) {
    const found = distinct.find((color) =>
      words.every(
        (word) => contrast(word, color) >= Math.min(TEXT_RATIO, contrast(word, base) * kept)
      )
    );
    if (found) {
      return found;
    }
  }
  return distinct[0] ?? fill;
}

/** The words on a filled button: the ground around it if that can be read on the fill. */
function onFill(fill: Rgb, ground: Rgb): Rgb {
  return contrast(ground, fill) >= TEXT_RATIO ? ground : readableOn(fill, [fill], TEXT_RATIO);
}

/** A fill while it is pointed at: moved away from its words, so they are never harder to read. */
function pointedAt(fill: Rgb, on: Rgb): Rgb {
  return mix(fill, luminance(on) > luminance(fill) ? BLACK : WHITE, 0.3);
}

/**
 * Derives the semantic tokens from the required keys of a palette. Keys a
 * palette may leave out are never read here.
 */
export function deriveTokens(palette: Palette): DerivedTokens {
  const background = parseHex(palette['color-background']);
  const surface = parseHex(palette['color-surface']);
  const primary = parseHex(palette['color-primary']);
  const lamp = parseHex(palette['color-warning']);
  const danger = parseHex(palette['color-error']);
  const text = parseHex(palette['color-text-primary']);
  const muted = parseHex(palette['color-text-secondary']);

  const scheme = luminance(background) > LIGHT_BACKGROUND_LUMINANCE ? 'light' : 'dark';
  const recipe = RECIPES[scheme];

  const chrome = mix(background, scheme === 'light' ? surface : BLACK, recipe.chrome);
  const words = [text, muted];
  // A button has no frame, so a surface that is the background over again would hide it.
  const control = standingOut(
    surface,
    surface,
    [
      [background, CONTROL_RATIO],
      [chrome, CONTROL_RATIO],
    ],
    words
  );
  const controlStrong = standingOut(
    shaded(control, recipe.controlStrong, toLch(control).l),
    control,
    [
      [background, CONTROL_STRONG_RATIO],
      [chrome, CONTROL_STRONG_RATIO],
      [control, POINTED_AT_RATIO],
    ],
    words
  );
  const lineStrong = readableOn(
    shaded(muted, recipe.lineStrong, toLch(muted).l),
    [background, chrome, control],
    NON_TEXT_RATIO
  );

  const onLamp = readableOn(shaded(lamp, recipe.onLamp), [lamp], TEXT_RATIO);
  const lampWeak = shaded(lamp, recipe.lampWeak, toLch(background).l);
  // Words in this color also stand on the grounds themselves, with no fill behind them. Where a
  // palette's grounds are too far apart for one color, the weak lamp is the one that counts.
  const onLampWeak = readableOn(
    readableOn(
      shaded(lamp, recipe.onLampWeak),
      [lampWeak, background, chrome, control, controlStrong],
      TEXT_RATIO
    ),
    [lampWeak],
    TEXT_RATIO
  );
  const lampWeakLine = readableOn(
    shaded(lamp, recipe.lampWeakLine),
    [background, chrome],
    NON_TEXT_RATIO
  );

  const onAccent = onFill(primary, chrome);
  const onDanger = onFill(danger, scheme === 'light' ? background : chrome);

  const tokens: Record<string, string> = {
    '--bg-canvas': toHex(background),
    '--bg-chrome': toHex(chrome),
    '--bg-control': toHex(control),
    '--bg-control-strong': toHex(controlStrong),
    '--bg-mark': withAlpha(primary, recipe.tint),
    '--line': toHex(parseHex(palette['color-border'])),
    '--line-strong': toHex(lineStrong),
    '--fg-default': toHex(text),
    '--fg-muted': toHex(muted),
    '--fg-success': toHex(parseHex(palette['color-success'])),
    '--ring': toHex(text),
    '--accent': toHex(primary),
    '--accent-hover': toHex(pointedAt(primary, onAccent)),
    '--on-accent': toHex(onAccent),
    '--danger': toHex(danger),
    '--danger-hover': toHex(pointedAt(danger, onDanger)),
    '--on-danger': toHex(onDanger),
    // The lamp says one thing: it is the user's turn. Nothing else may read these.
    '--lamp': toHex(lamp),
    '--on-lamp': toHex(onLamp),
    '--lamp-weak': toHex(lampWeak),
    '--on-lamp-weak': toHex(onLampWeak),
    '--lamp-weak-line': toHex(lampWeakLine),
    '--lamp-glow':
      scheme === 'light'
        ? `0 4px 18px ${withAlpha(lampWeakLine, 0.35)}`
        : // It ends within the heading over the first card of the list, where the list cuts it off.
          `0 0 24px ${withAlpha(lamp, 0.44)}`,
    '--backdrop': recipe.backdrop,
    '--shadow-overlay': `0 18px 60px ${recipe.shadow}`,
    // Lightness and chroma of a window mark's cells; the hue comes from the mark. They aim at
    // 3:1 against the canvas for every hue: darker on a light ground, lighter on a dark one.
    '--window-mark-l': scheme === 'light' ? '0.55' : '0.76',
    '--window-mark-c': scheme === 'light' ? '0.14' : '0.12',
  };

  return { tokens, scheme };
}

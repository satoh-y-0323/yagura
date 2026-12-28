import { describe, it, expect } from 'vitest';

import {
  BUILT_IN_PALETTES,
  PALETTE_TOKEN_KEYS,
  UNUSED_PALETTE_KEYS,
  type Palette,
} from './palette';
import { applyPalette } from './theme-apply';

// The derivation is measured through `applyPalette`, the one place L1 tokens
// leave the module, so the tests do not depend on how derive-tokens is shaped.

const UNUSED_KEYS = UNUSED_PALETTE_KEYS;

// Every ground text sits on: the two grounds, a control, and one pointed at or chosen.
const SURFACES = ['--bg-canvas', '--bg-chrome', '--bg-control', '--bg-control-strong'] as const;

const THEME_NAMES = ['dark', 'light'] as const;

interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

function parseColor(value: string): Rgba {
  const hex = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})?$/i.exec(value.trim());
  if (hex) {
    return {
      r: parseInt(hex[1] ?? '', 16),
      g: parseInt(hex[2] ?? '', 16),
      b: parseInt(hex[3] ?? '', 16),
      a: hex[4] === undefined ? 1 : parseInt(hex[4], 16) / 255,
    };
  }
  const fn = /^rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)(?:\s*[,/]\s*([\d.]+%?))?\s*\)$/i.exec(
    value.trim()
  );
  if (fn) {
    const alpha = fn[4];
    const a = alpha === undefined ? 1 : alpha.endsWith('%') ? parseFloat(alpha) / 100 : +alpha;
    return { r: +(fn[1] ?? 0), g: +(fn[2] ?? 0), b: +(fn[3] ?? 0), a };
  }
  throw new Error(`not a color the test can read: ${JSON.stringify(value)}`);
}

function over(fg: Rgba, bg: Rgba): Rgba {
  const mix = (f: number, b: number) => f * fg.a + b * (1 - fg.a);
  return { r: mix(fg.r, bg.r), g: mix(fg.g, bg.g), b: mix(fg.b, bg.b), a: 1 };
}

function luminance(c: Rgba): number {
  const channel = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  };
  return 0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b);
}

function contrast(a: Rgba, b: Rgba): number {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** Everything `applyPalette` writes for a palette, by property name. */
function written(palette: Palette): Map<string, string> {
  const map = new Map<string, string>();
  applyPalette({ style: { setProperty: (name, value) => void map.set(name, value) } }, palette);
  return map;
}

function tokenOf(map: Map<string, string>, name: string): string {
  const value = map.get(name);
  if (value === undefined) {
    throw new Error(`applyPalette wrote no ${name}`);
  }
  return value;
}

/** A token as an opaque color, laid over the canvas when it is translucent. */
function solid(map: Map<string, string>, name: string): Rgba {
  return over(parseColor(tokenOf(map, name)), parseColor(tokenOf(map, '--bg-canvas')));
}

function ratioOnSurface(map: Map<string, string>, name: string, surface: string): number {
  return contrast(over(parseColor(tokenOf(map, name)), solid(map, surface)), solid(map, surface));
}

describe.each(THEME_NAMES)('the tokens derived from the built-in %s palette', (theme) => {
  const map = (): Map<string, string> => written(BUILT_IN_PALETTES[theme]);

  // `--on-lamp-weak` colors words and marks that have no fill of their own too.
  it.each(['--fg-default', '--fg-muted', '--on-lamp-weak'])(
    'keeps %s at 4.5:1 on every surface',
    (name) => {
      for (const surface of SURFACES) {
        expect(ratioOnSurface(map(), name, surface), `on ${surface}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  );

  it('keeps --fg-default at 4.5:1 on a search match, on every surface', () => {
    const tokens = map();
    const mark = parseColor(tokenOf(tokens, '--bg-mark'));
    const fg = parseColor(tokenOf(tokens, '--fg-default'));
    for (const surface of SURFACES) {
      const ground = over(mark, solid(tokens, surface));
      expect(contrast(fg, ground), `on ${surface}`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it.each(['--line-strong', '--ring', '--danger', '--fg-success'])(
    'keeps %s at 3:1 on every ground and control',
    (name) => {
      for (const surface of ['--bg-canvas', '--bg-chrome', '--bg-control']) {
        expect(ratioOnSurface(map(), name, surface), `on ${surface}`).toBeGreaterThanOrEqual(3);
      }
    }
  );
});

// The colors docs/design.md lists. A palette key is left out, as it is written as it stands.
describe('the colors worked out for the built-in palettes', () => {
  it.each([
    [
      'dark',
      {
        '--bg-chrome': '#0e121b',
        '--bg-control-strong': '#283043',
        '--line-strong': '#6a7490',
        '--on-lamp': '#231500',
        '--lamp-weak': '#3b2c17',
        '--on-lamp-weak': '#ffd18a',
        '--lamp-weak-line': '#8f6a31',
      },
    ],
    [
      'light',
      {
        '--bg-chrome': '#e6eaf0',
        '--bg-control-strong': '#c8d0dd',
        '--line-strong': '#737d92',
        '--on-lamp': '#261700',
        '--lamp-weak': '#ffe0a3',
        '--on-lamp-weak': '#4d3100',
        '--lamp-weak-line': '#a87613',
      },
    ],
  ] as const)('are the decided ones in the %s one', (theme, decided) => {
    expect(Object.fromEntries(written(BUILT_IN_PALETTES[theme]))).toMatchObject(decided);
  });
});

describe('the fills of a user’s palette', () => {
  const STEPS = ['00', '33', '66', '99', 'cc', 'ff'];
  const COLORS = STEPS.flatMap((r) => STEPS.flatMap((g) => STEPS.map((b) => `#${r}${g}${b}`)));
  const GROUNDS = [
    ['#000000', '#000000'],
    ['#000000', '#ffffff'],
    ['#777777', '#808080'],
    ['#ffffff', '#ffffff'],
    ['#ffffff', '#000000'],
    ['#0a2a6a', '#c04000'],
  ] as const;

  /** The lowest ratio `on` has on `fill` over every color `keys` take, and the palette that gave it. */
  function lowestOver(keys: readonly string[], pairs: readonly (readonly [string, string])[]) {
    const lowest = pairs.map(([on, fill]) => ({ on, fill, ratio: Infinity, from: '' }));
    for (const [background, surface] of GROUNDS) {
      for (const color of COLORS) {
        const map = written({
          ...BUILT_IN_PALETTES.dark,
          'color-background': background,
          'color-surface': surface,
          ...Object.fromEntries(keys.map((key) => [key, color])),
        });
        for (const entry of lowest) {
          const ratio = ratioOnSurface(map, entry.on, entry.fill);
          if (ratio < entry.ratio) {
            entry.ratio = ratio;
            entry.from = `${color} on ${background} and ${surface}`;
          }
        }
      }
    }
    return lowest;
  }

  it('keep the words on them at 4.5:1, whatever colors the palette pairs', () => {
    const lowest = lowestOver(
      ['color-warning', 'color-primary', 'color-error'],
      [
        ['--on-lamp', '--lamp'],
        ['--on-lamp-weak', '--lamp-weak'],
        ['--on-accent', '--accent'],
        ['--on-accent', '--accent-hover'],
        ['--on-danger', '--danger'],
        ['--on-danger', '--danger-hover'],
      ]
    );
    for (const { on, fill, ratio, from } of lowest) {
      expect(ratio, `${on} on ${fill} from ${from}`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('keep the edge of a lamp at 3:1 on the ground around it, whatever color the lamp is', () => {
    const [edge] = lowestOver(['color-warning'], [['--lamp-weak-line', '--bg-canvas']]);
    expect(edge?.ratio, edge?.from).toBeGreaterThanOrEqual(3);
  });
});

describe('the controls of a user’s palette', () => {
  const themes: [string, string, string, string, string][] = [
    // name, background, surface, text, quiet text
    ['the example in docs/themes.md', '#0d0d0d', '#1a1a1a', '#f5f5f5', '#9ca3af'],
    ['a gray dark one', '#1e1e1e', '#2d2d2d', '#ffffff', '#a0a0a0'],
    ['a dark one with one ground', '#101010', '#101010', '#eeeeee', '#9a9a9a'],
    ['a light one with one ground', '#ffffff', '#ffffff', '#222222', '#666666'],
    ['a light one with a surface close to it', '#ffffff', '#f6f8fa', '#1f2328', '#656d76'],
    ['a warm light one', '#fdf6e3', '#eee8d5', '#586e75', '#657b83'],
    ['a blue dark one', '#002b36', '#073642', '#93a1a1', '#839496'],
    ['one with quiet text that is hard to read', '#282a36', '#44475a', '#f8f8f2', '#6272a4'],
  ];
  const tokensOf = (background: string, surface: string, text: string, quiet: string) =>
    written({
      ...BUILT_IN_PALETTES.dark,
      'color-background': background,
      'color-surface': surface,
      'color-text-primary': text,
      'color-text-secondary': quiet,
    });

  it.each(themes)('stand out from the ground, and from each other: %s', (_name, ...colors) => {
    const map = tokensOf(...colors);
    const apart = (a: string, b: string): number => contrast(solid(map, a), solid(map, b));

    for (const ground of ['--bg-canvas', '--bg-chrome']) {
      expect(apart('--bg-control', ground), ground).toBeGreaterThanOrEqual(1.1);
      expect(apart('--bg-control-strong', ground), ground).toBeGreaterThanOrEqual(1.2);
    }
    expect(apart('--bg-control-strong', '--bg-control')).toBeGreaterThanOrEqual(1.1);
  });

  it.each(themes)('keep the words on them readable: %s', (_name, ...colors) => {
    const map = tokensOf(...colors);
    const surface = parseColor(colors[1]);

    for (const words of ['--fg-default', '--fg-muted']) {
      // Four fifths of what the palette itself gives on its surface, and never asked for more than 4.5.
      const given = contrast(parseColor(tokenOf(map, words)), surface);
      const strong = ratioOnSurface(map, words, '--bg-control-strong');
      expect(strong, words).toBeGreaterThanOrEqual(Math.min(4.5, given) * 0.8);
    }
  });

  it('use the surface as it is when it can be told from the background', () => {
    expect(tokenOf(tokensOf('#1e1e1e', '#2d2d2d', '#ffffff', '#a0a0a0'), '--bg-control')).toBe(
      '#2d2d2d'
    );
  });
});

describe('the light palette’s terminal colors', () => {
  // White and bright white are the colors a terminal app uses as a ground, so a
  // ratio against the light ground is not asked of them.
  const readable = PALETTE_TOKEN_KEYS.filter(
    (key) =>
      key.startsWith('term-ansi-') && key !== 'term-ansi-white' && key !== 'term-ansi-bright-white'
  );

  it('counts the 14 colors the ratio is asked of', () => {
    expect(readable).toHaveLength(14);
  });

  it.each(readable)('keeps %s at 3:1 on the terminal ground', (key) => {
    const light = BUILT_IN_PALETTES.light;
    const ratio = contrast(
      parseColor(light[key] ?? ''),
      parseColor(light['color-background'] ?? '')
    );
    expect(ratio).toBeGreaterThanOrEqual(3);
  });
});

describe('the light-or-dark decision', () => {
  it.each(THEME_NAMES)('is %s for the built-in palette of that name', (theme) => {
    expect(tokenOf(written(BUILT_IN_PALETTES[theme]), 'color-scheme')).toBe(theme);
  });

  it.each([
    ['dark', '#ffffff', 'light'],
    ['light', '#000000', 'dark'],
  ] as const)(
    'follows the background’s luminance, not the name: %s with %s is %s',
    (base, background, scheme) => {
      const palette = { ...BUILT_IN_PALETTES[base], 'color-background': background };
      expect(tokenOf(written(palette), 'color-scheme')).toBe(scheme);
    }
  );
});

describe('the keys a palette may leave out', () => {
  it.each(THEME_NAMES)('are not read when deriving from the %s palette', (theme) => {
    const l0 = new Set<string>(PALETTE_TOKEN_KEYS.map((key) => `--${key}`));
    const base: Palette = { ...BUILT_IN_PALETTES[theme] };
    for (const key of UNUSED_KEYS) {
      delete base[key];
    }
    const scrambled: Palette = { ...base };
    for (const key of UNUSED_KEYS) {
      scrambled[key] = '#ff00ff';
    }

    const derivedOf = (palette: Palette): [string, string][] =>
      [...written(palette)].filter(([name]) => !l0.has(name)).sort(([a], [b]) => (a < b ? -1 : 1));

    const withoutKeys = derivedOf(base);
    expect(withoutKeys.map(([name]) => name)).toContain('--bg-canvas');
    expect(withoutKeys).toEqual(derivedOf(scrambled));
  });
});

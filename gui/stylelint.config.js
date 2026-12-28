// Components read colors from tokens and keep the keyboard focus ring visible.
const COLOR_RULES = {
  'color-no-hex': true,
  'color-named': 'never',
  'function-disallowed-list': ['rgb', 'rgba', 'hsl', 'hsla'],
};

const FOCUS_RING = { outline: ['none', '0'] };

// Components read the semantic and scale tokens only: never a palette key
// (`--color-*`), nor a step the design system has replaced.
const RETIRED_TOKENS = [
  /var\(\s*--color-/,
  /var\(\s*--space-(xs|sm|md|0_5|1_5|5|8)\s*[,)]/,
  /var\(\s*--font-size-/,
  /var\(\s*--(text-2xs|radius-xs)\s*[,)]/,
  /var\(\s*--leading-(2xs|xs|sm|md)\s*[,)]/,
  /var\(\s*--dur-(fast|base)\s*[,)]/,
  /var\(\s*--shadow-(?!overlay)/,
  /var\(\s*--bg-(raised|hover|pressed|selected)\s*[,)]/,
  /var\(\s*--fg-(faint|warning)\s*[,)]/,
  /var\(\s*--st-/,
];

// Type sizes, corners and times come from the scale, never written out in a component.
const FROM_THE_SCALE = {
  'font-size': [/^var\(--text-/, 'inherit'],
  '/^border(-[a-z]+)*-radius$/': [/^(0|var\(--radius-[a-z]+\))( (0|var\(--radius-[a-z]+\)))*$/],
};
const TIMES = { '/^(animation|transition)/': [/\d(ms|s)\b/] };

export default {
  overrides: [
    { files: ['**/*.svelte'], customSyntax: 'postcss-html' },
    // The palette is where color values and the tokens themselves live.
    {
      files: ['src/styles/tokens.css'],
      rules: {
        ...Object.fromEntries(Object.keys(COLOR_RULES).map((name) => [name, null])),
        'declaration-property-value-allowed-list': null,
        'declaration-property-value-disallowed-list': FOCUS_RING,
      },
    },
  ],
  rules: {
    ...COLOR_RULES,
    'declaration-property-value-allowed-list': FROM_THE_SCALE,
    'declaration-property-value-disallowed-list': {
      ...FOCUS_RING,
      ...TIMES,
      '/.*/': RETIRED_TOKENS,
    },
  },
};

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
  /var\(\s*--space-(xs|sm|md)\s*[,)]/,
  /var\(\s*--font-size-/,
  /var\(\s*--shadow-md\s*[,)]/,
];

export default {
  overrides: [
    { files: ['**/*.svelte'], customSyntax: 'postcss-html' },
    // The palette is where color values and the tokens themselves live.
    {
      files: ['src/styles/tokens.css'],
      rules: {
        ...Object.fromEntries(Object.keys(COLOR_RULES).map((name) => [name, null])),
        'declaration-property-value-disallowed-list': FOCUS_RING,
      },
    },
  ],
  rules: {
    ...COLOR_RULES,
    'declaration-property-value-disallowed-list': {
      ...FOCUS_RING,
      '/.*/': RETIRED_TOKENS,
    },
  },
};

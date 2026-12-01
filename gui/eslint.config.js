import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import svelte from 'eslint-plugin-svelte';
import globals from 'globals';
import svelteConfig from './svelte.config.js';
import yagura from './eslint-plugin-yagura.js';
import yaguraFocus from './eslint-plugin-yagura-focus.js';

// Shared type-aware parserOptions applied to both .ts and .svelte files.
const typeAwareParserOptions = {
  projectService: true,
  extraFileExtensions: ['.svelte'],
  tsconfigRootDir: import.meta.dirname,
};

const PRODUCTION_SOURCES = ['src/**/*.ts', 'src/**/*.svelte'];
const TEST_SOURCES = ['**/*.test.ts'];
const LOCAL_PLUGINS = ['eslint-plugin-yagura.js', 'eslint-plugin-yagura-focus.js'];

// Each brand and the one module that may make a value of it. A test's value is never drawn,
// so tests and their fixtures build brands as they need.
const BRANDS = [
  {
    type: 'DisplayLine',
    key: 'displayLineBrand',
    declaredIn: 'src/display/untrusted-text.ts',
    maker: 'src/display/untrusted-text.ts',
  },
  {
    type: 'DisplayBlock',
    key: 'displayBlockBrand',
    declaredIn: 'src/display/untrusted-text.ts',
    maker: 'src/display/untrusted-text.ts',
    multiline: true,
  },
  {
    type: 'UiText',
    key: 'uiTextBrand',
    declaredIn: 'src/display/ui-text.ts',
    maker: 'src/i18n/messages.ts',
  },
];

// UI text is English and lives in i18n/messages-en.ts; comments are not UI text.
const JAPANESE = '[\\u3040-\\u30ff\\u4e00-\\u9fff]';
const JAPANESE_MESSAGE = 'UI text is English; put it in i18n/messages-en.ts.';
const NO_JAPANESE_TEXT = [
  { selector: `Literal[value=/${JAPANESE}/]`, message: JAPANESE_MESSAGE },
  { selector: `TemplateElement[value.raw=/${JAPANESE}/]`, message: JAPANESE_MESSAGE },
  { selector: `SvelteText[value=/${JAPANESE}/]`, message: JAPANESE_MESSAGE },
  { selector: `SvelteLiteral[value=/${JAPANESE}/]`, message: JAPANESE_MESSAGE },
];

// Shortcuts are dispatched from one window-level keydown listener, which the app shell owns.
const GLOBAL_KEYDOWN_MESSAGE = 'AppShell.svelte owns the one window-level keydown listener.';
const SPECIAL_WINDOW_ELEMENT =
  "SvelteElement[kind='special'][name.name=/^svelte:(window|document|body)$/]";
const NO_GLOBAL_KEYDOWN = [
  {
    selector:
      "CallExpression[callee.object.name=/^(window|document)$/][callee.property.name='addEventListener'][arguments.0.value='keydown']",
    message: GLOBAL_KEYDOWN_MESSAGE,
  },
  {
    selector: `${SPECIAL_WINDOW_ELEMENT} SvelteDirective[kind='EventHandler'][key.name.name='keydown']`,
    message: GLOBAL_KEYDOWN_MESSAGE,
  },
  {
    selector: `${SPECIAL_WINDOW_ELEMENT} SvelteAttribute[key.name='onkeydown']`,
    message: GLOBAL_KEYDOWN_MESSAGE,
  },
];

// Visible text and accessible names come from ui-messages, so every locale reaches them.
const NO_LITERAL_MARKUP_TEXT = [
  {
    selector: 'SvelteText[value=/[A-Za-z]/]:not(SvelteStyleElement > SvelteText)',
    message: 'Take visible text from ui-messages.',
  },
  {
    selector:
      'SvelteAttribute[key.name=/^(aria-label|title|placeholder|alt)$/] > SvelteLiteral[value=/[A-Za-z]/]',
    message: 'Take accessible names from ui-messages.',
  },
];

// Theme resolution treats every vendor the same; vendor names are data, not code.
const VENDOR_NAMES = '/claude|codex|gemini|grok|copilot|anthropic|openai/i';
const VENDOR_MESSAGE = 'Theme resolution must not special-case a vendor.';
const NO_VENDOR_NAMES = [
  { selector: `Identifier[name=${VENDOR_NAMES}]`, message: VENDOR_MESSAGE },
  { selector: `Literal[value=${VENDOR_NAMES}]`, message: VENDOR_MESSAGE },
  { selector: `TemplateElement[value.raw=${VENDOR_NAMES}]`, message: VENDOR_MESSAGE },
];

// A button named by aria-label alone shows no tooltip; IconButton derives both from one label.
const NO_BARE_LABELLED_BUTTON = [
  {
    selector:
      "SvelteStartTag[parent.kind='html'][parent.name.name='button']:has(> SvelteAttribute[key.name='aria-label'])",
    message:
      'Use IconButton: it takes one required label and sets aria-label and the tooltip from it.',
  },
  // Button text comes from the i18n messages through `{...}`, so a button with none shows only an icon.
  {
    selector:
      "SvelteElement[kind='html'][name.name='button']:not(:has(SvelteMustacheTag:not(SvelteStartTag SvelteMustacheTag)))",
    message:
      'Use IconButton: a button with no text shows only an icon, and needs a label and a tooltip.',
  },
];

// A `title` attribute is not read by keyboard users and would make a second tooltip mechanism.
const NO_TITLE_ATTRIBUTE = [
  {
    selector: "SvelteStartTag[parent.kind='html'] > SvelteAttribute[key.name='title']",
    message:
      'Use the tooltip action, or visible text or aria-describedby: a title attribute is not read from the keyboard.',
  },
];

// `disabled` drops the focus of a control the moment it cannot act, and its reason with it.
// Only an `option` and a radio keep it: the browser skips those within their group. A select
// stays pressable while a save is in flight, and the change it makes is taken as an edit.
const NO_DISABLED_CONTROL_MESSAGE =
  'A control that cannot act keeps its focus: use aria-disabled and tie its reason with aria-describedby, not disabled.';
const DISABLED_ATTRIBUTE =
  ":matches(SvelteAttribute, SvelteShorthandAttribute)[key.name='disabled']";
const RADIO_TYPE = "SvelteAttribute[key.name='type'][value.0.value='radio']";
const NO_DISABLED_CONTROL = [
  {
    selector: `SvelteStartTag[parent.kind='html'][parent.name.name=/^(button|fieldset|select|textarea)$/] > ${DISABLED_ATTRIBUTE}`,
    message: NO_DISABLED_CONTROL_MESSAGE,
  },
  {
    selector: `SvelteStartTag[parent.kind='html'][parent.name.name='input']:not(:has(> ${RADIO_TYPE})) > ${DISABLED_ATTRIBUTE}`,
    message: NO_DISABLED_CONTROL_MESSAGE,
  },
];

// What is typed here is read by a machine (mentions, commands, paths, names), and macOS WebKit
// rewrites quotes, dashes and words as they are typed unless spellcheck is off for the field.
const NO_TEXT_SUBSTITUTION_MESSAGE =
  'Set spellcheck="false" on a text field: macOS rewrites quotes and words typed into it.';
const SPELLCHECK_OFF = "SvelteAttribute[key.name='spellcheck'][value.0.value='false']";
const NON_TEXT_INPUT =
  "SvelteAttribute[key.name='type'][value.0.value=/^(checkbox|radio|range|color|file|button|submit|reset|hidden)$/]";
const NO_TEXT_SUBSTITUTION = [
  {
    selector: `SvelteStartTag[parent.kind='html'][parent.name.name='textarea']:not(:has(> ${SPELLCHECK_OFF}))`,
    message: NO_TEXT_SUBSTITUTION_MESSAGE,
  },
  {
    selector: `SvelteStartTag[parent.kind='html'][parent.name.name='input']:not(:has(> ${NON_TEXT_INPUT})):not(:has(> ${SPELLCHECK_OFF}))`,
    message: NO_TEXT_SUBSTITUTION_MESSAGE,
  },
];

const DISPLAY_ONLY_IMPORTS = '(^|/)(ipc|stores)/|^@tauri-apps/';

// Only ui-messages.ts reads the locale resources, so every caller gets the active locale.
const LOCALE_READER = 'src/ui-messages.ts';
const LOCALE_RESOURCES = 'src/i18n/**';
const NO_LOCALE_RESOURCES = {
  regex: '(^|/)i18n(/|$)',
  message: 'Read UI text through ui-messages.ts.',
};

// A command reaching the daemon fails with the core's structured failure only through the
// door that narrows it, so the bridge itself is called from that one module.
const COMMAND_DOORS = 'src/ipc/command-invoke.ts';
const DIRECT_INVOKE_MESSAGE =
  'Call a command through ipc/command-invoke.ts, which owns the invoke bridge.';
// The package root re-exports `core`, so it is a second way to the bridge.
const NO_DIRECT_INVOKE = [
  { name: '@tauri-apps/api/core', importNames: ['invoke'], message: DIRECT_INVOKE_MESSAGE },
  { name: '@tauri-apps/api', importNames: ['core'], message: DIRECT_INVOKE_MESSAGE },
];
// no-restricted-imports sees only static imports.
const INVOKE_MODULES = '/^@tauri-apps[/]api([/]core)?$/';
const NO_DYNAMIC_INVOKE = [
  {
    selector: `ImportExpression[source.value=${INVOKE_MODULES}]`,
    message: DIRECT_INVOKE_MESSAGE,
  },
  {
    selector: `ImportExpression[source.quasis.0.value.cooked=${INVOKE_MODULES}]`,
    message: DIRECT_INVOKE_MESSAGE,
  },
];

const COMMAND_DOOR_SYNTAX = [
  ...NO_JAPANESE_TEXT,
  ...NO_GLOBAL_KEYDOWN,
  ...NO_BARE_LABELLED_BUTTON,
  ...NO_TEXT_SUBSTITUTION,
  ...NO_TITLE_ATTRIBUTE,
];
const SOURCE_SYNTAX = [...COMMAND_DOOR_SYNTAX, ...NO_DYNAMIC_INVOKE];

/**
 * The display guards. Text reaches the DOM only through the template: yagura/display-text
 * checks what it shows and svelte/no-at-html-tags refuses `{@html}`, while script writes and
 * hands the DOM no text (yagura/no-text-outside-template). The brand rules keep a brand from
 * being claimed for text no maker prepared, and the `any` rules keep a value from passing
 * them untyped.
 *
 * The block comes last, so no earlier block can loosen a guard. A guard that takes options
 * spells them out: an entry of a severity alone keeps the options an earlier block gave.
 */
export const DISPLAY_GUARDS = {
  name: 'yagura/display-guards',
  files: PRODUCTION_SOURCES,
  ignores: [...TEST_SOURCES, 'src/test-utils/**'],
  plugins: { yagura },
  rules: {
    'yagura/no-brand-forging': ['error', { brands: BRANDS }],
    'yagura/display-text': ['error', { brands: BRANDS }],
    'yagura/no-text-outside-template': ['error'],
    'svelte/no-at-html-tags': ['error'],
    // A silenced type error is a brand claimed with no check, whatever the reason given.
    '@typescript-eslint/ban-ts-comment': [
      'error',
      { 'ts-expect-error': true, 'ts-ignore': true, 'ts-nocheck': true, 'ts-check': false },
    ],
    '@typescript-eslint/no-unsafe-assignment': ['error'],
    '@typescript-eslint/no-unsafe-argument': ['error'],
    '@typescript-eslint/no-unsafe-return': ['error'],
    '@typescript-eslint/no-unsafe-call': ['error'],
    '@typescript-eslint/no-unsafe-member-access': ['error', { allowOptionalChaining: false }],
    '@typescript-eslint/no-explicit-any': ['error', { fixToUnknown: false, ignoreRestArgs: false }],
    // A method signature is checked both ways; a function-valued property is held to its parameter types.
    '@typescript-eslint/method-signature-style': ['error', 'property'],
  },
};

export default [
  js.configs.recommended,
  ...tseslint.configs.recommendedTypeChecked,
  // Must stay after the typescript-eslint base, which assigns the TS parser to every file.
  ...svelte.configs.recommended,
  {
    languageOptions: {
      globals: {
        ...globals.browser,
        ...globals.node,
        ...globals.es2021,
      },
    },
  },
  {
    files: ['**/*.ts'],
    languageOptions: {
      parserOptions: { ...typeAwareParserOptions },
    },
  },
  {
    files: ['**/*.svelte'],
    languageOptions: {
      parserOptions: {
        parser: tseslint.parser,
        ...typeAwareParserOptions,
        svelteConfig,
      },
    },
  },
  {
    // The local plugins are plain JavaScript with no types to read; their own lint keeps the rest.
    ...tseslint.configs.disableTypeChecked,
    files: LOCAL_PLUGINS,
  },
  {
    // The focus keeper sees a DOM change only through a legacy component's update, so no
    // signal may come from anywhere else.
    files: ['src/**/*.ts', 'src/**/*.svelte'],
    plugins: { 'yagura-focus': yaguraFocus },
    rules: {
      'yagura-focus/no-outside-signals': 'error',
      'yagura-focus/runes-const': 'error',
      'yagura-focus/no-await-block': 'error',
      'yagura-focus/no-outro': 'error',
      // It recommends the outside signals refused above.
      'svelte/prefer-svelte-reactivity': 'off',
    },
  },
  {
    // The lint cases are fixtures the boundary test lints; the app never draws them.
    files: ['src/**/*.svelte'],
    ignores: ['src/lint-cases/**'],
    plugins: { 'yagura-focus': yaguraFocus },
    rules: {
      'yagura-focus/keep-focus': 'error',
      'yagura-focus/read-only-props': 'error',
    },
  },
  {
    files: ['**/*.ts', '**/*.svelte'],
    rules: {
      // svelte-check reads a component's `$$Props` by that name.
      '@typescript-eslint/no-unused-vars': [
        'error',
        { argsIgnorePattern: '^_', varsIgnorePattern: '^\\$\\$Props$' },
      ],
      '@typescript-eslint/no-non-null-assertion': 'error',
      // An angle-bracket assertion carries no `as`, so the IPC boundary scan cannot see one.
      '@typescript-eslint/consistent-type-assertions': [
        'error',
        { assertionStyle: 'as', objectLiteralTypeAssertions: 'allow' },
      ],
    },
  },
  {
    // A later block's no-restricted-syntax replaces an earlier one for the same file, so each
    // narrower block below repeats the selectors of the wider ones.
    files: PRODUCTION_SOURCES,
    ignores: TEST_SOURCES,
    rules: {
      'no-restricted-syntax': ['error', ...SOURCE_SYNTAX],
    },
  },
  {
    files: [COMMAND_DOORS],
    rules: {
      'no-restricted-syntax': ['error', ...COMMAND_DOOR_SYNTAX],
    },
  },
  {
    files: ['src/**/*.svelte'],
    ignores: ['src/shell/AppShell.svelte'],
    rules: {
      'no-restricted-syntax': [
        'error',
        ...SOURCE_SYNTAX,
        ...NO_LITERAL_MARKUP_TEXT,
        ...NO_DISABLED_CONTROL,
      ],
    },
  },
  {
    files: ['src/shell/AppShell.svelte'],
    rules: {
      'no-restricted-syntax': [
        'error',
        ...NO_JAPANESE_TEXT,
        ...NO_BARE_LABELLED_BUTTON,
        ...NO_TEXT_SUBSTITUTION,
        ...NO_TITLE_ATTRIBUTE,
        ...NO_DYNAMIC_INVOKE,
        ...NO_LITERAL_MARKUP_TEXT,
        ...NO_DISABLED_CONTROL,
      ],
    },
  },
  {
    files: ['src/theme/theme-resolve.ts'],
    rules: {
      'no-restricted-syntax': ['error', ...SOURCE_SYNTAX, ...NO_VENDOR_NAMES],
    },
  },
  // A later block's no-restricted-imports replaces an earlier one for the same file, so the two
  // restrictions below are combined per file rather than given a block each.
  {
    files: PRODUCTION_SOURCES,
    ignores: [...TEST_SOURCES, LOCALE_READER, LOCALE_RESOURCES, COMMAND_DOORS],
    rules: {
      'no-restricted-imports': [
        'error',
        { paths: NO_DIRECT_INVOKE, patterns: [NO_LOCALE_RESOURCES] },
      ],
    },
  },
  {
    files: [LOCALE_READER, LOCALE_RESOURCES],
    ignores: TEST_SOURCES,
    rules: {
      'no-restricted-imports': ['error', { paths: NO_DIRECT_INVOKE }],
    },
  },
  {
    files: [COMMAND_DOORS],
    rules: {
      'no-restricted-imports': ['error', { patterns: [NO_LOCALE_RESOURCES] }],
    },
  },
  {
    // Display-only parts read props and call back; the shell owns IPC and stores.
    // `display/` holds the text preparation they draw through, so it is one of them.
    // `keymap/action-availability.ts` is the judgment those parts and the runner share, so it
    // reads no IPC or store either. `command-picker/` builds the picker's rows from what it is
    // handed, so it is measured without IPC or stores. `notices/` decides what the app
    // says from state it is handed, so it reads neither either.
    files: [
      'src/command-picker/**/*.ts',
      'src/components/**/*.{ts,svelte}',
      'src/display/**/*.ts',
      'src/keymap/action-availability.ts',
      'src/notices/**/*.ts',
    ],
    ignores: [...TEST_SOURCES, 'src/components/TerminalPane.svelte'],
    rules: {
      '@typescript-eslint/no-restricted-imports': [
        'error',
        {
          patterns: [
            {
              regex: DISPLAY_ONLY_IMPORTS,
              allowTypeImports: true,
              message:
                'A display-only part reads props and calls back; the shell owns IPC and stores.',
            },
          ],
        },
      ],
    },
  },
  {
    // The terminal pane reads and writes the clipboard itself; nothing else outside the shell.
    files: ['src/components/TerminalPane.svelte'],
    rules: {
      '@typescript-eslint/no-restricted-imports': [
        'error',
        {
          patterns: [
            {
              regex: '(^|/)(ipc/(?!clipboard$)|stores/)|^@tauri-apps/',
              allowTypeImports: true,
              message: 'The terminal pane may import only ipc/clipboard from the shell side.',
            },
          ],
        },
      ],
    },
  },
  {
    // The approval dialog never moves focus, so a keystroke meant elsewhere cannot decide a request.
    files: ['src/components/ApprovalDialog.svelte'],
    rules: {
      'no-restricted-properties': [
        'error',
        { property: 'focus', message: 'The approval dialog must not take focus.' },
      ],
    },
  },
  {
    // Collapsed rooms are session state; they must not survive a restart.
    files: ['src/sidebar/collapsed-rooms.ts'],
    rules: {
      'no-restricted-globals': ['error', 'localStorage', 'sessionStorage'],
      'no-restricted-properties': [
        'error',
        { object: 'window', property: 'localStorage' },
        { object: 'window', property: 'sessionStorage' },
        { object: 'globalThis', property: 'localStorage' },
        { object: 'globalThis', property: 'sessionStorage' },
      ],
    },
  },
  {
    // The modules that read values arriving from the Tauri core.
    files: [
      'src/ipc/session-boundary.ts',
      'src/ipc/session-client.ts',
      'src/ipc/plan-boundary.ts',
      'src/ipc/ticket-boundary.ts',
      'src/ipc/model-boundary.ts',
      'src/ipc/mcp-registration-boundary.ts',
      'src/ipc/profile-detail-boundary.ts',
    ],
    rules: {
      'no-restricted-syntax': [
        'error',
        {
          selector: 'BinaryExpression[operator="in"]',
          message:
            'The `in` operator in an expression answers for the prototype chain, and narrowing by it makes the following read type-check. Ask an untrusted record for a field with readOwnField or ownEntries instead.',
        },
        ...SOURCE_SYNTAX,
      ],
    },
  },
  DISPLAY_GUARDS,
  {
    ignores: [
      'dist/**',
      'scripts/**',
      'src-tauri/target/**',
      'src-tauri/target-*/**',
      'vite.config.ts',
      'svelte.config.js',
      'eslint.config.js',
      'stylelint.config.js',
    ],
  },
];

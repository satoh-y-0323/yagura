/**
 * The gui's focus rules. The one keeper writes focus down before the first DOM
 * change of a flush only if every signal a template reads goes through some
 * legacy component's update; these rules keep each source of a signal that
 * does not from reaching the components.
 */

const KEEPER_MODULE = /(^|\/)focus-keeper$/;
const KEEPER_CALLS = new Set(['keepFocus', 'installFocusKeeper']);

const RUNES = /^\$(state|derived|effect|props|bindable|inspect|host)$/;
const OUTSIDE_SIGNAL_MODULES = /^svelte\/(reactivity|internal)(\/|$)|\.svelte\.[jt]s$/;

function isModuleScript(script) {
  return script.startTag.attributes.some(
    (attribute) =>
      (attribute.type === 'SvelteAttribute' &&
        attribute.key.name === 'context' &&
        attribute.value.some((part) => part.type === 'SvelteLiteral' && part.value === 'module')) ||
      ((attribute.type === 'SvelteAttribute' || attribute.type === 'SvelteShorthandAttribute') &&
        attribute.key.name === 'module')
  );
}

/** Local names bound to the keeper's registering functions by a static import. */
function keeperBindings(program) {
  const names = new Set();
  for (const statement of program.body) {
    const declarations = statement.type === 'SvelteScriptElement' ? statement.body : [statement];
    for (const declaration of declarations) {
      if (
        declaration.type !== 'ImportDeclaration' ||
        !KEEPER_MODULE.test(declaration.source.value)
      ) {
        continue;
      }
      for (const specifier of declaration.specifiers) {
        if (
          specifier.type === 'ImportSpecifier' &&
          specifier.importKind !== 'type' &&
          specifier.imported.type === 'Identifier' &&
          KEEPER_CALLS.has(specifier.imported.name)
        ) {
          names.add(specifier.local.name);
        }
      }
    }
  }
  return names;
}

function keeperCall(statement) {
  if (statement.type === 'ExpressionStatement') {
    return statement.expression;
  }
  if (statement.type === 'VariableDeclaration' && statement.declarations.length === 1) {
    return statement.declarations[0].init;
  }
  return null;
}

/** @type {import('eslint').Rule.RuleModule} */
const keepFocus = {
  meta: {
    type: 'problem',
    docs: {
      description:
        'A component with an instance script registers the focus keeper on its own updates, whatever state it holds.',
    },
    schema: [],
    messages: {
      missing:
        'Call keepFocus() from components/focus-keeper at the top of the instance script: the keeper must write focus down before any update of this component changes the DOM.',
    },
  },
  create(context) {
    return {
      Program(program) {
        const instance = program.body.find(
          (node) => node.type === 'SvelteScriptElement' && !isModuleScript(node)
        );
        if (instance === undefined) {
          return;
        }
        const bound = keeperBindings(program);
        const registers = instance.body.some((statement) => {
          const call = keeperCall(statement);
          return (
            call?.type === 'CallExpression' &&
            call.callee.type === 'Identifier' &&
            bound.has(call.callee.name)
          );
        });
        if (!registers) {
          context.report({ node: instance.startTag, messageId: 'missing' });
        }
      },
    };
  },
};

/** @type {import('eslint').Rule.RuleModule} */
const noOutsideSignals = {
  meta: {
    type: 'problem',
    docs: {
      description:
        'No signal made outside a legacy component: no runes, and no import of svelte/reactivity, svelte/internal or a .svelte.js/.svelte.ts module.',
    },
    schema: [],
    messages: {
      rune: 'Runes are not used here: a component keeps focus through its legacy update hooks, which a runes component does not have.',
      module:
        'A signal from this module changes the DOM without any component update, so the focus keeper never writes focus down before it.',
    },
  },
  create(context) {
    const isSvelte = context.filename.endsWith('.svelte');
    const checkSource = (node, source) => {
      const value =
        source?.type === 'Literal'
          ? source.value
          : source?.type === 'TemplateLiteral' && source.expressions.length === 0
            ? source.quasis[0].value.cooked
            : null;
      if (typeof value === 'string' && OUTSIDE_SIGNAL_MODULES.test(value)) {
        context.report({ node, messageId: 'module' });
      }
    };
    return {
      ImportDeclaration: (node) => checkSource(node, node.source),
      ExportNamedDeclaration: (node) => checkSource(node, node.source),
      ExportAllDeclaration: (node) => checkSource(node, node.source),
      ImportExpression: (node) => checkSource(node, node.source),
      CallExpression(node) {
        if (!isSvelte) {
          return;
        }
        const callee = node.callee.type === 'MemberExpression' ? node.callee.object : node.callee;
        if (callee.type === 'Identifier' && RUNES.test(callee.name)) {
          context.report({ node, messageId: 'rune' });
        }
      },
      // A component can turn runes mode on without calling a rune.
      "SvelteElement[kind='special'][name.name='svelte:options'] > SvelteStartTag > SvelteAttribute[key.name='runes']"(
        node
      ) {
        const [value] = node.value;
        const off =
          value?.type === 'SvelteMustacheTag' &&
          value.expression.type === 'Literal' &&
          value.expression.value === false;
        if (!off) {
          context.report({ node, messageId: 'rune' });
        }
      },
    };
  },
};

/** @type {import('eslint').Rule.RuleModule} */
const noAwaitBlock = {
  meta: {
    type: 'problem',
    docs: { description: 'No {#await} block.' },
    schema: [],
    messages: {
      await:
        'Settle the promise in script and keep the result in component state: an {#await} block changes the DOM without any component update.',
    },
  },
  create(context) {
    return {
      SvelteAwaitBlock(node) {
        context.report({ node, messageId: 'await' });
      },
    };
  },
};

/** @type {import('eslint').Rule.RuleModule} */
const noOutro = {
  meta: {
    type: 'problem',
    docs: { description: 'No out: or transition: directive.' },
    schema: [],
    messages: {
      outro:
        'An outro keeps the leaving element, and the focus in it, after the update that removed it, so the keeper compares too early.',
    },
  },
  create(context) {
    return {
      SvelteDirective(node) {
        if (node.kind === 'Transition' && node.outro) {
          context.report({ node, messageId: 'outro' });
        }
      },
    };
  },
};

export default {
  meta: { name: 'eslint-plugin-yagura-focus' },
  rules: {
    'keep-focus': keepFocus,
    'no-outside-signals': noOutsideSignals,
    'no-await-block': noAwaitBlock,
    'no-outro': noOutro,
  },
};

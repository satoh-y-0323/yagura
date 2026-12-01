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

const WRAPPERS = new Set([
  'TSNonNullExpression',
  'TSAsExpression',
  'TSSatisfiesExpression',
  'TSTypeAssertion',
  'ChainExpression',
]);

/** The identifier a member chain such as `x.y[z]!.w` starts from. */
function rootIdentifier(node) {
  let current = node;
  while (current) {
    if (current.type === 'Identifier') {
      return current;
    }
    if (current.type === 'MemberExpression') {
      current = current.object;
    } else if (WRAPPERS.has(current.type)) {
      current = current.expression;
    } else {
      return null;
    }
  }
  return null;
}

/** Whether `node` is the place an assignment, update, `delete` or loop head writes to. */
function isWriteTarget(node) {
  let child = node;
  let parent = child.parent;
  while (parent) {
    switch (parent.type) {
      case 'AssignmentExpression':
        return parent.left === child;
      case 'UpdateExpression':
        return true;
      case 'UnaryExpression':
        return parent.operator === 'delete';
      case 'ForInStatement':
      case 'ForOfStatement':
        return parent.left === child;
      case 'ArrayPattern':
      case 'ObjectPattern':
      case 'RestElement':
        break;
      case 'Property':
        if (parent.value !== child || parent.parent?.type !== 'ObjectPattern') {
          return false;
        }
        break;
      case 'AssignmentPattern':
        if (parent.left !== child) {
          return false;
        }
        break;
      default:
        if (!WRAPPERS.has(parent.type)) {
          return false;
        }
    }
    child = parent;
    parent = child.parent;
  }
  return false;
}

/** Whether a reference writes a member of its variable, as `x.y = …` or `x.y++` does. */
function writesMember(identifier) {
  let node = identifier;
  let wrote = false;
  while (
    node.parent &&
    ((node.parent.type === 'MemberExpression' && node.parent.object === node) ||
      WRAPPERS.has(node.parent.type))
  ) {
    node = node.parent;
    wrote ||= node.type === 'MemberExpression';
  }
  return wrote && isWriteTarget(node);
}

function within(node, outer) {
  return outer.range[0] <= node.range[0] && node.range[1] <= outer.range[1];
}

/** @type {import('eslint').Rule.RuleModule} */
const readOnlyProps = {
  meta: {
    type: 'problem',
    docs: {
      description:
        'A component never writes its own `export let`: no assignment, update, member assignment or bind other than bind:this, and a bind:this target is not read in the markup.',
    },
    schema: [],
    messages: {
      write:
        "Do not write the prop '{{name}}' here; ask the parent through a callback. A prop the parent does not bind keeps the written value in a signal the focus keeper never reads.",
      bind: "Do not bind the prop '{{name}}' to a child; pass it down and take changes back through a callback.",
      readBound:
        "Do not read '{{name}}' in the markup: it is a prop bound to an element, so the element written into it would change the DOM outside the focus keeper.",
      item: "Do not write or bind '{{name}}': it is an {#each} item drawn from a prop, so writing it writes the prop.",
    },
  },
  create(context) {
    const sourceCode = context.sourceCode;
    const props = new Set();
    const bindings = [];
    const eachBlocks = [];
    const scripts = [];

    return {
      SvelteScriptElement(node) {
        scripts.push(node);
        if (isModuleScript(node)) {
          return;
        }
        for (const statement of node.body) {
          if (statement.type !== 'ExportNamedDeclaration') {
            continue;
          }
          const { declaration } = statement;
          if (declaration?.type === 'VariableDeclaration' && declaration.kind !== 'const') {
            for (const variable of sourceCode.getDeclaredVariables(declaration)) {
              props.add(variable);
            }
          }
          for (const specifier of statement.specifiers ?? []) {
            if (specifier.local.type !== 'Identifier') {
              continue;
            }
            const variable = sourceCode
              .getScope(specifier)
              .references.find((reference) => reference.identifier === specifier.local)?.resolved;
            const definition = variable?.defs[0];
            if (definition?.type === 'Variable' && definition.parent.kind !== 'const') {
              props.add(variable);
            }
          }
        }
      },
      "SvelteDirective[kind='Binding']"(node) {
        bindings.push(node);
      },
      SvelteEachBlock(node) {
        eachBlocks.push(node);
      },
      'Program:exit'() {
        if (props.size === 0) {
          return;
        }
        // Svelte writes the source of an {#each} back when its item is written,
        // so an item read from a prop, at any depth, is written as the prop.
        const items = new Set();
        const allVariables = sourceCode.scopeManager.scopes.flatMap((scope) => scope.variables);
        const readsTracked = (expression) =>
          [...props, ...items].some((variable) =>
            variable.references.some((reference) => within(reference.identifier, expression))
          );
        for (let grew = true; grew;) {
          grew = false;
          for (const block of eachBlocks) {
            if (!block.context || !readsTracked(block.expression)) {
              continue;
            }
            for (const variable of allVariables) {
              if (
                !items.has(variable) &&
                variable.identifiers.some((identifier) => within(identifier, block.context))
              ) {
                items.add(variable);
                grew = true;
              }
            }
          }
        }

        const trackedOf = (identifier) => {
          const resolved = sourceCode
            .getScope(identifier)
            .references.find((candidate) => candidate.identifier === identifier)?.resolved;
          return resolved && (props.has(resolved) || items.has(resolved)) ? resolved : null;
        };

        const boundIdentifiers = new Set();
        const boundToElement = new Set();
        for (const directive of bindings) {
          const expression = directive.expression;
          if (!expression || expression.type === 'SvelteFunctionBindingsExpression') {
            continue;
          }
          const root = rootIdentifier(expression);
          const variable = root && trackedOf(root);
          if (!variable) {
            continue;
          }
          boundIdentifiers.add(root);
          const toElement = directive.key.name.name === 'this';
          if (items.has(variable)) {
            context.report({ node: directive, messageId: 'item', data: { name: variable.name } });
          } else if (toElement && expression === root) {
            boundToElement.add(variable);
          } else {
            context.report({
              node: directive,
              messageId: toElement ? 'write' : 'bind',
              data: { name: variable.name },
            });
          }
        }

        for (const variable of [...props, ...items]) {
          for (const reference of variable.references) {
            const identifier = reference.identifier;
            if (
              // The parser models the parent's write of a prop as a virtual reference.
              reference.svelteVirtualReference ||
              variable.identifiers.includes(identifier) ||
              boundIdentifiers.has(identifier)
            ) {
              continue;
            }
            if (reference.isWrite() || writesMember(identifier)) {
              context.report({
                node: identifier,
                messageId: items.has(variable) ? 'item' : 'write',
                data: { name: variable.name },
              });
            } else if (
              boundToElement.has(variable) &&
              !scripts.some((s) => within(identifier, s))
            ) {
              context.report({
                node: identifier,
                messageId: 'readBound',
                data: { name: variable.name },
              });
            }
          }
        }
      },
    };
  },
};

export default {
  meta: { name: 'eslint-plugin-yagura-focus' },
  rules: {
    'keep-focus': keepFocus,
    'read-only-props': readOnlyProps,
    'no-outside-signals': noOutsideSignals,
    'no-await-block': noAwaitBlock,
    'no-outro': noOutro,
  },
};

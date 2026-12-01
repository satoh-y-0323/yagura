/**
 * The gui's focus rules. The one keeper writes focus down before the first DOM
 * change of a flush only if every signal a template reads goes through some
 * legacy component's update; these rules keep each source of a signal that
 * does not from reaching the components.
 */

const KEEPER_MODULE = /(^|\/)focus-keeper$/;
const KEEPER_CALLS = new Set(['keepFocus', 'installFocusKeeper']);

const RUNES = /^\$(state|derived|effect|props|bindable|inspect|host)$/;
const RUNE_NAMES = ['$state', '$derived', '$effect', '$props', '$bindable', '$inspect', '$host'];
const OUTSIDE_SIGNAL_MODULES = /^svelte\/(reactivity|internal)(\/|$)|\.svelte\.[jt]s$/;
const STORE_MODULE = /^svelte\/store$/;
const STORE_SIGNAL_MAKERS = new Set(['fromStore', 'toStore']);
const FUNCTIONS = new Set(['ArrowFunctionExpression', 'FunctionExpression', 'FunctionDeclaration']);

const WRAPPERS = new Set([
  'TSNonNullExpression',
  'TSAsExpression',
  'TSSatisfiesExpression',
  'TSTypeAssertion',
  'ChainExpression',
]);

/** The `runes` attribute of `<svelte:options>`, if the component has one. */
function runesOption(program) {
  for (const node of program.body) {
    if (node.type !== 'SvelteElement' || node.name.name !== 'svelte:options') {
      continue;
    }
    const attribute = node.startTag.attributes.find(
      (candidate) => candidate.type === 'SvelteAttribute' && candidate.key.name === 'runes'
    );
    if (attribute !== undefined) {
      return attribute;
    }
  }
  return null;
}

function isRunesOff(attribute) {
  const [value] = attribute.value;
  return (
    value?.type === 'SvelteMustacheTag' &&
    value.expression.type === 'Literal' &&
    value.expression.value === false
  );
}

function hasTopLevelAwait(sourceCode) {
  const pending = [sourceCode.ast];
  while (pending.length > 0) {
    const node = pending.pop();
    if (node.type === 'AwaitExpression') {
      return true;
    }
    if (FUNCTIONS.has(node.type)) {
      continue;
    }
    for (const key of sourceCode.visitorKeys[node.type] ?? []) {
      const child = node[key];
      for (const item of Array.isArray(child) ? child : [child]) {
        if (item && typeof item.type === 'string') {
          pending.push(item);
        }
      }
    }
  }
  return false;
}

const runesModes = new WeakMap();

/**
 * Whether Svelte compiles this component in runes mode: `<svelte:options runes>` decides,
 * and without it any rune name or an `await` outside every function turns runes on.
 */
function isRunesComponent(sourceCode) {
  const program = sourceCode.ast;
  if (runesModes.has(program)) {
    return runesModes.get(program);
  }
  const option = runesOption(program);
  const globalScope = sourceCode.scopeManager.globalScope;
  const runes =
    option !== null
      ? !isRunesOff(option)
      : RUNE_NAMES.some(
          (name) =>
            (globalScope.set.get(name)?.references.length ?? 0) > 0 ||
            globalScope.through.some((reference) => reference.identifier.name === name)
        ) || hasTopLevelAwait(sourceCode);
  runesModes.set(program, runes);
  return runes;
}

/** The `$props()`, `$derived(…)` or `$derived.by(…)` call `identifier` is the callee of, if any. */
function signalFreeRuneCall(identifier) {
  const parent = identifier.parent;
  if (identifier.name === '$props' || identifier.name === '$derived') {
    if (parent?.type === 'CallExpression' && parent.callee === identifier) {
      return parent;
    }
  }
  if (
    identifier.name === '$derived' &&
    parent?.type === 'MemberExpression' &&
    parent.object === identifier &&
    !parent.computed &&
    parent.property.type === 'Identifier' &&
    parent.property.name === 'by' &&
    parent.parent?.type === 'CallExpression' &&
    parent.parent.callee === parent
  ) {
    return parent.parent;
  }
  return null;
}

/** The node a call is the value of once TypeScript wrappers such as `as` are passed. */
function unwrapped(node) {
  let current = node;
  while (current.parent && WRAPPERS.has(current.parent.type)) {
    current = current.parent;
  }
  return current;
}

/** Whether `expression`, past TypeScript wrappers, is a `$props()` call. */
function isPropsCall(expression) {
  let current = expression;
  while (current && WRAPPERS.has(current.type)) {
    current = current.expression;
  }
  return (
    current?.type === 'CallExpression' &&
    current.callee.type === 'Identifier' &&
    current.callee.name === '$props'
  );
}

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

/** The import specifiers that bind the keeper's registering functions. */
function keeperBindings(program) {
  const specifiers = [];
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
          specifiers.push(specifier);
        }
      }
    }
  }
  return specifiers;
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
        'A legacy component with an instance script registers the focus keeper on its own updates, whatever state it holds; a runes component never touches the keeper.',
    },
    schema: [],
    messages: {
      missing:
        'Call keepFocus() from components/focus-keeper at the top of the instance script: the keeper must write focus down before any update of this component changes the DOM.',
      runes:
        "Do not use '{{name}}' in a runes component: Svelte throws at its beforeUpdate there, and outside every screen root keepFocus() returns first, so the error would only show inside one.",
    },
  },
  create(context) {
    const sourceCode = context.sourceCode;
    return {
      Program(program) {
        const specifiers = keeperBindings(program);
        if (isRunesComponent(sourceCode)) {
          for (const specifier of specifiers) {
            for (const variable of sourceCode.getDeclaredVariables(specifier)) {
              for (const reference of variable.references) {
                context.report({
                  node: reference.identifier,
                  messageId: 'runes',
                  data: { name: specifier.imported.name },
                });
              }
            }
          }
          return;
        }
        const instance = program.body.find(
          (node) => node.type === 'SvelteScriptElement' && !isModuleScript(node)
        );
        if (instance === undefined) {
          return;
        }
        const bound = new Set(specifiers.map((specifier) => specifier.local.name));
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
        'No signal made outside a legacy component: no runes in a legacy component, only $props() and $derived in a runes component and no store there, and no import of svelte/reactivity, svelte/internal, a .svelte.js/.svelte.ts module or the fromStore/toStore of svelte/store.',
    },
    schema: [],
    messages: {
      rune: 'Runes are not used here: a component keeps focus through its legacy update hooks, which a runes component does not have.',
      runesRune:
        'A runes component holds no signal of its own, so only $props() and $derived(…) are used here: every signal its markup reads then comes from a legacy component.',
      subscription:
        "Do not read '{{name}}' in a runes component: a store it subscribes to is a signal no legacy component's update collects, so the focus keeper never writes focus down before it changes the DOM.",
      module:
        'A signal from this module changes the DOM without any component update, so the focus keeper never writes focus down before it.',
      storeSignal:
        "Do not use '{{name}}' from svelte/store: fromStore and toStore make a signal or effect outside every legacy component, which changes the DOM without any component update.",
    },
  },
  create(context) {
    const sourceCode = context.sourceCode;
    const isSvelte = context.filename.endsWith('.svelte');
    const runes = isSvelte && isRunesComponent(sourceCode);
    const checkSource = (node, source) => {
      const value =
        source?.type === 'Literal'
          ? source.value
          : source?.type === 'TemplateLiteral' && source.expressions.length === 0
            ? source.quasis[0].value.cooked
            : null;
      if (typeof value !== 'string') {
        return false;
      }
      if (OUTSIDE_SIGNAL_MODULES.test(value) || (runes && STORE_MODULE.test(value))) {
        context.report({ node, messageId: 'module' });
        return false;
      }
      return STORE_MODULE.test(value);
    };
    const reportMaker = (node, name) =>
      context.report({ node, messageId: 'storeSignal', data: { name } });
    // A namespace is safe only where it is read for a member other than the makers.
    const checkNamespace = (specifier) => {
      for (const variable of sourceCode.getDeclaredVariables(specifier)) {
        for (const { identifier } of variable.references) {
          const member = identifier.parent;
          const name =
            member?.type !== 'MemberExpression' || member.object !== identifier
              ? null
              : !member.computed
                ? member.property.name
                : member.property.type === 'Literal'
                  ? member.property.value
                  : null;
          if (typeof name !== 'string' || STORE_SIGNAL_MAKERS.has(name)) {
            reportMaker(identifier, name ?? identifier.name);
          }
        }
      }
    };
    return {
      ImportDeclaration(node) {
        if (!checkSource(node, node.source)) {
          return;
        }
        for (const specifier of node.specifiers) {
          const name = specifier.imported?.name ?? specifier.imported?.value;
          if (specifier.type === 'ImportNamespaceSpecifier') {
            checkNamespace(specifier);
          } else if (specifier.type === 'ImportSpecifier' && STORE_SIGNAL_MAKERS.has(name)) {
            reportMaker(specifier, name);
          }
        }
      },
      ExportNamedDeclaration(node) {
        if (!checkSource(node, node.source)) {
          return;
        }
        for (const specifier of node.specifiers) {
          const name = specifier.local.name ?? specifier.local.value;
          if (STORE_SIGNAL_MAKERS.has(name)) {
            reportMaker(specifier, name);
          }
        }
      },
      // Neither a re-exported whole module nor a dynamic one can be followed to its members.
      ExportAllDeclaration(node) {
        if (checkSource(node, node.source)) {
          reportMaker(node, 'svelte/store');
        }
      },
      ImportExpression(node) {
        if (checkSource(node, node.source)) {
          reportMaker(node, 'svelte/store');
        }
      },
      CallExpression(node) {
        if (!isSvelte || runes) {
          return;
        }
        const callee = node.callee.type === 'MemberExpression' ? node.callee.object : node.callee;
        if (callee.type === 'Identifier' && RUNES.test(callee.name)) {
          context.report({ node, messageId: 'rune' });
        }
      },
      // In runes mode a `$name` is a rune or a store subscription wherever it is read.
      'Program:exit'() {
        if (!runes) {
          return;
        }
        const seen = new Set();
        for (const scope of sourceCode.scopeManager.scopes) {
          for (const { identifier } of scope.references) {
            if (seen.has(identifier) || !identifier.name.startsWith('$')) {
              continue;
            }
            seen.add(identifier);
            if (!RUNES.test(identifier.name)) {
              context.report({
                node: identifier,
                messageId: 'subscription',
                data: { name: identifier.name },
              });
            } else if (signalFreeRuneCall(identifier) === null) {
              context.report({ node: identifier, messageId: 'runesRune' });
            }
          }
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
const runesConst = {
  meta: {
    type: 'problem',
    docs: {
      description: 'A $props() or $derived(…) value is bound only by a const declaration.',
    },
    schema: [],
    messages: {
      notConst:
        'Bind this with const: Svelte refuses an assignment or bind: only to a const, and a written prop or derived is a signal of this runes component the focus keeper never sees.',
    },
  },
  create(context) {
    if (!context.filename.endsWith('.svelte')) {
      return {};
    }
    return {
      Identifier(node) {
        const call = signalFreeRuneCall(node);
        if (call === null) {
          return;
        }
        const value = unwrapped(call);
        const declarator = value.parent;
        const isConst =
          declarator?.type === 'VariableDeclarator' &&
          declarator.init === value &&
          declarator.parent.kind === 'const';
        if (!isConst) {
          context.report({ node: call, messageId: 'notConst' });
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
        'A component never writes its own `export let` or `$props()` binding: no assignment, update, member assignment or bind other than bind:this, and a bind:this target is not read in the markup.',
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
          for (const declarator of statement.type === 'VariableDeclaration'
            ? statement.declarations
            : []) {
            if (isPropsCall(declarator.init)) {
              for (const variable of sourceCode.getDeclaredVariables(declarator)) {
                props.add(variable);
              }
            }
          }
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
    'runes-const': runesConst,
    'no-await-block': noAwaitBlock,
    'no-outro': noOutro,
  },
};

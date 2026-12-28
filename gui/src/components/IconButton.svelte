<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * A button whose face is an icon, a glyph or a bare count. The required
   * `label` is its accessible name and, unless something longer is given, its
   * tooltip, so the two cannot drift apart. `hint` is a longer explanation: the
   * tooltip shows it and `aria-describedby` carries it, so it is not tooltip-only.
   * Other attributes (`aria-pressed`, `data-*`) fall through to the `<button>`,
   * and `click` is forwarded.
   *
   * With `isLabelShown` the face is the label itself, so the tooltip has nothing to
   * add unless there is a hint or a reason.
   *
   * With `disabledReason` the button cannot act now but stays focusable
   * (`aria-disabled`, not `disabled`): the reason is tied to it by
   * `aria-describedby`, and the document's guard (`unavailable-guard`) keeps a
   * press from reaching the caller's `click` handler.
   *
   * With `toggletip` a press opens (and the next press closes) a chip with that
   * text, drawn as visible text rather than a hover tooltip.
   *
   * The `<button>` belongs to this component, so a parent's scoped style
   * reaches it only through `:global(.class)`.
   */
  import type { HTMLButtonAttributes } from 'svelte/elements';

  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** What a caller may add to the `<button>`: state, focus order and data, none of it read. */
  type ButtonStateAttributes = Pick<
    HTMLButtonAttributes,
    'aria-current' | 'aria-expanded' | 'aria-haspopup' | 'aria-pressed' | 'tabindex'
  > & { [data: `data-${string}`]: string | number | boolean | null | undefined };

  // Declaring the props holds every caller to them, so no text reaches the button unchecked.
  interface $$Props extends ButtonStateAttributes {
    label: UiText | DisplayLine;
    hint?: UiText | DisplayLine | undefined;
    isLabelShown?: boolean;
    disabledReason?: UiText | DisplayLine | undefined;
    toggletip?: UiText | DisplayLine | undefined;
    element?: HTMLButtonElement | undefined;
    class?: string;
  }

  export let label: UiText | DisplayLine;
  export let hint: UiText | DisplayLine | undefined = undefined;
  /** Whether the button's face is the label in words. */
  export let isLabelShown = false;
  /** Why the button cannot act now; the button keeps its focus and says why. */
  export let disabledReason: UiText | DisplayLine | undefined = undefined;
  /** Text of a press-to-open chip; replaces the hover tooltip. */
  export let toggletip: UiText | DisplayLine | undefined = undefined;
  /** The underlying element, for callers that anchor a popup to it. */
  export let element: HTMLButtonElement | undefined = undefined;
  let className = '';
  export { className as class };

  // The lint program types `$$restProps` as any record; the callers' types are `$$Props`.
  let stateAttributes: ButtonStateAttributes;
  $: stateAttributes = $$restProps;

  const instance = instanceCount++;
  const reasonId = `icon-button-reason-${instance}`;
  const hintId = `icon-button-hint-${instance}`;

  $: describedHint = disabledReason === undefined && hint !== undefined && hint !== label;
  $: describedBy = disabledReason !== undefined ? reasonId : describedHint ? hintId : undefined;
  $: tooltipOptions =
    toggletip !== undefined
      ? { text: toggletip, mode: 'toggle' as const }
      : isLabelShown && disabledReason === undefined && hint === undefined
        ? undefined
        : { text: disabledReason ?? hint ?? label, announcedElsewhere: true };
</script>

<!-- eslint-disable-next-line no-restricted-syntax -- the one place a button carries aria-label itself -->
<button
  bind:this={element}
  type="button"
  {...stateAttributes}
  class={className}
  aria-label={label}
  aria-disabled={disabledReason === undefined ? undefined : 'true'}
  aria-describedby={describedBy}
  use:tooltip={tooltipOptions}
  on:click
>
  <slot />
  {#if disabledReason !== undefined}
    <span id={reasonId} hidden>{disabledReason}</span>
  {:else if describedHint}
    <span id={hintId} hidden>{hint}</span>
  {/if}
</button>

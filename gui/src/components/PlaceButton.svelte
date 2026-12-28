<script lang="ts">
  /**
   * A button that goes somewhere: to the windows, to a page, to Chat or to the
   * notifications. Its face is a word, or an icon where there is no room for
   * words. The marks are slotted in: after the word, or on the corners of the icon.
   */
  import type { HTMLButtonAttributes } from 'svelte/elements';

  import type { UiText } from '../display/ui-text';
  import type { IconName } from '../icons/icon-paths';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** What tells the button from the others of the sidebar, whichever face it has. */
  export let place: string;
  export let icon: IconName;
  /** The word on its face, `null` to draw the icon. */
  export let word: UiText | null;
  /** Its name, which says in words what the marks say by their look. */
  export let label: UiText;
  /** More about its marks, for the tooltip and assistive technology. */
  export let hint: UiText | undefined = undefined;
  /** Whether a mark as tall as a line of text is on the icon's upper corner. */
  export let hasTallMark = false;
  /** Whether it is where the user is now; left out for what opens beside that place. */
  export let isCurrent = false;
  export let isPressed: boolean | undefined = undefined;
  export let isExpanded: boolean | undefined = undefined;
  export let onPress: () => void;
  /** Hands up the button itself, for a caller that opens something beside it. */
  export let onElement: (element: HTMLButtonElement | undefined) => void = () => {};

  let element: HTMLButtonElement | undefined;
  $: onElement(element);

  let pressedState: Pick<HTMLButtonAttributes, 'aria-current' | 'aria-pressed' | 'aria-expanded'>;
  $: pressedState = {
    'aria-current': isCurrent ? 'page' : undefined,
    'aria-pressed': isPressed,
    'aria-expanded': isExpanded,
  };
</script>

<IconButton
  class="btn btn-ghost place-button {word === null ? 'place-button--icon' : 'place-button--word'}"
  {label}
  {hint}
  isLabelShown={word === label}
  {...pressedState}
  data-place={place}
  bind:element
  on:click={onPress}
>
  {#if word === null}
    <span class="place-button__face" class:place-button__face--below-mark={hasTallMark}>
      <Icon name={icon} size="md" />
    </span>
  {:else}
    <span class="place-button__face">{word}</span>
  {/if}
  <slot />
</IconButton>

<style>
  /* Named with `.btn`, whose own rules would otherwise win or lose by the order they load in. */
  :global(.btn.place-button) {
    position: relative;
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: center;
    gap: var(--space-1);
    min-height: var(--place-button-size);
    color: var(--fg-muted);
    white-space: nowrap;
  }

  :global(.btn.place-button--icon) {
    width: var(--place-button-size);
    padding: 0;
  }

  :global(.btn.place-button--word) {
    padding: 0 var(--place-button-padding, var(--space-2));
  }

  :global(.btn.place-button:hover),
  :global(.btn.place-button[aria-current='page']) {
    color: var(--fg-default);
  }

  /* Chat opens beside the place the user is at, so it is drawn pressed and has no bar. */
  :global(.btn.place-button[aria-pressed='true']) {
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
  }

  /* The bar tells the place without colour. It is a border, which forced colours keep. */
  :global(.btn.place-button[aria-current='page']::before) {
    content: '';
    position: absolute;
    border: 0 solid currentColor;
  }

  :global(.btn.place-button--word[aria-current='page']::before) {
    right: var(--place-button-padding, var(--space-2));
    bottom: 2px;
    left: var(--place-button-padding, var(--space-2));
    border-bottom-width: var(--line-width-strong);
  }

  :global(.btn.place-button--icon[aria-current='page']::before) {
    top: 7px;
    bottom: 7px;
    left: 0;
    border-left-width: var(--line-width-strong);
  }

  .place-button__face {
    display: inline-flex;
  }

  /* A mark as tall as a line of text takes the top of the button; the icon makes room for it. */
  .place-button__face--below-mark {
    transform: translateY(6px);
  }
</style>

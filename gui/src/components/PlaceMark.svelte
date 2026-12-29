<script lang="ts">
  /**
   * What a {@link PlaceButton} says about its place: a dot, or the pill slotted
   * in. It follows the word, or sits on a corner of the icon.
   */
  import type { UiText } from '../display/ui-text';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** `lamp` is a dot that asks for the user, `ink` one that only tells; `pill` is what is slotted in. */
  export let look: 'lamp' | 'ink' | 'pill';
  export let isOnIcon: boolean;
  /** The upper corner is taken when a place has two marks at once. */
  export let corner: 'top' | 'bottom' = 'top';
  /** What the mark means; left out where the button's own name says it. */
  export let label: UiText | undefined = undefined;
</script>

<span
  class="place-mark"
  class:place-mark--on-icon={isOnIcon}
  class:place-mark--bottom={corner === 'bottom'}
  data-look={look}
  role={label === undefined ? undefined : 'img'}
  aria-label={label}
  aria-hidden={label === undefined && look !== 'pill' ? 'true' : undefined}><slot /></span
>

<style>
  .place-mark {
    display: inline-flex;
    flex: 0 0 auto;
  }

  .place-mark:not([data-look='pill']) {
    width: var(--dot-size);
    height: var(--dot-size);
    border: var(--line-width) solid transparent;
    border-radius: var(--radius-full);
    background-color: var(--fg-default);
  }

  .place-mark[data-look='lamp'] {
    border-color: var(--lamp-weak-line);
    background-color: var(--lamp);
  }

  .place-mark--on-icon {
    position: absolute;
    top: 0;
    right: 0;
  }

  .place-mark--on-icon:not([data-look='pill']) {
    box-shadow: 0 0 0 var(--line-width-strong) var(--bg-chrome);
  }

  .place-mark--on-icon[data-look='pill'] {
    top: -4px;
    right: -3px;
  }

  .place-mark--on-icon.place-mark--bottom {
    top: auto;
    bottom: 0;
  }

  /* Forced colours drop a dot's fill, so the dot fills itself in system colours. */
  @media (forced-colors: active) {
    .place-mark:not([data-look='pill']) {
      forced-color-adjust: none;
      background-color: CanvasText;
      box-shadow: none;
    }
  }
</style>

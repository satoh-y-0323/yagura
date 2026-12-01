<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  import Icon from './Icon.svelte';
  import PopupMenu, { type CloseReason } from './PopupMenu.svelte';
  import type { Rect } from './menu-position';
  import { menus } from '../ui-messages';
  import type { UiText } from '../display/ui-text';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let isOpen = false;
  /** Where the right-click landed, viewport-relative. */
  export let at: { x: number; y: number } | null;
  export let canCopy: boolean;
  /** The platform's copy and paste chords, as the user reads them. */
  export let copyKeys: UiText;
  export let pasteKeys: UiText;
  export let onCopy: () => void;
  export let onPaste: () => void;
  export let onClose: (reason: CloseReason) => void;

  const copyBlockId = `terminal-menu-${++instanceCount}-copy-block`;

  $: anchor = at === null ? null : ({ left: at.x, top: at.y, width: 0, height: 0 } satisfies Rect);
</script>

<PopupMenu {isOpen} {anchor} {onClose}>
  <button
    type="button"
    class="popup-menu__item"
    role="menuitem"
    aria-disabled={canCopy ? undefined : 'true'}
    aria-describedby={canCopy ? undefined : copyBlockId}
    on:click={onCopy}
  >
    <span class="popup-menu__icon" aria-hidden="true"><Icon name="copy" /></span>
    <span class="popup-menu__label">{menus.copy}</span>
    <!-- The row has one badge column: an unavailable Copy shows its reason there instead of its keys. -->
    {#if canCopy}
      <span class="popup-menu__badge">{copyKeys}</span>
    {:else}
      <span id={copyBlockId} class="popup-menu__badge" aria-hidden="true"
        >{menus.copyNeedsSelection}</span
      >
    {/if}
  </button>
  <button type="button" class="popup-menu__item" role="menuitem" on:click={onPaste}>
    <span class="popup-menu__label">{menus.paste}</span>
    <span class="popup-menu__badge">{pasteKeys}</span>
  </button>
</PopupMenu>

<script lang="ts">
  /** The keys that do something while no window is open, so none of them leads nowhere. */
  import type { UiText } from '../display/ui-text';
  import type { ActionId } from '../keymap/key-binding';
  import { chordText } from '../keymap/key-chord';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import type { Keys } from '../keymap/keymap-model';
  import { workArea } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  /** The effective keys, so every key shown is the one that works. */
  export let keys: Keys;
  export let platform: KeyboardPlatform;

  const MAIN_KEYS: readonly { action: ActionId; label: UiText }[] = [
    { action: 'open-command-palette', label: workArea.commands },
    { action: 'toggle-settings', label: workArea.settings },
  ];

  // A key that is switched off has nothing to show, so its entry is left out.
  let shown: readonly { label: UiText; key: UiText }[];
  $: shown = MAIN_KEYS.flatMap(({ action, label }) => {
    const chord = keys[action];
    return chord === null ? [] : [{ label, key: chordText(chord, platform) }];
  });
</script>

{#if shown.length > 0}
  <dl class="main-keys">
    {#each shown as entry (entry.label)}
      <div class="main-keys__entry">
        <dt>{entry.label}</dt>
        <dd><kbd class="key-hint">{entry.key}</kbd></dd>
      </div>
    {/each}
  </dl>
{/if}

<style>
  .main-keys {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-6);
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .main-keys__entry {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }

  .main-keys dd {
    margin: 0;
  }
</style>

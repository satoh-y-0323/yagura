<script lang="ts">
  /**
   * The Keyboard section of the Settings page: renders the rows `keyboardRows`
   * derives and hands every press to the section's controller. No IPC and no
   * decision of its own -- the shell owns the keys, how the keymap load ended
   * and the calls that record and save.
   */
  import { onDestroy, tick } from 'svelte';

  import { defaultKeysFor } from '../keymap/default-keymap';
  import type { ActionId } from '../keymap/key-binding';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import { chordText as chordTextOf } from '../keymap/key-chord';
  import type { KeymapSaveFailureKind } from '../keymap/keymap-store';
  import type { Keys } from '../keymap/keymap-model';
  import {
    createKeyboardTabController,
    keyboardRows,
    keymapEditBlock,
    keymapFileLocation,
    type KeyboardGroup,
    type KeyboardRow,
    type KeymapLoadStatus,
    type RowNotice,
  } from '../settings/keyboard-settings-model';
  import type { UiText } from '../display/ui-text';
  import { settings } from '../ui-messages';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let keys: Keys;
  export let platform: KeyboardPlatform;
  export let loadStatus: KeymapLoadStatus;
  export let saveFailure: KeymapSaveFailureKind | null;
  export let keyFilePath: string | null;
  export let onBeginRecording: (onResult: (chord: string | null) => void) => void;
  export let onCancelRecording: () => void;
  export let onCommit: (edit: (keys: Keys) => Keys) => Promise<boolean>;

  const defaults = defaultKeysFor(platform);
  const controller = createKeyboardTabController({
    platform,
    defaults,
    keys: () => keys,
    editBlock: () => keymapEditBlock(loadStatus),
    beginRecording: (onResult) => onBeginRecording(onResult),
    cancelRecording: () => onCancelRecording(),
    commit: (edit) => onCommit(edit),
  });

  onDestroy(() => controller.dispose());

  $: block = keymapEditBlock(loadStatus);

  const BLOCKED_ID = 'keyboard-settings-blocked';
  const ROW_ID_PREFIX = 'keyboard-settings-row-';

  $: groups = groupsOf(keyboardRows(keys, defaults));

  interface RowGroup {
    id: KeyboardGroup;
    rows: KeyboardRow[];
  }

  /** The rows under the heading of their group; the rows of one group follow each other. */
  function groupsOf(all: readonly KeyboardRow[]): RowGroup[] {
    const found: RowGroup[] = [];
    for (const row of all) {
      const last = found[found.length - 1];
      if (last?.id === row.group) {
        last.rows.push(row);
      } else {
        found.push({ id: row.group, rows: [row] });
      }
    }
    return found;
  }

  /** A chord as the key button and the sentences of the notices show it. */
  function chordText(chord: string): UiText {
    return chordTextOf(chord, platform);
  }

  /**
   * Brings the answer to a key press into view, which the end of the page may hide under the row.
   * Svelte calls `update` on every change of the section, so only another answer scrolls.
   */
  function intoView(node: HTMLElement, notice: RowNotice): { update: (next: RowNotice) => void } {
    function show(next: RowNotice): void {
      if (next.kind !== 'lost') {
        node.scrollIntoView({ block: 'nearest' });
      }
    }
    let shown = notice;
    show(shown);
    return {
      update: (next) => {
        if (next !== shown) {
          shown = next;
          show(next);
        }
      },
    };
  }

  /**
   * Waits for the key of `action`. The rows change their height with it, so the row of `pressed`,
   * the button that was pressed, is brought back into view.
   */
  async function change(action: ActionId, pressed: HTMLElement): Promise<void> {
    controller.change(action);
    await tick();
    pressed.closest('.settings-row')?.scrollIntoView({ block: 'nearest' });
  }

  /** What the key button of a row says: the key it has, or what pressing it does. */
  function keyText(row: KeyboardRow, recording: ActionId | null): UiText {
    if (recording === row.action) {
      return settings.keyboardRecording;
    }
    return row.chord === null ? settings.keyboardSetKey : chordText(row.chord);
  }
</script>

<div class="settings-section">
  <p class="settings-intro">{settings.keyboardDescription}</p>
  {#if block !== null}
    <p id={BLOCKED_ID} class="settings-notice">
      <Icon name="info" size="sm" />
      <span>{settings.keyboardEditBlocked(block, keymapFileLocation(platform, keyFilePath))}</span>
    </p>
  {/if}
  {#if saveFailure !== null}
    <p class="settings-notice" role="alert">
      <Icon name="circle-exclamation-point" size="sm" />
      <span>{settings.keyboardSaveFailure(saveFailure)}</span>
    </p>
  {/if}
  {#each groups as group (group.id)}
    <div class="settings-group">
      <h3 class="settings-group__heading">{settings.keyboardGroupHeading(group.id)}</h3>
      <div class="settings-rows">
        {#each group.rows as row (row.action)}
          {@const isRecording = $controller.recording === row.action}
          {@const notice = $controller.notices[row.action]}
          {@const rowId = `${ROW_ID_PREFIX}${row.action}`}
          <div
            class="settings-row"
            class:keyboard-settings__row={!isRecording}
            data-focus-scope="action:{row.action}"
          >
            <div class="settings-row__text">
              <span class="settings-row__name" id="{rowId}-name"
                >{settings.keyboardActionName(row.action)}</span
              >
              <span class="settings-row__what">{settings.keyboardActionNote(row.action)}</span>
            </div>
            <div class="settings-row__side keyboard-settings__side">
              {#if row.isChanged && !isRecording}
                <span class="settings-row__state">{settings.keyboardChangedMark}</span>
              {/if}
              <!-- One button whatever it says, so focus stays on it from the press to the new key. -->
              <button
                type="button"
                class="btn btn-secondary keyboard-settings__key"
                class:keyboard-settings__key--none={row.chord === null && !isRecording}
                class:keyboard-settings__key--recording={isRecording}
                id="{rowId}-key"
                aria-labelledby="{rowId}-name {rowId}-key"
                aria-disabled={block !== null ? 'true' : undefined}
                aria-describedby={block !== null
                  ? BLOCKED_ID
                  : notice !== undefined
                    ? `${rowId}-notice`
                    : undefined}
                data-focus-home
                data-focus-part="key"
                on:click={(event) => void change(row.action, event.currentTarget)}
                >{keyText(row, $controller.recording)}</button
              >
              {#if !isRecording}
                <span class="keyboard-settings__others">
                  {#if row.canRemove}
                    <button
                      type="button"
                      class="btn btn-ghost"
                      id="{rowId}-remove"
                      aria-labelledby="{rowId}-name {rowId}-remove"
                      aria-disabled={block !== null ? 'true' : undefined}
                      aria-describedby={block !== null ? BLOCKED_ID : undefined}
                      data-focus-part="remove"
                      on:click={() => void controller.remove(row.action)}
                      >{settings.keyboardRemove}</button
                    >
                  {/if}
                  {#if row.canReset}
                    <button
                      type="button"
                      class="btn btn-ghost"
                      id="{rowId}-reset"
                      aria-labelledby="{rowId}-name {rowId}-reset"
                      aria-disabled={block !== null ? 'true' : undefined}
                      aria-describedby={block !== null ? BLOCKED_ID : undefined}
                      data-focus-part="reset"
                      on:click={() => void controller.reset(row.action)}
                      >{settings.keyboardReset}</button
                    >
                  {/if}
                </span>
              {/if}
            </div>
            {#if notice !== undefined}
              <p
                id="{rowId}-notice"
                class="settings-row__below keyboard-settings__notice"
                class:keyboard-settings__notice--refused={notice.kind === 'rejected'}
                role="status"
                use:intoView={notice}
              >
                {#if notice.kind === 'rejected'}
                  {settings.keyboardRejection(notice.reason, chordText(notice.chord))}
                {:else if notice.kind === 'took'}
                  {settings.keyboardTook(
                    chordText(notice.chord),
                    settings.keyboardActionName(notice.from)
                  )}
                {:else}
                  {settings.keyboardLost(chordText(notice.chord))}
                {/if}
              </p>
            {/if}
          </div>
        {/each}
      </div>
    </div>
  {/each}
</div>

<style>
  .keyboard-settings__side {
    gap: var(--space-2);
  }

  .keyboard-settings__key {
    border-color: var(--line-strong);
    white-space: nowrap;
  }

  .keyboard-settings__key--none {
    background-color: transparent;
    font-weight: var(--weight-regular);
  }

  .keyboard-settings__key--recording {
    border-color: var(--fg-default);
    background-color: var(--bg-control-strong);
  }

  .keyboard-settings__others {
    display: flex;
    width: var(--settings-key-actions);
  }

  .keyboard-settings__notice {
    margin: 0;
    font-size: var(--text-xs);
    line-height: var(--leading);
  }

  .keyboard-settings__notice--refused {
    color: var(--danger);
  }

  /* The keys line up, so Remove and Reset never go under a long one. A row that waits for a key has
     neither, and leaves its text the room any other row does. */
  @container settings (inline-size >= 480px) {
    .keyboard-settings__row {
      grid-template-columns: minmax(0, 1fr) auto;
    }
  }

  /* No key lines up with another where each stands under its name. */
  @container settings (inline-size < 480px) {
    .keyboard-settings__others {
      width: auto;
    }
  }
</style>

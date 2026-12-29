<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The one switch control the Settings page's sections share. Its state comes
   * only from `checked`, so a press the shell turns down never shows as done;
   * a press is reported through `onToggle`. It is named either by `label` or
   * by the ids in `labelledBy` (a table's row and column headings). The side
   * text sits inside the press target and describes the switch; it is not its
   * name. With `unavailableReason`, or `unavailableReasonId` naming a sentence
   * already shown nearby, it cannot be pressed now but keeps its focus and says
   * why. `describedBy` names what else the row says about it. The `data-focus-*`
   * keys a row gives it fall through to the `<button>`. No IPC, no decision and
   * no text of its own.
   */
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  type Naming =
    | { label: UiText | DisplayLine; labelledBy?: undefined }
    | { labelledBy: string; label?: undefined };

  /** The focus keys a caller may put on the `<button>`, none of them read here. */
  type FocusKeyAttributes = { [key: `data-focus-${string}`]: string | boolean | undefined };

  // Declaring the props holds every caller to exactly one way of naming the switch.
  type $$Props = Naming &
    FocusKeyAttributes & {
      checked: boolean;
      /** Side text; `null` when the row around the switch already says what it does. */
      text: UiText | DisplayLine | null;
      /** Space-separated ids of shown elements that describe the switch, read before its side text. */
      describedBy?: string | undefined;
      /** Why it cannot be pressed now; `null` while it can. */
      unavailableReason?: UiText | DisplayLine | null;
      /** The id of a shown sentence that says why it cannot be pressed now; `null` while it can. */
      unavailableReasonId?: string | null;
      onToggle: () => void;
    };

  export let checked: boolean;
  export let label: UiText | DisplayLine | undefined = undefined;
  /** Space-separated ids of the elements whose text names the switch. */
  export let labelledBy: string | undefined = undefined;
  export let text: UiText | DisplayLine | null;
  export let describedBy: string | undefined = undefined;
  export let unavailableReason: UiText | DisplayLine | null = null;
  export let unavailableReasonId: string | null = null;
  export let onToggle: () => void;

  // The lint program types `$$restProps` as any record; the callers' types are `$$Props`.
  let restAttributes: FocusKeyAttributes;
  $: restAttributes = $$restProps;
  $: focusKeys = onlyFocusKeys(restAttributes);

  function isFocusKey(name: string): name is `data-focus-${string}` {
    return name.startsWith('data-focus-');
  }

  // The type binds only typed callers, so names outside the focus keys are dropped at run time too.
  function onlyFocusKeys(attributes: FocusKeyAttributes): FocusKeyAttributes {
    const kept: FocusKeyAttributes = {};
    for (const [name, value] of Object.entries(attributes)) {
      if (isFocusKey(name)) {
        kept[name] = value;
      }
    }
    return kept;
  }

  const instance = ++instanceCount;
  const textId = `settings-switch-text-${instance}`;
  const reasonId = `settings-switch-reason-${instance}`;

  $: isUnavailable = unavailableReason !== null || unavailableReasonId !== null;
  $: description =
    [
      describedBy ?? null,
      text === null ? null : textId,
      unavailableReason === null ? null : reasonId,
      unavailableReasonId,
    ]
      .filter((id) => id !== null)
      .join(' ') || undefined;
</script>

<!-- eslint-disable-next-line no-restricted-syntax -- named by `label` or `labelledBy`, which differ from its side text, so it is not an IconButton -->
<button
  type="button"
  role="switch"
  {...focusKeys}
  class="settings-switch"
  aria-checked={checked}
  aria-label={label}
  aria-labelledby={labelledBy}
  aria-describedby={description}
  aria-disabled={isUnavailable ? 'true' : undefined}
  use:tooltip={unavailableReason === null
    ? undefined
    : { text: unavailableReason, announcedElsewhere: true }}
  on:click={onToggle}
>
  {#if text !== null}
    <span class="settings-switch__text" id={textId}>{text}</span>
  {/if}
  {#if unavailableReason !== null}
    <span id={reasonId} hidden>{unavailableReason}</span>
  {/if}
  <span class="settings-switch__track" aria-hidden="true">
    <span class="settings-switch__thumb"></span>
  </span>
</button>

<style>
  .settings-switch {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    min-width: 44px;
    min-height: 44px;
    padding: 0 var(--space-1);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-muted);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .settings-switch:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .settings-switch__track {
    position: relative;
    flex: 0 0 auto;
    width: 42px;
    height: 24px;
    border-radius: var(--radius-full);
    background-color: var(--bg-control);
    box-shadow: inset 0 0 0 var(--line-width) var(--line-strong);
  }

  .settings-switch__thumb {
    position: absolute;
    top: 4px;
    left: 4px;
    width: 16px;
    height: 16px;
    border-radius: var(--radius-full);
    background-color: var(--fg-muted);
  }

  .settings-switch[aria-checked='true'] .settings-switch__track {
    background-color: var(--accent);
    box-shadow: none;
  }

  .settings-switch[aria-checked='true'] .settings-switch__thumb {
    translate: 18px 0;
    background-color: var(--on-accent);
  }

  /* A check on the thumb, so on is not told by colour alone; the mask takes its colour from a token. */
  .settings-switch[aria-checked='true'] .settings-switch__thumb::after {
    content: '';
    position: absolute;
    inset: 2px;
    background-color: var(--accent);
    mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Cpath d='m4.5 8.3 2.4 2.4 4.6-4.9' fill='none' stroke='%23000' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E")
      center / contain no-repeat;
  }

  @media (forced-colors: none) {
    .settings-switch:hover:not([aria-disabled='true'], [aria-checked='true'])
      .settings-switch__track {
      background-color: var(--bg-control-strong);
    }

    .settings-switch[aria-checked='true']:hover:not([aria-disabled='true'])
      .settings-switch__track {
      background-color: var(--accent-hover);
    }
  }

  @media (prefers-reduced-motion: no-preference) {
    .settings-switch__track {
      transition: background-color var(--dur-color) var(--ease-out);
    }

    .settings-switch__thumb {
      transition:
        translate var(--dur-move) var(--ease-out),
        background-color var(--dur-color) var(--ease-out);
    }
  }

  /* System colours would flatten track, thumb and check into one; draw them with distinct system colours. */
  @media (forced-colors: active) {
    .settings-switch__track,
    .settings-switch__thumb,
    .settings-switch__thumb::after {
      forced-color-adjust: none;
    }

    .settings-switch__track {
      background-color: Canvas;
      box-shadow: inset 0 0 0 1px CanvasText;
    }

    .settings-switch__thumb {
      background-color: CanvasText;
    }

    .settings-switch[aria-checked='true'] .settings-switch__track {
      background-color: Highlight;
      box-shadow: inset 0 0 0 1px Highlight;
    }

    .settings-switch[aria-checked='true'] .settings-switch__thumb {
      background-color: HighlightText;
    }

    .settings-switch[aria-checked='true'] .settings-switch__thumb::after {
      background-color: Highlight;
    }

    .settings-switch[aria-disabled='true'] .settings-switch__track {
      box-shadow: inset 0 0 0 1px GrayText;
    }

    .settings-switch[aria-disabled='true'] .settings-switch__thumb {
      background-color: GrayText;
    }
  }
</style>

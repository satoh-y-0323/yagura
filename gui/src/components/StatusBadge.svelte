<script lang="ts">
  /**
   * The mark of one window status. Display only: the icon and the
   * look come from `STATUS_PRESENTATION`, and the badge never takes focus. It is
   * lit in the lamp's colour only while the window needs the user.
   * `icon` is a bare icon that names the status as an image; `label` has the status
   * word beside it and how long the status has lasted. Where a header is too narrow for
   * them the tooltip still says them, with `reason` (why an unknown status is unknown).
   */
  import type { UiText } from '../display/ui-text';
  import type { LampLevel } from '../sidebar/lamp';
  import { statusBehind, type ShownStatus } from '../shown-status';
  import { STATUS_PRESENTATION } from '../status-presentation';
  import { describeStatus, describeStatusLabel } from '../ui-messages';
  import Icon from './Icon.svelte';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let status: ShownStatus;
  export let variant: 'icon' | 'label';
  /** The short reason the tooltip gives after the word, `null` for none. */
  export let reason: UiText | null = null;
  /** How long the status has lasted, for `label`; `null` when nothing told. */
  export let lasted: UiText | null = null;
  /** How bright the mark is lit while the window needs the user. */
  export let lamp: LampLevel = 'strong';
  /**
   * Whether the window needs the user; left out, the status alone decides. A place that
   * knows the window passes `callsYou(entry, seen)`: one waiting on its owner does not need the
   * user, and one the user has seen is no longer lit.
   */
  export let needsYou: boolean | undefined = undefined;

  $: presentation = STATUS_PRESENTATION[statusBehind(status)];
  $: text = describeStatusLabel(status, reason);
  $: look = (needsYou ?? presentation.needsYou) ? 'lit' : presentation.look;
</script>

{#if variant === 'icon'}
  <span class="status-badge" data-look={look} data-lamp={look === 'lit' ? lamp : undefined}>
    <span class="status-badge__icon">
      <Icon name={presentation.icon} size="sm" label={text} />
    </span>
  </span>
{:else}
  <span
    class="status-badge status-badge--label"
    data-look={look}
    data-lamp={look === 'lit' ? lamp : undefined}
    use:tooltip={{ text, details: lasted === null ? [] : [lasted], announcedElsewhere: true }}
  >
    <span class="status-badge__icon">
      <Icon name={presentation.icon} size="sm" />
    </span>
    <span class="status-badge__text">{describeStatus(status)}</span>
    {#if lasted !== null}
      <span class="status-badge__lasted">{lasted}</span>
    {/if}
  </span>
{/if}

<style>
  .status-badge {
    display: inline-flex;
    align-items: center;
    flex: 0 0 auto;
    border-radius: var(--radius-full);
    color: var(--fg-default);
  }

  .status-badge[data-look='quiet'] {
    color: var(--fg-muted);
  }

  .status-badge[data-look='lit'] {
    background-color: var(--lamp);
    color: var(--on-lamp);
  }

  /* The bare icon keeps its size beside the unlit ones; its disc grows around it. */
  .status-badge[data-look='lit']:not(.status-badge--label) {
    box-shadow: 0 0 0 var(--line-width-strong) var(--lamp);
  }

  /* The three strengths of the bare mark, in the colors a waiting row of the sidebar has. */
  .status-badge[data-lamp='outline']:not(.status-badge--label),
  .status-badge[data-lamp='weak']:not(.status-badge--label) {
    outline: var(--line-width) solid var(--lamp-weak-line);
    outline-offset: var(--line-width-strong);
  }

  .status-badge[data-lamp='outline']:not(.status-badge--label) {
    background-color: transparent;
    box-shadow: none;
    color: var(--on-lamp-weak);
  }

  .status-badge[data-lamp='weak']:not(.status-badge--label) {
    background-color: var(--lamp-weak);
    box-shadow: 0 0 0 var(--line-width-strong) var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .status-badge--label {
    gap: var(--space-1);
    font-size: var(--text-xs);
    line-height: var(--leading);
    white-space: nowrap;
  }

  /* The same three strengths as the rows of the sidebar. */
  .status-badge--label[data-lamp] {
    padding: 0 var(--space-2) 0 var(--space-1);
    border: var(--line-width) solid var(--lamp-weak-line);
    background-color: transparent;
    color: var(--fg-default);
  }

  .status-badge--label[data-lamp='weak'] {
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .status-badge--label[data-lamp='strong'] {
    border-color: var(--lamp);
    background-color: var(--lamp);
    box-shadow: var(--lamp-glow);
    color: var(--on-lamp);
  }

  .status-badge__text {
    font-weight: var(--weight-medium);
  }

  .status-badge__lasted {
    font-variant-numeric: tabular-nums;
  }

  .status-badge__icon {
    display: inline-flex;
  }

  /* System colors drop the fill, so the frame alone tells the lit mark apart. */
  @media (forced-colors: active) {
    .status-badge[data-look='lit'] {
      outline: var(--line-width-strong) solid Highlight;
    }
  }
</style>

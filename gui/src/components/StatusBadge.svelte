<script lang="ts">
  /**
   * The mark of one window status. Display only: the icon and the
   * look come from `STATUS_PRESENTATION`, and the badge never takes focus. It is
   * lit in the lamp's colour only while the window needs the user.
   * `icon` is a bare icon that names the status as an image; `label` is a pill
   * with the status word beside it; `count` is the small pill a group of windows
   * wears: the mark of its highest-ranked status and how many windows need the
   * user. Where a header is too narrow for the word, the pill's tooltip still says it.
   * `reason` follows the word (why an unknown status is unknown).
   */
  import type { UiText } from '../display/ui-text';
  import type { WindowStatus } from '../ipc/session-boundary';
  import { STATUS_PRESENTATION } from '../status-presentation';
  import { describeAttentionBadge, describeStatusLabel } from '../ui-messages';
  import Icon from './Icon.svelte';
  import { tooltip } from './tooltip';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let status: WindowStatus;
  export let variant: 'icon' | 'label' | 'count';
  /** The short reason the word is followed by, `null` for none. */
  export let reason: UiText | null = null;
  /** Windows that need the user; read by the `count` variant only. */
  export let count = 0;
  /**
   * Whether the window needs the user; left out, the status alone decides. A place that
   * knows the window passes `needsYou(entry)`, as one waiting on its owner does not.
   */
  export let needsYou: boolean | undefined = undefined;

  $: presentation = STATUS_PRESENTATION[status];
  $: text = describeStatusLabel(status, reason);
  $: look = (needsYou ?? presentation.needsYou) ? 'lit' : presentation.look;
</script>

{#if variant === 'icon'}
  <span class="status-badge" data-look={look}>
    <span class="status-badge__icon">
      <Icon name={presentation.icon} size="sm" label={text} />
    </span>
  </span>
{:else if variant === 'label'}
  <span
    class="status-badge status-badge--label"
    data-look={look}
    use:tooltip={{ text, announcedElsewhere: true }}
  >
    <span class="status-badge__icon">
      <Icon name={presentation.icon} size="sm" />
    </span>
    <span class="status-badge__text">{text}</span>
  </span>
{:else}
  <span
    class="status-badge status-badge--count"
    data-look={look}
    role="img"
    aria-label={describeAttentionBadge(count)}
  >
    <span class="status-badge__icon">
      <Icon name={presentation.icon} size="xs" />
    </span>
    <span class="status-badge__count">{count}</span>
  </span>
{/if}

<style>
  .status-badge {
    --badge-frame: var(--line-strong);
    display: inline-flex;
    align-items: center;
    flex: 0 0 auto;
    border-radius: var(--radius-full);
    color: var(--fg-default);
  }

  .status-badge[data-look='working'] {
    --badge-frame: transparent;
  }

  .status-badge[data-look='quiet'] {
    --badge-frame: var(--line);
    color: var(--fg-muted);
  }

  .status-badge[data-look='lit'] {
    --badge-frame: var(--lamp-weak-line);
    background-color: var(--lamp);
    color: var(--on-lamp);
  }

  /* The bare icon keeps its size beside the unlit ones; its disc grows around it. */
  .status-badge[data-look='lit']:not(.status-badge--label, .status-badge--count) {
    box-shadow: 0 0 0 2px var(--lamp);
  }

  .status-badge--label {
    gap: var(--space-1);
    height: 22px;
    padding: 0 var(--space-2) 0 var(--space-1);
    box-shadow: inset 0 0 0 var(--line-width) var(--badge-frame);
  }

  .status-badge--label[data-look='working'] {
    background-color: var(--bg-control-strong);
  }

  .status-badge__text {
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
    line-height: var(--leading);
    white-space: nowrap;
  }

  .status-badge--count {
    gap: var(--space-1);
    min-width: 18px;
    height: 18px;
    padding: 0 var(--space-1);
  }

  .status-badge__count {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
    line-height: var(--leading);
  }

  .status-badge__icon {
    display: inline-flex;
  }

  /* System colors drop the fill, so the frame alone tells the lit mark apart. */
  @media (forced-colors: active) {
    .status-badge[data-look='lit'] {
      outline: 2px solid Highlight;
    }
  }
</style>

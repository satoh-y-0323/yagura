<script lang="ts">
  /**
   * Who takes part in the room shown: a line of names that says how many more
   * there are, and opens to the list of all of them. The marks are never lit:
   * that a window waits is told in the sidebar.
   */
  import Icon from './Icon.svelte';
  import StatusBadge from './StatusBadge.svelte';
  import { keepFocus } from './focus-keeper';
  import type { ChatParticipant } from '../ipc/session-boundary';
  import type { ShownStatus } from '../shown-status';
  import { chat } from '../ui-messages';

  keepFocus();

  export let roster: readonly ChatParticipant[];
  /** Each window's status, for the mark beside its name. */
  export let windowStatuses: ReadonlyMap<string, ShownStatus>;

  /** How many of the names, from the first, are on the line. */
  let shownCount = 0;

  /**
   * Keeps `shownCount` on the names in the first line of `line`; the others wrap below it,
   * where they are cut off. A name changes its width when it gets the mark of its status,
   * so each is watched as the line is. The room of the count beside it is always kept, so
   * the answer does not change what is measured.
   */
  function countShown(
    line: HTMLElement,
    _roster: readonly ChatParticipant[]
  ): { update: () => void; destroy: () => void } {
    const count = (): void => {
      const chips = Array.from(line.children, (chip) => (chip as HTMLElement).offsetTop);
      const firstBelow = chips.findIndex((top) => top > (chips[0] ?? 0));
      shownCount = firstBelow === -1 ? chips.length : firstBelow;
    };
    const observer = new ResizeObserver(count);
    const watch = (): void => {
      count();
      observer.disconnect();
      for (const watched of [line, ...line.children]) {
        observer.observe(watched);
      }
    };
    watch();
    return { update: watch, destroy: () => observer.disconnect() };
  }
</script>

<details class="participants">
  <summary class="participants__summary">
    <span class="participants__count">{chat.participantsSummary(roster.length)}</span>
    <span class="participants__line" use:countShown={roster}>
      {#each roster as participant, index (participant.window_id)}
        {@const status = windowStatuses.get(participant.window_id)}
        <span class="participant-chip" class:participant-chip--cut={index >= shownCount}>
          {#if status !== undefined}<StatusBadge {status} variant="icon" needsYou={false} />{/if}
          <span class="participant-chip__name">{participant.displayName}</span>
        </span>
      {/each}
    </span>
    <span class="participants__more"
      >{#if shownCount < roster.length}{chat.moreParticipants(
          roster.length - shownCount
        )}{/if}</span
    >
    <Icon name="chevron-down" size="xs" />
  </summary>
  <!-- It scrolls when there are many, so the keyboard must reach it. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <ul class="participants__list" tabindex="0" aria-label={chat.rosterLabel}>
    {#each roster as participant (participant.window_id)}
      {@const status = windowStatuses.get(participant.window_id)}
      <li>
        <span class="participants__status"
          >{#if status !== undefined}<StatusBadge
              {status}
              variant="icon"
              needsYou={false}
            />{/if}</span
        >
        <span class="participants__name">{participant.displayName}</span>
        <span class="participants__id">{participant.displayWindowId}</span>
      </li>
    {/each}
  </ul>
</details>

<style>
  .participants {
    border-bottom: var(--line-width) solid var(--line);
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .participants__summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: var(--row-height);
    padding: 0 var(--space-3);
    cursor: pointer;
  }

  .participants__summary:focus-visible,
  .participants__list:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .participants__count {
    flex: 0 0 auto;
  }

  /* One line high: the names that wrap are cut off and counted beside it. */
  .participants__line {
    flex: 1 1 0;
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-2);
    min-width: 0;
    height: calc(1lh + 2 * var(--line-width));
    overflow: hidden;
  }

  .participants__more {
    flex: 0 0 auto;
    min-width: 4ch;
    color: var(--fg-default);
    font-variant-numeric: tabular-nums;
    text-align: end;
  }

  .participant-chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    max-width: 100%;
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-full);
    color: var(--fg-default);
  }

  .participant-chip--cut {
    visibility: hidden;
  }

  .participant-chip__name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .participants__list {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    max-height: calc(8 * 1lh);
    margin: 0;
    padding: var(--space-1) var(--space-3) var(--space-2);
    overflow-y: auto;
    list-style: none;
  }

  .participants__list li {
    flex: 0 0 auto;
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }

  .participants__status {
    flex: 0 0 auto;
    align-self: center;
    display: inline-flex;
    width: var(--icon-sm);
  }

  .participants__name {
    flex: 1 1 auto;
    min-width: 0;
    color: var(--fg-default);
    font-weight: var(--weight-semibold);
    overflow-wrap: anywhere;
  }

  .participants__id {
    flex: 0 0 auto;
    font-family: var(--font-mono);
  }
</style>

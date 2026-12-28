<script lang="ts">
  /**
   * The messages of the chat drawer's list, one row per view, in a block per
   * chunk. A runes component, so a chunk or row that is the same object as
   * before is not drawn again; it holds no state of its own.
   */
  import StatusBadge from './StatusBadge.svelte';
  import type { ChatRowChunk } from '../chat/chat-store';
  import type { UiText } from '../display/ui-text';
  import type { ChatDeliveryState, ChatMessageFromKind } from '../ipc/session-boundary';
  import {
    chat,
    describeChatPostedAt,
    describeDeliveryState,
    describeUndeliveredUnknownReason,
  } from '../ui-messages';

  interface Props {
    /** The chunks of rows to draw, ascending by seq. */
    chunks: readonly ChatRowChunk[];
    /** The windows that need the user, by id. */
    windowsNeedingYou: ReadonlySet<string>;
  }

  const { chunks, windowsNeedingYou }: Props = $props();

  function describeFromKind(kind: ChatMessageFromKind): UiText {
    switch (kind) {
      case 'user':
        return chat.fromKindUser;
      case 'window':
        return chat.fromKindWindow;
      case 'system':
        return chat.fromKindSystem;
      case 'external':
        return chat.fromKindExternal;
      default: {
        const unreachable: never = kind;
        return unreachable;
      }
    }
  }

  /** The status tone vocabulary the delivery chip is coloured from. */
  function deliveryTone(state: ChatDeliveryState): string {
    switch (state) {
      case 'delivered':
        return 'active';
      case 'queued':
        return 'quiet';
      default:
        return 'unknown';
    }
  }
</script>

<!-- Rows sit in seq chunks so one row entering or leaving lays out one chunk, not every row. -->
{#if chunks.length > 0}
  <div class="msg-stack">
    {#each chunks as chunk (chunk.key)}
      <div class="msg-chunk">
        {#each chunk.views as view (view.message.seq)}
          <article class="msg" data-from={view.message.from_kind}>
            <div class="msg__head">
              {#if view.status !== undefined}<StatusBadge
                  status={view.status}
                  variant="icon"
                  needsYou={view.message.from_window_id !== null &&
                    windowsNeedingYou.has(view.message.from_window_id)}
                />{:else if view.message.from_window_id !== null}<span
                  class="msg__badge-slot"
                  aria-hidden="true"
                ></span>{/if}
              <span class="msg__name">{view.message.displayFromName}</span>
              <span class="msg__kind">{describeFromKind(view.message.from_kind)}</span>
              {#if view.message.broadcast}
                <span class="msg__broadcast">{chat.broadcastMarker}</span>
              {/if}
              <time class="msg__time">{describeChatPostedAt(view.message.at_ms)}</time>
            </div>
            <p class="msg__body">
              {#each view.runs as run, index (index)}
                {#if run.isMention}<span class="msg__mention">{run.text}</span
                  >{:else}{run.text}{/if}
              {/each}
            </p>
            {#if view.deliveries.length > 0}
              <div class="msg__deliveries">
                {#each view.deliveries as { delivery, target } (delivery.window_id)}
                  <span class="delivery" data-tone={deliveryTone(delivery.state)}>
                    <span class="delivery__to">{target}</span>
                    <span
                      >{delivery.state === 'undelivered_unknown'
                        ? describeUndeliveredUnknownReason(delivery)
                        : describeDeliveryState(delivery.state)}</span
                    >
                    {#if delivery.state === 'queued' && delivery.note}
                      <span class="delivery__note">{delivery.note}</span>
                    {/if}
                  </span>
                {/each}
              </div>
            {/if}
          </article>
        {/each}
      </div>
    {/each}
  </div>
{/if}

<style>
  /* Every row has the same top margin, so a sibling leaving changes no margin (which would stop
     scroll anchoring); the stack's negative margin collapses with the first row's to 0. */
  .msg-stack {
    margin-block-start: calc(-1 * var(--space-3));
  }

  .msg {
    margin-block-start: var(--space-3);
  }

  /* Block rows, not flex: WebKit re-lays out every flex row when one row is added. */
  .msg > * + * {
    margin-block-start: 0;
  }

  .msg[data-from='system'] {
    padding-left: var(--space-2);
    border-left: var(--line-width-strong) solid var(--line-strong);
  }

  .msg__head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-2);
    font-size: var(--text-xs);
  }

  /* A window row always holds the badge's box, so the head wraps the same with or without it. */
  .msg__badge-slot {
    flex: 0 0 auto;
    width: var(--icon-sm);
    height: var(--icon-sm);
  }

  .msg__name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: var(--weight-semibold);
  }

  .msg__kind {
    color: var(--fg-muted);
  }

  .msg__broadcast {
    padding: 0 var(--space-1);
    border-radius: var(--radius-sm);
    background-color: var(--accent);
    color: var(--on-accent);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .msg__time {
    margin-left: auto;
    color: var(--fg-muted);
    font-variant-numeric: tabular-nums;
  }

  .msg__body {
    margin-inline: 0;
    margin-block-end: 0;
    line-height: var(--leading-long);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .msg__mention {
    color: var(--accent);
    font-weight: var(--weight-semibold);
  }

  .msg__deliveries {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .delivery {
    display: inline-flex;
    align-items: baseline;
    gap: var(--space-1);
    max-width: 100%;
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-full);
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .delivery__to {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--font-mono);
  }

  .delivery[data-tone='active'] {
    border-color: var(--line-strong);
    color: var(--fg-default);
  }

  .delivery[data-tone='unknown'] {
    border-style: dashed;
  }
</style>

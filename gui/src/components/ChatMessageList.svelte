<script lang="ts">
  /**
   * The messages of the chat drawer's list, one row per view, in a block per
   * chunk. A runes component, so a chunk or row that is the same object as
   * before is not drawn again; it holds no state of its own.
   *
   * One row is a stop for Tab, and what is in it (code, the button of a long
   * message) comes after it; the drawer moves the stop.
   */
  import Icon from './Icon.svelte';
  import StatusBadge from './StatusBadge.svelte';
  import type { ChatDeliveryView, ChatRowChunk, ChatRowView } from '../chat/chat-store';
  import type { ChatBlock, ChatRun } from '../chat/message-format';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { IconName } from '../icons/icon-paths';
  import {
    chat,
    describeChatPostedAt,
    describeDeliveryState,
    describeUndeliveredUnknownReason,
  } from '../ui-messages';

  interface Props {
    /** The chunks of rows to draw, ascending by seq. */
    chunks: readonly ChatRowChunk[];
    /** The seq of the row Tab stops at, `null` for none. */
    tabStop: number | null;
    /** The seqs of the long messages shown whole. */
    expanded: ReadonlySet<number>;
    /** Called with a long message's seq and its button to show it whole or its start only. */
    onToggle: (seq: number, button: HTMLElement) => void;
  }

  const { chunks, tabStop, expanded, onToggle }: Props = $props();

  /** Who wrote a message: the name, how it is read out, and the icon of a sender that is no window. */
  interface Sender {
    readonly name: UiText | DisplayLine;
    readonly spoken: UiText;
    readonly mark: { readonly icon: IconName; readonly kind: UiText } | null;
  }

  function ownSender(name: UiText, icon: IconName, kind: UiText): Sender {
    return { name, spoken: chat.ownSender(name, kind), mark: { icon, kind } };
  }

  // By the kind the daemon gives, never by the name: a window can be called anything.
  const YOU = ownSender(chat.senderYou, 'user', chat.kindYou);
  const YAGURA = ownSender(chat.senderYagura, 'info', chat.kindYagura);
  const EXTERNAL = ownSender(chat.senderExternal, 'plug', chat.kindExternal);

  function senderOf({ message, senderId }: ChatRowView): Sender {
    switch (message.from_kind) {
      case 'user':
        return YOU;
      case 'window':
        return {
          name: message.displayFromName,
          spoken: chat.windowSender(message.displayFromName, senderId),
          mark: null,
        };
      case 'system':
        return YAGURA;
      case 'external':
        return EXTERNAL;
      default: {
        const unreachable: never = message.from_kind;
        return unreachable;
      }
    }
  }

  function toUserWords({ toUser }: ChatRowView): UiText | null {
    switch (toUser) {
      case 'asks':
        return chat.asksYou;
      case 'asked':
        return chat.askedYou;
      default:
        return null;
    }
  }

  function takenBy(view: ChatRowView): readonly ChatDeliveryView[] {
    return view.deliveries.filter(({ delivery }) => delivery.state === 'delivered');
  }

  /** The stop if it is a row of `chunk`, so that moving it draws nothing in the other chunks. */
  function stopIn(chunk: ChatRowChunk): number | null {
    return chunk.views.some((view) => view.message.seq === tabStop) ? tabStop : null;
  }
</script>

{#snippet runsOf(runs: readonly ChatRun[])}
  {#each runs as run, index (index)}{#if run.kind === 'code'}<code class="msg__code"
        >{run.text}</code
      >{:else if run.kind === 'mention'}<span class="msg__mention">{run.text}</span
      >{:else}{run.text}{/if}{/each}
{/snippet}

{#snippet markOf({ mark }: Sender)}
  {#if mark !== null}<span class="msg__mark"
      ><Icon name={mark.icon} size="sm" label={mark.kind} /></span
    >{/if}
{/snippet}

{#snippet blocksOf(blocks: readonly ChatBlock[], isStop: boolean)}
  {#each blocks as block, index (index)}
    {#if block.kind === 'text'}
      <p class="msg__text">{@render runsOf(block.runs)}</p>
    {:else if block.kind === 'list'}
      <!-- Safari drops the role of a list drawn without its own marks. -->
      <ul class="msg__list" role="list">
        {#each block.items as item, at (at)}
          <li class="msg__item" data-depth={item.depth} aria-level={item.depth + 1}>
            {#if item.marker !== null}
              <span class="msg__marker">{item.marker}</span>
            {:else}
              <span class="msg__marker msg__marker--bullet" aria-hidden="true"></span>
            {/if}
            <span class="msg__item-text">{@render runsOf(item.runs)}</span>
          </li>
        {/each}
      </ul>
    {:else if block.kind === 'code'}
      <!-- What was written after the fence is in the box, so that it passes for nothing yagura says. -->
      <div class="msg__code-box">
        {#if block.info !== null}
          <div class="msg__code-info">{block.info}</div>
        {/if}
        <!-- It scrolls sideways, so the keyboard must reach it. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <pre
          class="msg__code-block"
          role="group"
          aria-label={chat.codeLabel}
          tabindex={isStop ? 0 : -1}>{block.text}</pre>
      </div>
    {/if}
  {/each}
{/snippet}

<!-- Rows sit in seq chunks so one row entering or leaving lays out one chunk, not every row. -->
{#each chunks as chunk (chunk.key)}
  {@const chunkStop = stopIn(chunk)}
  <div class="msg-chunk">
    {#each chunk.views as view (view.message.seq)}
      {@const seq = view.message.seq}
      {@const isStop = seq === chunkStop}
      {@const sender = senderOf(view)}
      {@const toUser = toUserWords(view)}
      {@const postedAt = describeChatPostedAt(view.message.at_ms)}
      {@const taken = takenBy(view)}
      <!-- The rows are walked with the arrow keys, which the feed they are in listens for. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <article
        class="msg"
        class:msg--start={view.startsGroup}
        class:msg--end={view.endsGroup}
        data-seq={seq}
        data-from={view.message.from_kind}
        data-to-user={view.toUser}
        aria-label={chat.messageLabel(sender.spoken, view.toUser, postedAt)}
        tabindex={isStop ? 0 : -1}
      >
        {#if view.message.from_kind === 'system'}
          <p class="msg__notice">
            {#if toUser !== null}<span class="msg__notice-head"
                >{@render markOf(sender)}{sender.name} {toUser}</span
              >{/if}
            <span class="msg__notice-text">{view.message.body}</span>
            <time class="msg__notice-time">{postedAt}</time>
          </p>
        {:else}
          {#if view.startsGroup}
            <div class="msg__head">
              {#if view.status !== undefined}<StatusBadge
                  status={view.status}
                  variant="icon"
                  needsYou={false}
                />{/if}
              {@render markOf(sender)}
              <span class="msg__name">{sender.name}</span>
              {#if view.senderId !== null}<span class="msg__sender-id">{view.senderId}</span>{/if}
              {#if toUser !== null}<span class="msg__to">{toUser}</span>{/if}
              {#if view.message.broadcast}<span class="msg__to">{chat.broadcastMarker}</span>{/if}
              <time class="msg__time">{postedAt}</time>
            </div>
          {/if}
          <div class="msg__body">
            {#if !view.startsGroup}<time class="msg__time msg__time--later">{postedAt}</time>{/if}
            {#if view.preview === null}
              {@render blocksOf(view.blocks, isStop)}
            {:else}
              {@const isWhole = expanded.has(seq)}
              {@render blocksOf(isWhole ? view.blocks : view.preview, isStop)}
              <button
                type="button"
                class="btn btn-secondary msg__toggle"
                tabindex={isStop ? 0 : -1}
                aria-expanded={isWhole}
                onclick={(event) => onToggle(seq, event.currentTarget)}
              >
                {isWhole ? chat.showStartOfMessage : chat.showWholeMessage}
              </button>
            {/if}
          </div>
          {#if taken.length > 0}
            <div class="msg__delivered">
              {chat.deliveredTo(taken.length)}
              <!-- Safari drops the role of a list drawn without its own marks. -->
              <ul class="msg__takers" role="list">
                {#each taken as { delivery, target, targetId } (delivery.window_id)}
                  <li class="msg__taker">
                    {target}
                    {#if targetId !== null}<span class="msg__id">{targetId}</span>{/if}
                  </li>
                {/each}
              </ul>
            </div>
          {/if}
          {#if view.deliveries.length > taken.length}
            <div class="msg__deliveries">
              {#each view.deliveries as { delivery, target, targetId } (delivery.window_id)}
                {#if delivery.state !== 'delivered'}
                  <span class="delivery" class:delivery--failed={delivery.state !== 'queued'}>
                    <span class="delivery__to">{target}</span>
                    {#if targetId !== null}<span class="msg__id">{targetId}</span>{/if}
                    <span
                      >{delivery.state === 'undelivered_unknown'
                        ? describeUndeliveredUnknownReason(delivery)
                        : describeDeliveryState(delivery.state)}</span
                    >
                    {#if delivery.state === 'queued' && delivery.note}
                      <span class="delivery__note">{delivery.note}</span>
                    {/if}
                  </span>
                {/if}
              {/each}
            </div>
          {/if}
        {/if}
      </article>
    {/each}
  </div>
{/each}

<style>
  /* Block rows, not flex: WebKit re-lays out every flex row when one row is added. The rows of a
     group touch, so that the ground of a group is one piece. */
  .msg {
    padding: var(--space-1) var(--space-2);
    border: var(--line-width) solid transparent;
    border-block-width: 0;
    background-color: transparent;
    transition:
      background-color var(--dur-color) var(--ease-out),
      border-color var(--dur-color) var(--ease-out),
      color var(--dur-color) var(--ease-out);
  }

  .msg--start {
    margin-block-start: var(--space-2);
    padding-block-start: var(--space-2);
    border-block-start-width: var(--line-width);
    border-start-start-radius: var(--radius-md);
    border-start-end-radius: var(--radius-md);
  }

  .msg--end {
    padding-block-end: var(--space-2);
    border-block-end-width: var(--line-width);
    border-end-start-radius: var(--radius-md);
    border-end-end-radius: var(--radius-md);
  }

  .msg[data-from='user'] {
    background-color: var(--bg-control);
  }

  /* The weak lamp, however long it waits: the window it comes from is lit by the wait in the list. */
  .msg[data-to-user='asks'] {
    border-color: var(--lamp-weak-line);
    background-color: var(--lamp-weak);
    color: var(--on-lamp-weak);
  }

  .msg:focus-visible {
    position: relative;
    z-index: 1;
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .msg__head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 var(--space-2);
    font-size: var(--text-xs);
  }

  .msg__name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
  }

  .msg__mark {
    display: inline-flex;
    flex: 0 0 auto;
    color: var(--fg-muted);
  }

  .msg__sender-id,
  .msg__id {
    font-family: var(--font-mono);
  }

  .msg__sender-id,
  .msg__to,
  .msg__time,
  .msg__delivered,
  .msg__code-info {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .msg__time {
    margin-inline-start: auto;
    font-variant-numeric: tabular-nums;
  }

  /* The text goes around the room this takes, so nothing moves or is covered when it shows. */
  .msg__time--later {
    float: inline-end;
    margin-inline-start: var(--space-2);
    line-height: calc(var(--leading-long) * var(--text-sm));
    opacity: 0;
    transition: opacity var(--dur-color) var(--ease-out);
  }

  .msg:hover .msg__time--later,
  .msg:focus .msg__time--later,
  .msg:focus-within .msg__time--later {
    opacity: 1;
  }

  .msg[data-to-user='asks']
    :is(.msg__mark, .msg__sender-id, .msg__to, .msg__time, .msg__delivered) {
    color: inherit;
  }

  .msg[data-to-user='asks'] .msg__to {
    font-weight: var(--weight-semibold);
  }

  .msg__body {
    line-height: var(--leading-long);
    overflow-wrap: anywhere;
  }

  .msg__text {
    margin: 0;
    white-space: pre-wrap;
  }

  .msg__text ~ .msg__text {
    margin-block-start: var(--space-2);
  }

  .msg__list {
    margin: var(--space-1) 0;
    padding: 0;
    list-style: none;
  }

  .msg__item {
    display: flex;
    gap: var(--space-2);
  }

  .msg__item[data-depth='1'] {
    padding-inline-start: var(--space-4);
  }

  .msg__item[data-depth='2'] {
    padding-inline-start: calc(2 * var(--space-4));
  }

  .msg__item[data-depth='3'] {
    padding-inline-start: calc(3 * var(--space-4));
  }

  .msg__marker {
    flex: 0 0 auto;
    min-width: var(--space-3);
    font-variant-numeric: tabular-nums;
  }

  .msg__marker--bullet::before {
    content: '•';
  }

  .msg__item-text {
    min-width: 0;
    white-space: pre-wrap;
  }

  .msg__mention {
    font-weight: var(--weight-semibold);
  }

  .msg__code,
  .msg__code-box {
    border-radius: var(--radius-sm);
    background-color: var(--bg-control);
    color: var(--fg-default);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }

  .msg[data-from='user'] :is(.msg__code, .msg__code-box, .msg__taker) {
    background-color: var(--bg-canvas);
  }

  .msg__code {
    padding: 0 var(--space-1);
    -webkit-box-decoration-break: clone;
    box-decoration-break: clone;
  }

  .msg__code-box {
    margin: var(--space-1) 0;
  }

  .msg__code-info {
    padding: var(--space-1) var(--space-2) 0;
  }

  .msg__code-block {
    margin: 0;
    padding: var(--space-2);
    overflow-x: auto;
    line-height: var(--leading);
    overflow-wrap: normal;
    white-space: pre;
  }

  .msg__code-block:focus-visible {
    border-radius: var(--radius-sm);
    outline: var(--ring-width) solid var(--ring);
    outline-offset: calc(-1 * var(--ring-width));
  }

  .msg__toggle {
    display: block;
    margin-block: var(--space-1);
  }

  .msg__delivered,
  .msg__takers {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--space-1);
    min-width: 0;
  }

  .msg__takers {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  /* A ground of its own, so that it shows where each name ends. */
  .msg__taker {
    max-width: 100%;
    padding: 0 var(--space-1);
    border-radius: var(--radius-sm);
    background-color: var(--bg-control);
    color: var(--fg-default);
    overflow-wrap: anywhere;
  }

  .msg__deliveries {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    margin-block-start: var(--space-1);
  }

  .delivery {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 var(--space-1);
    max-width: 100%;
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line-strong);
    border-radius: var(--radius-md);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .delivery--failed {
    border-style: dashed;
  }

  .delivery__to {
    font-weight: var(--weight-medium);
  }

  .msg__notice {
    margin: 0;
    font-size: var(--text-xs);
    text-align: center;
    overflow-wrap: anywhere;
  }

  .msg:not([data-to-user='asks']) > .msg__notice {
    color: var(--fg-muted);
  }

  .msg__notice-head {
    display: block;
    font-weight: var(--weight-semibold);
  }

  .msg__notice-head .msg__mark {
    margin-inline-end: var(--space-1);
    vertical-align: middle;
  }

  .msg__notice-text {
    white-space: pre-wrap;
  }

  .msg__notice-time {
    margin-inline-start: var(--space-1);
    font-variant-numeric: tabular-nums;
  }

  /* System colors drop the ground, so the frame tells the lit message apart. */
  @media (forced-colors: active) {
    .msg[data-to-user='asks'] {
      border-color: Highlight;
    }
  }
</style>

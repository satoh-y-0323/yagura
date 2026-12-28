<script lang="ts">
  /**
   * One side of an approval request as a chip in a list row: who asked, or what it would act
   * on. A window's name is always drawn with its mark, which its name cannot
   * forge; a client that is no window shows an icon instead. What a request
   * names in place of a window (one not opened yet, or a chat room) has no mark,
   * only the words or the room's name its heading names it by.
   *
   * The heading, the profile and the status are hidden from the eye but still read; the mark's name says the ID. What
   * the daemon vouches for (the mark, the profile and the status) comes before the name in the
   * markup, so it is read before the name, whose characters may mimic it. It is no landmark: a
   * list of notices would otherwise hold two for every row.
   */
  import type { UiText } from '../display/ui-text';
  import type { ApprovalParty } from '../session/approval-types';
  import ApprovalPartyName from './ApprovalPartyName.svelte';
  import Icon from './Icon.svelte';
  import WindowMark from './WindowMark.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let party: ApprovalParty;
  /** What it is read out as: From or To. */
  export let heading: UiText;
</script>

<div class="approval-party" class:approval-party--untargeted={party.kind === 'untargeted'}>
  <span class="approval-party__unseen">{heading}</span>
  {#if party.kind === 'window'}
    <WindowMark mark={party.window.mark} windowId={party.window.id} showsId={false} />
  {:else if party.kind === 'external'}
    <span class="approval-party__icon"><Icon name="plug" size="sm" /></span>
  {/if}
  {#if party.profile !== null}
    <span class="approval-party__unseen">{party.profile}</span>
  {/if}
  {#if party.status !== null}
    <span class="approval-party__unseen">{party.status}</span>
  {/if}
  <span class="approval-party__name"
    ><ApprovalPartyName party={party.label} windowName="plain" /></span
  >
</div>

<style>
  .approval-party {
    position: relative;
    display: inline-flex;
    gap: var(--space-2);
    align-items: center;
    box-sizing: border-box;
    min-width: 0;
    padding: 0 var(--space-2) 0 var(--space-1);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-full);
    background-color: transparent;
  }

  .approval-party--untargeted {
    padding-left: var(--space-2);
    border-style: dashed;
    border-color: var(--line-strong);
  }

  .approval-party__icon {
    display: inline-flex;
    color: var(--fg-muted);
  }

  .approval-party__name {
    color: var(--fg-default);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .approval-party--untargeted .approval-party__name {
    color: var(--fg-muted);
  }

  /* Clipped to nothing rather than removed, so it is still read out. */
  .approval-party__unseen {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>

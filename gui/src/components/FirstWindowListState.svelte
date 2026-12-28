<script lang="ts">
  /**
   * The work area until the first window list was read: nothing at first, so a
   * quick connection does not flicker, then that yagura is connecting, or why
   * it could not and the way to try again. Display only.
   */
  import {
    describeFirstWindowListFailure,
    type FirstWindowListState,
  } from '../session/first-window-list';
  import type { StartupEnvFailure } from '../session/recovery-types';
  import { buttons, workArea } from '../ui-messages';
  import Icon from './Icon.svelte';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let state: Exclude<FirstWindowListState, { kind: 'read' }>;
  /** Why start-up resolved no instance, `null` when it did. */
  export let startupEnvFailure: StartupEnvFailure | null;
  export let onRetry: () => void;
</script>

{#if state.kind === 'failed'}
  {@const failure = describeFirstWindowListFailure(state.failure, startupEnvFailure)}
  <div class="work-state first-window-list">
    <!-- A fresh node per failure, so a retry that fails the same way is read out again. -->
    {#key state.failure}
      <div class="work-state" role="alert">
        <span class="work-state__icon first-window-list__failed"
          ><Icon name="circle-x" size="xl" /></span
        >
        <h2 class="work-state__title">{failure.title}</h2>
        <p class="work-state__body">{failure.body}</p>
      </div>
    {/key}
    {#if failure.canRetry}
      <!-- Not `disabled` while retrying: that would drop the focus the press left on it. -->
      <button
        type="button"
        class="btn btn-primary"
        aria-disabled={state.isRetrying ? 'true' : undefined}
        on:click={onRetry}
      >
        {state.isRetrying ? buttons.retrying : buttons.retry}
      </button>
    {/if}
  </div>
{:else if state.isSlow}
  <div class="work-state first-window-list" role="status">
    <span class="work-state__icon"><Icon name="layout-panel-top" size="xl" /></span>
    <h2 class="work-state__title">{workArea.connectingTitle}</h2>
    <p class="work-state__body">{workArea.connectingBody}</p>
  </div>
{/if}

<style>
  .first-window-list {
    width: min(440px, 100%);
  }

  .first-window-list__failed {
    color: var(--danger);
  }
</style>

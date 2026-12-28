<script lang="ts">
  /** The notifications and Settings, beside the search and the button for a new window. */
  import type { Surface } from '../session/shell-state';
  import { banners, nav } from '../ui-messages';
  import { keepFocus } from './focus-keeper';
  import PlaceButton from './PlaceButton.svelte';
  import PlaceMark from './PlaceMark.svelte';

  keepFocus();

  /** What the work area shows, told as the current place. */
  export let surface: Surface;
  /** Notifications that came after the list was last opened. */
  export let notificationsUnseen: number;
  export let isNotificationsOpen: boolean;
  export let onNotificationsToggle: () => void;
  /** Hands up the bell, which the Notifications list opens beside and gives focus back to. */
  export let onNotificationsButton: (element: HTMLButtonElement | undefined) => void;
  /** Whether an edit in Settings is not saved yet. */
  export let hasUnsavedSettings: boolean;
  export let onSettingsToggle: () => void;
</script>

<PlaceButton
  place="notifications"
  icon="bell"
  word={null}
  label={notificationsUnseen > 0
    ? banners.notificationsUnseen(notificationsUnseen)
    : banners.notifications}
  hasTallMark={notificationsUnseen > 0}
  isExpanded={isNotificationsOpen}
  onElement={onNotificationsButton}
  onPress={onNotificationsToggle}
>
  {#if notificationsUnseen > 0}
    <!-- The button's name carries the count, so the mark is not read twice. -->
    <PlaceMark look="pill" isOnIcon>
      <span class="sidebar-tools__count" aria-hidden="true">{notificationsUnseen}</span>
    </PlaceMark>
  {/if}
</PlaceButton>

<PlaceButton
  place="settings"
  icon="settings"
  word={null}
  label={hasUnsavedSettings ? nav.settingsUnsaved : nav.settings}
  isCurrent={surface === 'settings'}
  onPress={onSettingsToggle}
>
  {#if hasUnsavedSettings}
    <PlaceMark look="ink" isOnIcon />
  {/if}
</PlaceButton>

<style>
  .sidebar-tools__count {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 18px;
    height: 18px;
    padding: 0 var(--space-1);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-full);
    background-color: var(--bg-control-strong);
    color: var(--fg-default);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    font-variant-numeric: tabular-nums;
  }
</style>

<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The Notifications section of the Settings page: a table with one row per
   * kind of notification, what needs the user first, and a column each for the
   * app and the desktop. How they work in detail is folded below it. No
   * storage, no decision of its own -- the shell owns the preferences, what a
   * switch does and whether the system shows desktop notifications.
   */
  import Icon from './Icon.svelte';
  import SettingsSwitch from './SettingsSwitch.svelte';
  import { noticeToneMark } from './notice-tone';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type {
    NotificationPreferences,
    PreferenceColumn,
    PreferenceRow,
  } from '../notices/notification-preferences';
  import { NOTIFICATION_GROUPS } from '../settings/notification-settings-model';
  import { settings } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let preferences: NotificationPreferences;
  /** Why the system does not show desktop notifications, `null` when it is not known to block them. */
  export let desktopBlockedReason: UiText | DisplayLine | null;
  export let onSetPreference: <C extends PreferenceColumn>(
    column: C,
    row: PreferenceRow<C>,
    enabled: boolean
  ) => void;

  const idBase = `notification-settings-${++instanceCount}`;
  const inAppHeadingId = `${idBase}-in-app`;
  const desktopHeadingId = `${idBase}-desktop`;
  const blockedId = `${idBase}-blocked`;
  const warning = noticeToneMark('warning');

  function stateText(isOn: boolean): UiText {
    return isOn ? settings.notificationsOn : settings.notificationsOff;
  }
</script>

<div class="settings-section">
  <p class="settings-intro">{settings.notificationsIntro}</p>
  {#if desktopBlockedReason !== null}
    <p class="settings-notice" id={blockedId}>
      <Icon name={warning.icon} size="sm" label={warning.label} />
      <span>{desktopBlockedReason}</span>
    </p>
  {/if}
  <table class="notification-settings__table">
    <caption class="notification-settings__hidden">{settings.notificationsCaption}</caption>
    <thead>
      <tr>
        <th scope="col">{settings.notificationsColumnName}</th>
        <th scope="col" class="notification-settings__switch-cell"
          ><span id={inAppHeadingId}>{settings.notificationsColumnInApp}</span></th
        >
        <th scope="col" class="notification-settings__switch-cell"
          ><span id={desktopHeadingId}>{settings.notificationsColumnDesktop}</span></th
        >
      </tr>
    </thead>
    {#each NOTIFICATION_GROUPS as group (group.id)}
      <tbody>
        <tr class="notification-settings__group">
          <th scope="rowgroup" colspan="3">{settings.notificationsGroupHeading(group.id)}</th>
        </tr>
        {#each group.entries as entry (entry.row)}
          {@const nameId = `${idBase}-${entry.row}`}
          <tr class="notification-settings__row" data-focus-scope="notice:{entry.row}">
            <th scope="row">
              <span class="settings-row__name" id={nameId}
                >{settings.notificationsRowName(entry.row)}</span
              >
              <span class="settings-row__what" id="{nameId}-what"
                >{settings.notificationsRowDescription(entry.row)}</span
              >
            </th>
            <td
              class="notification-settings__switch-cell"
              data-label={settings.notificationsColumnInApp}
            >
              {#if entry.inApp !== null}
                {@const row = entry.inApp}
                <SettingsSwitch
                  checked={preferences.inApp[row]}
                  labelledBy="{nameId} {inAppHeadingId}"
                  describedBy="{nameId}-what"
                  data-focus-home
                  data-focus-part="in-app"
                  text={stateText(preferences.inApp[row])}
                  onToggle={() => onSetPreference('inApp', row, !preferences.inApp[row])}
                />
              {:else}
                <span class="settings-row__state notification-settings__always"
                  >{settings.notificationsInAppAlways}</span
                >
              {/if}
            </td>
            {#if entry.desktop !== null}
              {@const row = entry.desktop}
              <td
                class="notification-settings__switch-cell"
                data-label={settings.notificationsColumnDesktop}
              >
                <SettingsSwitch
                  checked={preferences.desktop[row]}
                  labelledBy="{nameId} {desktopHeadingId}"
                  describedBy={desktopBlockedReason === null
                    ? `${nameId}-what`
                    : `${nameId}-what ${blockedId}`}
                  data-focus-home={entry.inApp === null ? '' : undefined}
                  data-focus-part="desktop"
                  text={stateText(preferences.desktop[row])}
                  onToggle={() => onSetPreference('desktop', row, !preferences.desktop[row])}
                />
              </td>
            {:else}
              <td
                class="notification-settings__switch-cell notification-settings__switch-cell--none"
              >
                <span class="settings-row__state notification-settings__always" aria-hidden="true"
                  >—</span
                >
                <span class="notification-settings__hidden"
                  >{settings.notificationsNotSentToDesktop}</span
                >
              </td>
            {/if}
          </tr>
        {/each}
      </tbody>
    {/each}
  </table>
  <details class="settings-more">
    <summary class="settings-more__summary" data-focus-part="more">
      <Icon name="chevron-right" size="sm" />
      {settings.notificationsMore}
    </summary>
    <div class="settings-more__body">
      <p class="settings-intro">{settings.notificationsInAppNote}</p>
      <p class="settings-intro">{settings.notificationsDesktopNote}</p>
      <p class="settings-intro">{settings.notificationsAlwaysShown}</p>
    </div>
  </details>
</div>

<style>
  .notification-settings__hidden {
    position: absolute;
    width: var(--line-width);
    height: var(--line-width);
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  /* The rows of the other sections with a column more, so a table. */
  .notification-settings__table {
    width: 100%;
    /* Separate borders stay with a sticky heading; collapsed ones scroll away from it. */
    border-collapse: separate;
    border-spacing: 0;
  }

  .notification-settings__table thead th {
    position: sticky;
    z-index: 1;
    inset-block-start: 0;
    padding: var(--space-2) 0;
    background-color: var(--bg-canvas);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    text-align: left;
  }

  .notification-settings__group th {
    padding: var(--space-4) 0 var(--space-2);
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    text-align: left;
  }

  tbody:first-of-type .notification-settings__group th {
    padding-top: var(--space-2);
  }

  .notification-settings__row > * {
    padding-block: var(--space-3);
    border-top: var(--line-width) solid var(--line);
    vertical-align: middle;
  }

  .notification-settings__row > th {
    padding-inline: 0 var(--space-4);
    font-weight: var(--weight-regular);
    text-align: left;
  }

  .notification-settings__table .notification-settings__switch-cell {
    width: var(--settings-switch-column);
    padding-inline: 0;
    text-align: right;
  }

  /* In line with the switches, which keep this much room inside their target. */
  .notification-settings__table thead .notification-settings__switch-cell,
  .notification-settings__always {
    padding-inline: var(--space-1);
  }

  /* Narrow: the column headings give way to a label beside each switch, under the row's text. */
  @container settings (inline-size < 480px) {
    .notification-settings__table thead {
      display: none;
    }

    .notification-settings__table,
    .notification-settings__table tbody,
    .notification-settings__group,
    .notification-settings__group th {
      display: block;
    }

    .notification-settings__row {
      display: grid;
      grid-template-columns: 1fr 1fr;
      gap: 0 var(--space-4);
      padding-block: var(--space-3);
      border-top: var(--line-width) solid var(--line);
    }

    .notification-settings__row > * {
      padding-block: 0;
      border-top: none;
    }

    .notification-settings__row > th {
      grid-column: 1 / -1;
    }

    .notification-settings__table .notification-settings__switch-cell {
      display: flex;
      gap: var(--space-2);
      align-items: center;
      width: auto;
      text-align: left;
    }

    .notification-settings__switch-cell::before {
      content: attr(data-label);
      color: var(--fg-muted);
      font-size: var(--text-xs);
    }

    .notification-settings__table .notification-settings__switch-cell--none {
      display: none;
    }
  }
</style>

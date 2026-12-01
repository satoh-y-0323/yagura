<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The Notifications section of the Settings page: a table with one row per
   * kind of notification and a column each for the app and the desktop. No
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
  import { NOTIFICATION_TABLE } from '../settings/notification-settings-model';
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
  const warning = noticeToneMark('warning');
</script>

<div class="notification-settings">
  <p class="notification-settings__description">{settings.notificationsIntro}</p>
  <p class="notification-settings__description">{settings.notificationsInAppNote}</p>
  <p class="notification-settings__description">{settings.notificationsDesktopNote}</p>
  {#if desktopBlockedReason !== null}
    <!-- The cards hide the column headings, so the reason moves above the table there. -->
    <p class="notification-settings__blocked notification-settings__blocked--cards">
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
        <th
          scope="col"
          class="notification-settings__switch-cell"
          class:notification-settings__switch-cell--blocked={desktopBlockedReason !== null}
        >
          <span id={desktopHeadingId}>{settings.notificationsColumnDesktop}</span>
          {#if desktopBlockedReason !== null}
            <span class="notification-settings__blocked">
              <Icon name={warning.icon} size="sm" label={warning.label} />
              <span>{desktopBlockedReason}</span>
            </span>
          {/if}
        </th>
      </tr>
    </thead>
    <tbody>
      {#each NOTIFICATION_TABLE as entry (entry.row)}
        {@const nameId = `${idBase}-${entry.row}`}
        <tr
          class:notification-settings__row--in-app-only={entry.desktop === null}
          data-focus-scope="notice:{entry.row}"
        >
          <th scope="row">
            <span class="notification-settings__name" id={nameId}
              >{settings.notificationsRowName(entry.row)}</span
            >
            <span class="notification-settings__what"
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
                data-focus-home
                data-focus-part="in-app"
                text={null}
                onToggle={() => onSetPreference('inApp', row, !preferences.inApp[row])}
              />
            {:else}
              <span class="notification-settings__always">{settings.notificationsInAppAlways}</span>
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
                data-focus-home={entry.inApp === null ? '' : undefined}
                data-focus-part="desktop"
                text={null}
                onToggle={() => onSetPreference('desktop', row, !preferences.desktop[row])}
              />
            </td>
          {:else}
            <td class="notification-settings__switch-cell notification-settings__switch-cell--none">
              <span class="notification-settings__dash" aria-hidden="true">—</span>
              <span class="notification-settings__hidden"
                >{settings.notificationsNotSentToDesktop}</span
              >
            </td>
          {/if}
        </tr>
      {/each}
    </tbody>
  </table>
  <p class="notification-settings__description">{settings.notificationsAlwaysShown}</p>
</div>

<style>
  /* No scroll box of its own: the page's content scrolls, and the column headings stick to it. */
  .notification-settings {
    container-type: inline-size;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .notification-settings__description {
    max-width: 62ch;
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: var(--leading-sm);
  }

  .notification-settings__hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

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
    padding: var(--space-2) var(--space-2) var(--space-2) 0;
    border-bottom: var(--line-width) solid var(--line);
    background-color: var(--bg-canvas);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: 0.04em;
    text-align: left;
    text-transform: uppercase;
    vertical-align: bottom;
  }

  .notification-settings__table tbody th,
  .notification-settings__table tbody td {
    border-bottom: var(--line-width) solid var(--line);
    vertical-align: middle;
  }

  .notification-settings__table tbody tr:last-child th,
  .notification-settings__table tbody tr:last-child td {
    border-bottom: none;
  }

  .notification-settings__table tbody th {
    padding: var(--space-2) var(--space-3) var(--space-2) 0;
    font-weight: var(--weight-regular);
    text-align: left;
  }

  .notification-settings__table .notification-settings__switch-cell {
    width: 88px;
    padding-inline: 0;
    text-align: center;
  }

  .notification-settings__table thead .notification-settings__switch-cell--blocked {
    width: 180px;
  }

  .notification-settings__name {
    display: block;
    color: var(--fg-default);
    font-weight: var(--weight-medium);
  }

  .notification-settings__what {
    display: block;
    max-width: 46ch;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    line-height: var(--leading-xs);
  }

  .notification-settings__always {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .notification-settings__dash {
    color: var(--fg-faint);
  }

  .notification-settings__blocked {
    display: flex;
    gap: var(--space-1_5);
    align-items: flex-start;
    margin: var(--space-1_5) 0 0;
    color: var(--fg-default);
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
    letter-spacing: normal;
    line-height: var(--leading-xs);
    text-align: left;
    text-transform: none;
  }

  .notification-settings__blocked :global(.icon) {
    margin-top: 2px;
    color: var(--st-approval);
  }

  .notification-settings__blocked--cards {
    display: none;
  }

  /* Narrow: each row becomes a card; the column headings give way to a label beside each switch. */
  @container (inline-size < 480px) {
    .notification-settings__blocked--cards {
      display: flex;
    }

    .notification-settings__table thead {
      display: none;
    }

    .notification-settings__table,
    .notification-settings__table tbody,
    .notification-settings__table tr,
    .notification-settings__table tbody th,
    .notification-settings__table tbody td {
      display: block;
      width: auto;
    }

    .notification-settings__table tbody tr {
      display: grid;
      grid-template-columns: 1fr 1fr;
      gap: 0 var(--space-3);
      margin-bottom: var(--space-2);
      padding: var(--space-2) var(--space-3);
      border: var(--line-width) solid var(--line);
      border-radius: var(--radius-md);
    }

    .notification-settings__table tbody th {
      grid-column: 1 / -1;
      padding: 0 0 var(--space-1);
      border: none;
    }

    .notification-settings__table tbody td {
      display: flex;
      gap: var(--space-2);
      align-items: center;
      justify-content: space-between;
      padding: 0;
      border-top: var(--line-width) solid var(--line);
      border-bottom: none;
    }

    .notification-settings__table .notification-settings__switch-cell {
      width: auto;
    }

    .notification-settings__table tbody td::before {
      content: attr(data-label);
      color: var(--fg-muted);
      font-size: var(--text-xs);
    }

    .notification-settings__table tbody td.notification-settings__switch-cell--none {
      display: none;
    }

    .notification-settings__table tbody tr.notification-settings__row--in-app-only td {
      grid-column: 1 / -1;
    }

    .notification-settings__always {
      padding-block: var(--space-3);
    }
  }
</style>

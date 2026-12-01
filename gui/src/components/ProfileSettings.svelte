<script lang="ts">
  /**
   * The Profiles section of the Settings page: renders the rows
   * `profileSettingsRows` derives and reports a switch press. No IPC, no
   * decision of its own -- the shell owns the save state, the failure line
   * and every call.
   */
  import type { ProfileOption } from './add-window-dialog-types';
  import type { UiText } from '../display/ui-text';
  import type { RoleInfo } from '../ipc/plan-boundary';
  import GuidanceCopyRows from './GuidanceCopyRows.svelte';
  import ProfileDetailView from './ProfileDetailView.svelte';
  import SettingsSwitch from './SettingsSwitch.svelte';
  import type { ProfileDetailActions, ProfileDetailsState } from '../settings/profile-detail-model';
  import {
    profileSettingsRows,
    type ProfileSwitchTarget,
  } from '../settings/profile-settings-model';
  import { settings } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let profileOptions: readonly ProfileOption[];
  export let roles: readonly RoleInfo[];
  export let savingProfileId: string | null;
  export let updateFailure: UiText | null;
  export let onSetEnabled: (profile: ProfileSwitchTarget, enabled: boolean) => void;
  export let details: ProfileDetailsState;
  export let detailActions: ProfileDetailActions;

  // The shell opens a row's details to point at it, so that row is brought into view.
  function revealWhenOpen(node: HTMLElement, isOpen: boolean): { update: (next: boolean) => void } {
    const reveal = (open: boolean): void => {
      if (open) {
        node.scrollIntoView({ block: 'nearest' });
      }
    };
    reveal(isOpen);
    return { update: reveal };
  }
</script>

<div class="profile-settings">
  <p class="profile-settings__description">{settings.profilesDescription}</p>
  {#if updateFailure}
    <p class="profile-settings__failure">{updateFailure}</p>
  {/if}
  <div class="profile-settings__list">
    {#each profileSettingsRows(profileOptions, roles) as row (row.id)}
      <div
        class="profile-settings__row"
        class:profile-settings__row--off={!row.enabled}
        data-focus-scope="profile:{row.id}"
        use:revealWhenOpen={details.openId === row.id}
      >
        <div class="profile-settings__name">
          <b>{row.displayName}</b>
          <span class="profile-settings__id">{row.displayId}</span>
          {#if !row.enabled}
            <span class="profile-settings__badge">{settings.profileDisabled}</span>
          {/if}
        </div>
        <div class="profile-settings__switch-slot">
          <button
            type="button"
            class="profile-settings__details"
            aria-expanded={details.openId === row.id}
            data-focus-home
            data-focus-part="details"
            on:click={() => detailActions.onToggle(row.id)}
            >{details.openId === row.id
              ? settings.profileHideDetails
              : settings.profileShowDetails}</button
          >
          <SettingsSwitch
            checked={row.enabled}
            label={settings.profileSwitchLabel(row.displayName)}
            data-focus-part="enabled"
            text={row.enabled ? settings.profileEnabled : settings.profileDisabled}
            unavailableReason={savingProfileId === row.id ? settings.saving : null}
            onToggle={() => onSetEnabled(row, !row.enabled)}
          />
        </div>
        <div class="profile-settings__command">{row.commandLine}</div>
        <div class="profile-settings__status">
          {#if row.isReady}
            <span class="profile-settings__status-ok">{settings.profileReady}</span>
          {:else}
            <span class="profile-settings__status-missing">{row.unavailableLine}</span>
          {/if}
        </div>
        {#if row.guidance !== null}
          {@const guidance = row.guidance}
          <div class="profile-settings__guidance">
            <p class="profile-settings__guidance-text">{guidance.text}</p>
            <GuidanceCopyRows
              command={guidance.command}
              displayCommand={guidance.displayCommand}
              url={guidance.url}
              displayUrl={guidance.displayUrl}
              urlLabel={settings.profileInstallGuide}
              copyCommandLabel={settings.profileCopyCommand}
              copyUrlLabel={settings.profileCopyInstallGuide}
              onCopy={detailActions.onCopyText}
            />
          </div>
        {/if}
        {#if row.limitNote !== null}
          {@const note = row.limitNote}
          <div class="profile-settings__limits">
            <p class="profile-settings__limits-text">{settings.profileLimitsHeading}</p>
            <ul class="profile-settings__limits-list">
              <!-- A shown text is not an identity: two limits can read the same. -->
              {#each note.items as item, index (index)}
                <li>{item}</li>
              {/each}
            </ul>
            {#if note.guidance !== null}
              {@const guidance = note.guidance}
              <p class="profile-settings__limits-text profile-settings__limits-sub">
                {guidance.text}
              </p>
              <GuidanceCopyRows
                command={guidance.command}
                displayCommand={guidance.displayCommand}
                url={guidance.url}
                displayUrl={guidance.displayUrl}
                urlLabel={settings.profileLimitGuide}
                copyCommandLabel={settings.profileCopyCommand}
                copyUrlLabel={settings.profileCopyLimitGuide}
                onCopy={detailActions.onCopyText}
              />
            {/if}
          </div>
        {/if}
        {#if row.rolesUsing.length > 0}
          <p class="profile-settings__roles">{settings.profileUsedByRoles(row.rolesUsing)}</p>
        {/if}
        {#if details.openId === row.id}
          <ProfileDetailView
            detail={details.detail}
            failure={details.failure}
            platformName={details.platformName}
            isSavingCommand={details.isSavingCommand}
            commandFailure={details.commandFailure}
            onSaveCommand={(argv: string[]) => detailActions.onSaveCommand(row.id, argv)}
            onResetCommand={() => detailActions.onResetCommand(row.id)}
            onOpenModels={() => detailActions.onOpenModels(row.id)}
          />
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .profile-settings {
    display: flex;
    flex-direction: column;
    gap: var(--space-sm);
    overflow-y: auto;
  }

  .profile-settings__description {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--font-size-sm);
  }

  .profile-settings__failure {
    margin: 0;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
    border: 1px solid var(--st-approval);
    color: var(--st-approval);
    font-size: var(--font-size-sm);
  }

  .profile-settings__list {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
  }

  .profile-settings__row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: var(--space-xs) var(--space-sm);
    padding: var(--space-sm);
    border-bottom: 1px solid var(--line);
    align-items: center;
  }

  .profile-settings__row--off .profile-settings__name b,
  .profile-settings__row--off .profile-settings__command {
    color: var(--fg-muted);
    opacity: 0.6;
  }

  .profile-settings__row:last-child {
    border-bottom: none;
  }

  .profile-settings__name {
    display: flex;
    align-items: baseline;
    gap: var(--space-xs);
    flex-wrap: wrap;
    min-width: 0;
  }

  .profile-settings__id {
    font-family: var(--font-mono);
    font-size: var(--font-size-xs);
    color: var(--fg-muted);
  }

  .profile-settings__badge {
    font-size: var(--font-size-xs);
    font-weight: 600;
    padding: 0 var(--space-xs);
    border-radius: var(--radius-sm);
    background-color: var(--line);
    color: var(--fg-muted);
  }

  .profile-settings__switch-slot {
    grid-column: 2;
    grid-row: 1 / span 3;
    display: flex;
    gap: var(--space-sm);
    align-items: center;
  }

  .profile-settings__details {
    font: inherit;
    font-size: var(--font-size-sm);
    background: none;
    border: none;
    padding: 0;
    color: var(--accent);
    cursor: pointer;
  }

  .profile-settings__command {
    grid-column: 1;
    font-family: var(--font-mono);
    font-size: var(--font-size-sm);
    color: var(--fg-muted);
    overflow-wrap: anywhere;
  }

  .profile-settings__status {
    grid-column: 1;
    font-size: var(--font-size-sm);
  }

  .profile-settings__status-ok {
    color: var(--st-running);
  }

  .profile-settings__status-missing {
    color: var(--st-approval);
  }

  .profile-settings__guidance {
    grid-column: 1 / -1;
    display: flex;
    flex-direction: column;
    gap: var(--space-xs);
    padding: var(--space-sm);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
    border: 1px solid var(--st-approval);
    font-size: var(--font-size-sm);
  }

  .profile-settings__limits {
    grid-column: 1 / -1;
    display: flex;
    flex-direction: column;
    gap: var(--space-xs);
    padding: var(--space-sm);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
    border: 1px solid var(--line);
    font-size: var(--font-size-sm);
  }

  .profile-settings__limits-text {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .profile-settings__limits-sub {
    color: var(--fg-muted);
    font-size: var(--font-size-xs);
  }

  .profile-settings__limits-list {
    margin: 0;
    padding-left: 1.2rem;
    overflow-wrap: anywhere;
  }

  .profile-settings__guidance-text {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .profile-settings__roles {
    grid-column: 1 / -1;
    margin: 0;
    padding: var(--space-xs) var(--space-sm);
    border-radius: var(--radius-sm);
    background-color: var(--bg-canvas);
    border: 1px solid var(--st-approval);
    color: var(--st-approval);
    font-size: var(--font-size-sm);
  }
</style>

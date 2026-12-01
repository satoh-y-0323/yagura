<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The Profiles section of the Settings page: renders the rows
   * `profileSettingsRows` derives and reports a switch press. No IPC, no
   * decision of its own -- the shell owns the save state, the failure line
   * and every call.
   */
  import type { ProfileOption } from './add-window-dialog-types';
  import type { UiText } from '../display/ui-text';
  import type { LaunchOptionAlias, ShippedModelProfiles } from '../ipc/model-boundary';
  import type { RoleInfo } from '../ipc/plan-boundary';
  import type { ModelChoicesEntry } from '../profile/model-aliases-model';
  import GuidanceCopyRows from './GuidanceCopyRows.svelte';
  import ProfileDetailView from './ProfileDetailView.svelte';
  import SettingsSwitch from './SettingsSwitch.svelte';
  import type { ProfileDetailActions, ProfileDetailsState } from '../settings/profile-detail-model';
  import {
    isProfileSaving,
    profileRowScope,
    profileSettingsRows,
    type ProfileSaves,
    type ProfileSwitchTarget,
  } from '../settings/profile-settings-model';
  import {
    unsavedSummary,
    type DiscardDraft,
    type PutDraft,
    type SettingsDrafts,
  } from '../settings/settings-drafts';
  import { settings } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let profileOptions: readonly ProfileOption[];
  export let roles: readonly RoleInfo[];
  /** The profiles whose switch is being saved. */
  export let profileSaves: ProfileSaves;
  export let updateFailure: UiText | null;
  export let onSetEnabled: (profile: ProfileSwitchTarget, enabled: boolean) => void;
  export let details: ProfileDetailsState;
  export let detailActions: ProfileDetailActions;
  export let shippedModels: ShippedModelProfiles;
  export let modelChoices: ReadonlyMap<string, ModelChoicesEntry>;
  /** The profiles whose model aliases are being saved. */
  export let modelAliasSaves: ProfileSaves;
  export let onSelectModelProfile: (profile: string) => void;
  export let onRefreshModelChoices: (profile: string) => void;
  export let onSaveModelAliases: (profile: string, aliases: LaunchOptionAlias[]) => void;
  export let drafts: SettingsDrafts;
  export let onPutDraft: PutDraft;
  export let onDiscardDraft: DiscardDraft;
  /** Moves focus to the home of the place `scopes` names under this section, once it is drawn. */
  export let onShowHome: (scopes: readonly string[]) => void;

  $: unsavedProfiles = unsavedSummary(drafts).profiles;

  const idPrefix = `profile-settings-${++instanceCount}`;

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
    {#each profileSettingsRows(profileOptions, roles) as row, index (row.id)}
      {@const isSaving = isProfileSaving(profileSaves, row.id)}
      {@const savingId = `${idPrefix}-${index}-saving`}
      <div
        class="profile-settings__row"
        class:profile-settings__row--off={!row.enabled}
        data-focus-scope={profileRowScope(row.id)}
        use:revealWhenOpen={details.openId === row.id}
      >
        <div class="profile-settings__name">
          <b>{row.displayName}</b>
          <span class="profile-settings__id">{row.displayId}</span>
          {#if !row.enabled}
            <span class="profile-settings__badge">{settings.profileDisabled}</span>
          {/if}
          {#if unsavedProfiles.has(row.id)}
            <span class="profile-settings__unsaved">{settings.unsavedTag}</span>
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
            unavailableReasonId={isSaving ? savingId : null}
            onToggle={() => onSetEnabled(row, !row.enabled)}
          />
          {#if isSaving}
            <span id={savingId} class="profile-settings__saving">{settings.saving}</span>
          {/if}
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
            profileId={row.id}
            {profileOptions}
            detail={details.detail}
            failure={details.failure}
            platformName={details.platformName}
            isSavingCommand={details.isSavingCommand}
            commandFailure={details.commandFailure}
            onSaveCommand={(argv: string[]) => detailActions.onSaveCommand(row.id, argv)}
            onResetCommand={() => detailActions.onResetCommand(row.id)}
            onRetry={() => detailActions.onRetryDetail(row.id)}
            {shippedModels}
            {modelChoices}
            isSavingModelAliases={isProfileSaving(modelAliasSaves, row.id)}
            {onSelectModelProfile}
            {onRefreshModelChoices}
            {onSaveModelAliases}
            {drafts}
            {onPutDraft}
            {onDiscardDraft}
            onShowHome={(scopes: readonly string[]) =>
              onShowHome([profileRowScope(row.id), ...scopes])}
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

  /* Told in words, so the mark does not rest on its colour. */
  .profile-settings__unsaved {
    font-size: var(--font-size-xs);
    font-weight: 600;
    padding: 0 var(--space-xs);
    border: var(--line-width) solid currentColor;
    border-radius: var(--radius-sm);
    color: var(--st-approval);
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

  .profile-settings__saving {
    font-size: var(--font-size-xs);
    color: var(--fg-muted);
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

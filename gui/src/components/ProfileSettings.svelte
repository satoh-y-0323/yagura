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
  import Icon from './Icon.svelte';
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

<div class="settings-section">
  <p class="settings-intro">{settings.profilesDescription}</p>
  {#if updateFailure}
    <p class="settings-notice" role="alert">
      <Icon name="circle-exclamation-point" size="sm" />
      <span>{updateFailure}</span>
    </p>
  {/if}
  <div class="settings-rows">
    {#each profileSettingsRows(profileOptions, roles) as row, index (row.id)}
      {@const isSaving = isProfileSaving(profileSaves, row.id)}
      {@const rowId = `${idPrefix}-${index}`}
      {@const isOpen = details.openId === row.id}
      <div
        class="settings-row"
        data-focus-scope={profileRowScope(row.id)}
        use:revealWhenOpen={isOpen}
      >
        <div class="settings-row__text">
          <div class="settings-row__name">
            <span id="{rowId}-name">{row.displayName}</span>
            <span class="settings-mono">{row.displayId}</span>
          </div>
          <span class="settings-row__what" id="{rowId}-what"
            >{settings.profileRowNote(row.displayName)}</span
          >
        </div>
        <div class="settings-row__side">
          {#if unsavedProfiles.has(row.id)}
            <span class="settings-tag">{settings.unsavedTag}</span>
          {/if}
          <span
            id="{rowId}-state"
            class="settings-row__state profile-settings__state"
            class:profile-settings__state--warn={!row.isReady}
          >
            {#if !row.isReady}
              <Icon name="triangle-exclamation-point" size="sm" />
            {/if}
            {row.stateLabel}
          </span>
          {#if isSaving}
            <span id="{rowId}-saving" class="settings-row__state">{settings.saving}</span>
          {/if}
          <button
            type="button"
            class="btn btn-ghost"
            aria-expanded={isOpen}
            id="{rowId}-details"
            aria-labelledby="{rowId}-name {rowId}-details"
            data-focus-home
            data-focus-part="details"
            on:click={() => detailActions.onToggle(row.id)}
            >{isOpen ? settings.profileHideDetails : settings.profileShowDetails}</button
          >
          <SettingsSwitch
            checked={row.enabled}
            label={settings.profileSwitchLabel(row.displayName)}
            data-focus-part="enabled"
            describedBy="{rowId}-what {rowId}-state"
            text={row.enabled ? settings.profileEnabled : settings.profileDisabled}
            unavailableReasonId={isSaving ? `${rowId}-saving` : null}
            onToggle={() => onSetEnabled(row, !row.enabled)}
          />
        </div>
        <code class="settings-row__below settings-mono">{row.commandLine}</code>
        {#if row.unavailableLine !== null}
          <p class="settings-row__below profile-settings__note">{row.unavailableLine}</p>
        {/if}
        {#if row.guidance !== null}
          {@const guidance = row.guidance}
          <div class="settings-row__below profile-settings__guidance">
            <p>{guidance.text}</p>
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
          <div class="settings-row__below profile-settings__guidance">
            <p>{settings.profileLimitsHeading}</p>
            <ul>
              <!-- A shown text is not an identity: two limits can read the same. -->
              {#each note.items as item, index (index)}
                <li>{item}</li>
              {/each}
            </ul>
            {#if note.guidance !== null}
              {@const guidance = note.guidance}
              <p>{guidance.text}</p>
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
          <p class="settings-row__below profile-settings__note">
            <Icon name="triangle-exclamation-point" size="sm" />
            <span>{settings.profileUsedByRoles(row.rolesUsing)}</span>
          </p>
        {/if}
        {#if isOpen}
          <div class="settings-row__below">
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
          </div>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .profile-settings__state {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }

  .profile-settings__state--warn {
    color: var(--fg-default);
  }

  .profile-settings__note {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .profile-settings__note > :global(.icon) {
    margin-top: calc((1lh - var(--icon-sm)) / 2);
  }

  .profile-settings__guidance {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    font-size: var(--text-sm);
    line-height: var(--leading);
    overflow-wrap: anywhere;
  }

  .profile-settings__guidance > p,
  .profile-settings__guidance > ul {
    margin: 0;
  }

  .profile-settings__guidance > ul {
    padding-left: var(--space-4);
  }
</style>

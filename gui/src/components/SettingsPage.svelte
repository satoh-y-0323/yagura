<script lang="ts">
  /**
   * The Settings page, shown in the work area in place of the windows: a nav
   * of the sections beside the section it shows. It owns no section state, no
   * IPC and no decision of its own -- the shell holds the section shown, the
   * save state, the failure lines and every call, and this only renders what
   * it is handed. The look of a section, its rows included, is in
   * `styles/components.css`.
   */
  import type { ProfileOption } from './add-window-dialog-types';
  import AppearanceSettings from './AppearanceSettings.svelte';
  import Icon from './Icon.svelte';
  import IconButton from './IconButton.svelte';
  import ProfileSettings from './ProfileSettings.svelte';
  import RolesEditor from './RolesEditor.svelte';
  import ApprovalSettings from './ApprovalSettings.svelte';
  import IntegrationSettings from './IntegrationSettings.svelte';
  import KeyboardSettings from './KeyboardSettings.svelte';
  import NotificationSettings from './NotificationSettings.svelte';
  import { keepFocus, provideFocusRoot } from './focus-keeper';
  import { closeOnEscape } from './panel-focus';
  import type { UiText } from '../display/ui-text';
  import type { DisplayLine } from '../display/untrusted-text';
  import type { LaunchOptionAlias, ShippedModelProfiles } from '../ipc/model-boundary';
  import type { RoleDetail, RoleEntry, RoleInfo } from '../ipc/plan-boundary';
  import type { ApprovalSettingsInfo } from '../ipc/session-client';
  import type {
    McpRegistrationAction,
    McpRegistrationResultPayload,
    McpRegistrationsListed,
    McpRegistrationStatusInfo,
  } from '../ipc/mcp-registration-boundary';
  import type { KeyboardPlatform } from '../keymap/keyboard-platform';
  import type { Keys } from '../keymap/keymap-model';
  import type { KeymapSaveFailureKind } from '../keymap/keymap-store';
  import type { KeymapLoadStatus } from '../settings/keyboard-settings-model';
  import type {
    NotificationPreferences,
    PreferenceColumn,
    PreferenceRow,
  } from '../notices/notification-preferences';
  import type { ProfileDetailActions, ProfileDetailsState } from '../settings/profile-detail-model';
  import type { ModelChoicesEntry } from '../profile/model-aliases-model';
  import type { ProfileSaves, ProfileSwitchTarget } from '../settings/profile-settings-model';
  import {
    SETTINGS_SECTIONS,
    settingsSectionScope,
    type SettingsSection,
  } from '../settings/settings-sections';
  import {
    unsavedSummary,
    type DiscardDraft,
    type PutDraft,
    type SettingsDrafts,
  } from '../settings/settings-drafts';
  import type { AppThemeOption } from '../theme/window-theme-options';
  import { buttons, settings } from '../ui-messages';

  export let section: SettingsSection;
  export let onSelectSection: (section: SettingsSection) => void;
  export let onClose: () => void;
  export let appThemeValue: string;
  export let appThemeOptions: readonly AppThemeOption[];
  export let onChooseAppTheme: (value: string) => void;
  export let themesFilePath: string | null;
  export let vendorAssignments: Readonly<Record<string, string>>;
  export let onCopyText: (text: string) => void;
  export let profileOptions: readonly ProfileOption[];
  export let roles: readonly RoleInfo[];
  /** Whether the role table was read at least once. */
  export let rolesKnown: boolean;
  /** Why the last read of the role table failed, `null` after a success. */
  export let rolesReadFailure: UiText | null;
  /** The role a task without a role of its own falls back to, `null` for none. */
  export let defaultRole: string | null;
  export let onSaveRoles: (roles: RoleEntry[], defaultRole: string | null) => void;
  /** Reads one role's row and prompt, for the prompt field of a role row. */
  export let onReadRole: (name: string) => Promise<RoleDetail>;
  /** Tells that a role's prompt could not be read. */
  export let onReadRoleFailure: (error: unknown) => void;
  /** Whether a save of the role table is in flight. */
  export let isSavingRoles: boolean;
  /** The launch profiles a role's profile is chosen from: the enabled ones. */
  export let roleProfileOptions: ProfileOption[];
  export let profileSaves: ProfileSaves;
  export let updateFailure: UiText | null;
  export let onSetProfileEnabled: (profile: ProfileSwitchTarget, enabled: boolean) => void;
  export let profileDetails: ProfileDetailsState;
  export let profileDetailActions: ProfileDetailActions;
  export let shippedModels: ShippedModelProfiles;
  export let modelChoices: ReadonlyMap<string, ModelChoicesEntry>;
  export let modelAliasSaves: ProfileSaves;
  export let onSelectModelProfile: (profile: string) => void;
  export let onRefreshModelChoices: (profile: string) => void;
  export let onSaveModelAliases: (profile: string, aliases: LaunchOptionAlias[]) => void;
  export let approvalSettings: ApprovalSettingsInfo | null;
  export let approvalNotice: UiText | null;
  export let isApprovalReadOnly: boolean;
  export let isApprovalSaving: boolean;
  export let approvalUpdateFailure: UiText | null;
  export let onSetAutoApprove: (tool: string, autoApprove: boolean) => void;
  export let onSetPlanApprovalRequired: (required: boolean) => void;
  export let integrationsListed: McpRegistrationsListed | null;
  export let integrationStatuses: ReadonlyMap<string, McpRegistrationStatusInfo>;
  export let integrationRunning: string | null;
  export let integrationResults: ReadonlyMap<string, McpRegistrationResultPayload>;
  export let integrationsNotice: UiText | null;
  export let integrationsFailure: UiText | null;
  export let onRunMcpRegistration: (profile: string, action: McpRegistrationAction) => void;
  export let keys: Keys;
  export let platform: KeyboardPlatform;
  export let loadStatus: KeymapLoadStatus;
  export let saveFailure: KeymapSaveFailureKind | null;
  export let keyFilePath: string | null;
  export let onBeginRecording: (onResult: (chord: string | null) => void) => void;
  export let onCancelRecording: () => void;
  export let onCommit: (edit: (keys: Keys) => Keys) => Promise<boolean>;
  export let notificationPreferences: NotificationPreferences;
  export let desktopNoticesBlockedReason: UiText | DisplayLine | null;
  export let onSetNotificationPreference: <C extends PreferenceColumn>(
    column: C,
    row: PreferenceRow<C>,
    enabled: boolean
  ) => void;
  /** Every unsaved edit; the shell holds them so they outlive the page. */
  export let drafts: SettingsDrafts;
  export let onPutDraft: PutDraft;
  export let onDiscardDraft: DiscardDraft;
  /** Moves focus to the home of the place `scopes` names under the section shown, once it is drawn. */
  export let onShowHome: (scopes: readonly string[]) => void;

  $: unsavedSections = unsavedSummary(drafts).sections;

  /** The nav's text and the section's heading, keyed by section. */
  const SECTION_LABELS: Record<SettingsSection, UiText> = {
    appearance: settings.appearanceSection,
    profiles: settings.profilesSection,
    roles: settings.rolesSection,
    permissions: settings.permissionsSection,
    integrations: settings.integrationsSection,
    keyboard: settings.keyboardSection,
    notifications: settings.notificationsSection,
  };

  provideFocusRoot();
  keepFocus();
</script>

<section
  class="settings-page"
  data-focus-root="settings"
  use:closeOnEscape={onClose}
  aria-label={settings.panelTitle}
>
  <div class="settings-page__layout">
    <div class="settings-page__side">
      <h1 class="settings-page__title" tabindex="-1" data-focus-heading>
        {settings.panelTitle}
      </h1>
      <nav class="settings-page__nav" aria-label={settings.sectionsNav}>
        {#each SETTINGS_SECTIONS as entry (entry)}
          <button
            type="button"
            class="settings-page__nav-item"
            aria-current={section === entry ? 'page' : undefined}
            data-focus-home={section === entry ? '' : undefined}
            on:click={() => onSelectSection(entry)}
            >{SECTION_LABELS[entry]}{#if unsavedSections.has(entry)}
              <span class="settings-tag settings-page__unsaved">{settings.unsavedTag}</span
              >{/if}</button
          >
        {/each}
      </nav>
    </div>

    <div class="settings-page__content">
      <div class="settings-page__section" data-focus-scope={settingsSectionScope(section)}>
        <h2 class="settings-page__heading" tabindex="-1" data-focus-heading data-focus-home>
          {SECTION_LABELS[section]}
        </h2>
        {#if section === 'appearance'}
          <AppearanceSettings
            {appThemeValue}
            {appThemeOptions}
            {onChooseAppTheme}
            {themesFilePath}
            {vendorAssignments}
            {onCopyText}
          />
        {:else if section === 'profiles'}
          <ProfileSettings
            {profileOptions}
            {roles}
            {profileSaves}
            {updateFailure}
            onSetEnabled={onSetProfileEnabled}
            details={profileDetails}
            detailActions={profileDetailActions}
            {shippedModels}
            {modelChoices}
            {modelAliasSaves}
            {onSelectModelProfile}
            {onRefreshModelChoices}
            {onSaveModelAliases}
            {drafts}
            {onPutDraft}
            {onDiscardDraft}
            {onShowHome}
          />
        {:else if section === 'roles'}
          <RolesEditor
            {roles}
            isKnown={rolesKnown}
            readFailure={rolesReadFailure}
            {defaultRole}
            onSave={onSaveRoles}
            isSaving={isSavingRoles}
            profileOptions={roleProfileOptions}
            knownProfiles={profileOptions}
            {onReadRole}
            onReadFailure={onReadRoleFailure}
            {drafts}
            {onPutDraft}
            {onDiscardDraft}
            {onShowHome}
          />
        {:else if section === 'permissions'}
          <ApprovalSettings
            info={approvalSettings}
            notice={approvalNotice}
            isReadOnly={isApprovalReadOnly}
            isSaving={isApprovalSaving}
            updateFailure={approvalUpdateFailure}
            {onSetAutoApprove}
            {onSetPlanApprovalRequired}
          />
        {:else if section === 'integrations'}
          <IntegrationSettings
            listed={integrationsListed}
            statuses={integrationStatuses}
            running={integrationRunning}
            results={integrationResults}
            notice={integrationsNotice}
            failure={integrationsFailure}
            onRun={onRunMcpRegistration}
          />
        {:else if section === 'keyboard'}
          <KeyboardSettings
            {keys}
            {platform}
            {loadStatus}
            {saveFailure}
            {keyFilePath}
            {onBeginRecording}
            {onCancelRecording}
            {onCommit}
          />
        {:else if section === 'notifications'}
          <NotificationSettings
            preferences={notificationPreferences}
            desktopBlockedReason={desktopNoticesBlockedReason}
            onSetPreference={onSetNotificationPreference}
          />
        {/if}
      </div>
    </div>
  </div>

  <IconButton class="settings-page__close" label={buttons.close} on:click={onClose}
    ><Icon name="x" /></IconButton
  >
</section>

<style>
  /* Fills the work area in place of the windows; the notice lane stays below it. */
  .settings-page {
    position: relative;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    display: flex;
    container: settings / inline-size;
    background-color: var(--bg-canvas);
  }

  .settings-page__layout {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    display: grid;
    grid-template-columns: var(--settings-nav-width) minmax(0, 1fr);
  }

  .settings-page__side {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-4) var(--space-2);
    border-right: var(--line-width) solid var(--line);
    overflow-y: auto;
  }

  .settings-page__title {
    margin: 0 0 var(--space-1) var(--space-2);
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
  }

  .settings-page__nav {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .settings-page__nav-item {
    position: relative;
    min-height: var(--button-height);
    padding: var(--space-1) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg-default);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    white-space: nowrap;
    cursor: pointer;
  }

  .settings-page__unsaved {
    margin-left: var(--space-1);
  }

  .settings-page__nav-item:hover {
    background-color: var(--bg-control);
  }

  .settings-page__nav-item:focus-visible {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: 0;
  }

  .settings-page__nav-item[aria-current='page'] {
    background-color: var(--bg-control-strong);
    font-weight: var(--weight-semibold);
  }

  /* The line beside the item tells the section shown without relying on its fill. */
  .settings-page__nav-item[aria-current='page']::before {
    content: '';
    position: absolute;
    top: var(--space-1);
    bottom: var(--space-1);
    left: 0;
    width: var(--line-width-strong);
    border-radius: var(--radius-full);
    background-color: var(--accent);
  }

  .settings-page__content {
    min-width: 0;
    min-height: 0;
    /* The one box of the page that scrolls down. What a section takes out of its flow stays in it, or it
       would stretch the page and give that a bar of its own. */
    position: relative;
    overflow-y: auto;
  }

  .settings-page__section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    max-width: var(--settings-column);
    /* On the right it keeps clear of the close button, which stays while the section scrolls. */
    padding: var(--space-4) var(--space-10) var(--space-6) var(--space-6);
  }

  .settings-page__heading {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: var(--weight-semibold);
  }

  :global(.settings-page__close) {
    position: absolute;
    top: var(--space-2);
    right: var(--space-2);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: none;
    background: none;
    color: var(--fg-muted);
    cursor: pointer;
  }

  /* Narrow: the nav becomes one row above the section, scrolled sideways rather than wrapped. */
  @container (inline-size < 640px) {
    .settings-page__layout {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr);
    }

    .settings-page__side {
      position: relative;
      gap: var(--space-1);
      padding: var(--space-3) var(--space-3) 0;
      border-right: none;
      border-bottom: var(--line-width) solid var(--line);
      overflow: visible;
    }

    .settings-page__title {
      margin-left: 0;
    }

    .settings-page__nav {
      flex-direction: row;
      gap: var(--space-1);
      overflow-x: auto;
      scrollbar-width: none;
    }

    .settings-page__side::after {
      content: '';
      position: absolute;
      right: 0;
      bottom: 0;
      width: var(--space-10);
      height: var(--space-6);
      background: linear-gradient(to right, transparent, var(--bg-canvas));
      pointer-events: none;
    }

    .settings-page__nav-item {
      border-bottom: var(--line-width-strong) solid transparent;
      border-radius: 0;
    }

    .settings-page__nav-item[aria-current='page'] {
      border-bottom-color: var(--accent);
      background: none;
    }

    .settings-page__nav-item[aria-current='page']::before {
      content: none;
    }

    .settings-page__section {
      padding: var(--space-3) var(--space-4) var(--space-6);
    }
  }

  /* Forced colors paint every fill alike, so the section shown needs a system color of its own. */
  @media (forced-colors: active) {
    .settings-page__nav-item[aria-current='page']::before {
      background-color: Highlight;
    }

    .settings-page__nav-item[aria-current='page'] {
      border-bottom-color: Highlight;
    }
  }
</style>

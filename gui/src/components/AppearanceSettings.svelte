<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The Appearance section of the Settings page: the app theme, chosen by a
   * sample of each, where the themes file is, and which vendor has a terminal
   * theme of its own. No IPC, no store and no decision of its own -- the shell
   * owns the selection, the path and the copy.
   */
  import Icon from './Icon.svelte';
  import ThemeSample from './ThemeSample.svelte';
  import type { UiText } from '../display/ui-text';
  import {
    formatPathForDisplay,
    sanitizeForDisplay,
    type DisplayLine,
  } from '../display/untrusted-text';
  import { isBuiltInSelection, type BuiltInSelection } from '../theme/theme-resolve';
  import type { AppThemeOption } from '../theme/window-theme-options';
  import { describeThemeName, settings } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let appThemeValue: string;
  export let appThemeOptions: readonly AppThemeOption[];
  export let onChooseAppTheme: (value: string) => void;
  /** Where this instance reads `themes.toml`, `null` when it has no config folder. */
  export let themesFilePath: string | null;
  /** The theme each vendor's windows use, keyed by vendor, as the themes file names them. */
  export let vendorAssignments: Readonly<Record<string, string>>;
  export let onCopyText: (text: string) => void;

  const idBase = `appearance-settings-${++instanceCount}`;
  const themeHeadingId = `${idBase}-theme`;
  const radioName = `${idBase}-app-theme`;

  const BUILT_IN_NOTES: Record<BuiltInSelection, UiText> = {
    system: settings.appearanceSystemNote,
    light: settings.appearanceLightNote,
    dark: settings.appearanceDarkNote,
  };

  let vendorRows: readonly {
    vendor: string;
    displayVendor: DisplayLine;
    displayTheme: UiText | DisplayLine;
  }[];
  $: vendorRows = Object.entries(vendorAssignments).map(([vendor, theme]) => ({
    vendor,
    displayVendor: sanitizeForDisplay(vendor),
    displayTheme: describeThemeName(theme),
  }));
  $: chosenTheme = appThemeOptions.find((option) => option.value === appThemeValue);
</script>

<div class="settings-section">
  <p class="settings-intro">{settings.appearanceDescription}</p>

  <div class="settings-rows">
    <div class="settings-row">
      <div class="settings-row__text">
        <span class="settings-row__name" id={themeHeadingId}>{settings.appearanceThemeHeading}</span
        >
        <span class="settings-row__what">{settings.appearanceThemeNote}</span>
      </div>
      {#if chosenTheme !== undefined}
        <div class="settings-row__side">
          <span class="settings-row__state">{chosenTheme.label}</span>
        </div>
      {/if}
      <div
        class="settings-row__below appearance-settings__themes"
        role="radiogroup"
        aria-labelledby={themeHeadingId}
      >
        {#each appThemeOptions as option, index (option.value)}
          {@const noteId = `${idBase}-note-${index}`}
          <div class="appearance-settings__theme" data-focus-scope="theme:{option.value}">
            <!-- The description stays out of the label: some screen readers add a label's text to any other name. -->
            <label class="appearance-settings__choice">
              <input
                class="appearance-settings__radio"
                type="radio"
                name={radioName}
                value={option.value}
                checked={option.value === appThemeValue}
                aria-describedby={noteId}
                data-focus-home
                on:change={() => onChooseAppTheme(option.value)}
              />
              <ThemeSample palettes={option.samples} />
              <span class="appearance-settings__theme-name">{option.label}</span>
              {#if option.value === appThemeValue}
                <span class="appearance-settings__check"><Icon name="check" size="sm" /></span>
              {/if}
            </label>
            <span class="settings-row__what appearance-settings__note" id={noteId}
              >{isBuiltInSelection(option.value)
                ? BUILT_IN_NOTES[option.value]
                : settings.appearanceUserThemeNote}</span
            >
          </div>
        {/each}
      </div>
    </div>

    <div class="settings-row">
      <div class="settings-row__text">
        <span class="settings-row__name">{settings.appearanceThemesFileHeading}</span>
        <span class="settings-row__what"
          >{themesFilePath === null
            ? settings.appearanceNoThemesFile
            : settings.appearanceThemesFileNote}</span
        >
      </div>
      {#if themesFilePath !== null}
        {@const path = themesFilePath}
        <div class="settings-row__side">
          <button type="button" class="btn btn-secondary" on:click={() => onCopyText(path)}
            >{settings.appearanceCopyPath}</button
          >
        </div>
        <code class="settings-row__below settings-mono appearance-settings__path"
          >{formatPathForDisplay(path)}</code
        >
      {/if}
    </div>
  </div>

  <div class="settings-group">
    <h3 class="settings-group__heading">{settings.appearanceVendorHeading}</h3>
    <p class="settings-intro">{settings.appearanceVendorNote}</p>
    {#if vendorRows.length > 0}
      <div class="settings-rows">
        {#each vendorRows as row (row.vendor)}
          <div class="settings-row">
            <div class="settings-row__text">
              <span class="settings-row__name">{row.displayVendor}</span>
              <span class="settings-row__what">{settings.appearanceVendorRowNote}</span>
            </div>
            <div class="settings-row__side">
              <span class="settings-row__state">{row.displayTheme}</span>
            </div>
          </div>
        {/each}
      </div>
    {:else}
      <p class="settings-intro">{settings.appearanceNoVendorThemes}</p>
    {/if}
  </div>
</div>

<style>
  .appearance-settings__themes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(var(--theme-sample-min-width), 100%), 1fr));
    gap: var(--space-3);
    margin-top: var(--space-2);
  }

  /* The radio itself is not drawn: the sample is what is pressed, and the check marks the choice. */
  .appearance-settings__theme {
    position: relative;
    min-width: 0;
    padding: var(--space-2);
    border-radius: var(--radius-md);
    box-shadow: inset 0 0 0 var(--line-width) var(--line-strong);
  }

  .appearance-settings__choice {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    cursor: pointer;
  }

  /* The description under it can be pressed as well. */
  .appearance-settings__choice::after {
    content: '';
    position: absolute;
    inset: 0;
  }

  .appearance-settings__theme:hover {
    background-color: var(--bg-control);
  }

  .appearance-settings__theme:has(.appearance-settings__radio:checked) {
    box-shadow: inset 0 0 0 var(--line-width-strong) var(--fg-default);
  }

  .appearance-settings__theme:has(.appearance-settings__radio:focus-visible) {
    outline: var(--ring-width) solid var(--ring);
    outline-offset: var(--ring-offset);
  }

  .appearance-settings__radio {
    position: absolute;
    width: var(--line-width);
    height: var(--line-width);
    margin: 0;
    opacity: 0;
  }

  .appearance-settings__note {
    /* Clear of the check in the corner. */
    padding-right: var(--space-4);
  }

  .appearance-settings__theme-name {
    overflow-wrap: anywhere;
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
  }

  .appearance-settings__check {
    position: absolute;
    right: var(--space-2);
    bottom: var(--space-2);
    display: flex;
    color: var(--fg-default);
  }

  .appearance-settings__path {
    user-select: text;
  }

  @media (forced-colors: active) {
    .appearance-settings__theme {
      border: var(--line-width) solid CanvasText;
    }

    .appearance-settings__theme:has(.appearance-settings__radio:checked) {
      border-color: Highlight;
    }

    .appearance-settings__check {
      color: Highlight;
    }
  }
</style>

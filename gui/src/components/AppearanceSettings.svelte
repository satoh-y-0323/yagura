<script context="module" lang="ts">
  let instanceCount = 0;
</script>

<script lang="ts">
  /**
   * The Appearance section of the Settings page: the app theme, where the
   * themes file is, and which vendor has a terminal theme of its own. No IPC,
   * no store and no decision of its own -- the shell owns the selection, the
   * path and the copy.
   */
  import Icon from './Icon.svelte';
  import type { UiText } from '../display/ui-text';
  import {
    formatPathForDisplay,
    sanitizeForDisplay,
    type DisplayLine,
  } from '../display/untrusted-text';
  import { isBuiltInSelection } from '../theme/theme-resolve';
  import type { ThemeOption } from '../theme/window-theme-options';
  import { describeThemeName, settings } from '../ui-messages';
  import { keepFocus } from './focus-keeper';

  keepFocus();

  export let appThemeValue: string;
  export let appThemeOptions: readonly ThemeOption[];
  export let onChooseAppTheme: (value: string) => void;
  /** Where this instance reads `themes.toml`, `null` when it has no config folder. */
  export let themesFilePath: string | null;
  /** The theme each vendor's windows use, keyed by vendor, as the themes file names them. */
  export let vendorAssignments: Readonly<Record<string, string>>;
  export let onCopyText: (text: string) => void;

  const idBase = `appearance-settings-${++instanceCount}`;
  const themeHeadingId = `${idBase}-theme`;
  const radioName = `${idBase}-app-theme`;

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
</script>

<div class="appearance-settings">
  <p class="appearance-settings__description">{settings.appearanceDescription}</p>

  <div class="appearance-settings__group">
    <span class="appearance-settings__label" id={themeHeadingId}
      >{settings.appearanceThemeHeading}</span
    >
    <div class="appearance-settings__themes" role="radiogroup" aria-labelledby={themeHeadingId}>
      {#each appThemeOptions as option (option.value)}
        {@const note =
          option.value === 'system'
            ? settings.appearanceSystemNote
            : isBuiltInSelection(option.value)
              ? null
              : settings.appearanceUserThemeNote}
        <label class="appearance-settings__theme" data-focus-scope="theme:{option.value}">
          <input
            class="appearance-settings__radio"
            type="radio"
            name={radioName}
            value={option.value}
            checked={option.value === appThemeValue}
            data-focus-home
            on:change={() => onChooseAppTheme(option.value)}
          />
          <span class="appearance-settings__theme-name">{option.label}</span>
          {#if note !== null}
            <span class="appearance-settings__note">{note}</span>
          {/if}
          {#if option.value === appThemeValue}
            <span class="appearance-settings__check"><Icon name="check" size="sm" /></span>
          {/if}
        </label>
      {/each}
    </div>
  </div>

  <div class="appearance-settings__group">
    <span class="appearance-settings__label">{settings.appearanceThemesFileHeading}</span>
    {#if themesFilePath !== null}
      {@const path = themesFilePath}
      <div class="appearance-settings__path">
        <code class="appearance-settings__path-value">{formatPathForDisplay(path)}</code>
        <button
          type="button"
          class="btn btn-secondary appearance-settings__copy"
          on:click={() => onCopyText(path)}>{settings.appearanceCopyPath}</button
        >
      </div>
    {:else}
      <p class="appearance-settings__note">{settings.appearanceNoThemesFile}</p>
    {/if}
  </div>

  <div class="appearance-settings__group">
    <span class="appearance-settings__label">{settings.appearanceVendorHeading}</span>
    {#if vendorRows.length > 0}
      <table class="appearance-settings__table">
        <thead>
          <tr>
            <th scope="col">{settings.appearanceVendorColumn}</th>
            <th scope="col">{settings.appearanceThemeColumn}</th>
          </tr>
        </thead>
        <tbody>
          {#each vendorRows as row (row.vendor)}
            <tr>
              <td>{row.displayVendor}</td>
              <td>{row.displayTheme}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <p class="appearance-settings__note">{settings.appearanceNoVendorThemes}</p>
    {/if}
    <p class="appearance-settings__note">{settings.appearanceVendorNote}</p>
  </div>
</div>

<style>
  .appearance-settings {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .appearance-settings__description {
    max-width: 62ch;
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }

  .appearance-settings__group {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .appearance-settings__label {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
  }

  .appearance-settings__themes {
    display: flex;
    flex-direction: column;
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-md);
    background-color: var(--bg-raised);
  }

  /* The radio itself is not drawn: the row is the press target, and the check marks the choice. */
  .appearance-settings__theme {
    position: relative;
    display: flex;
    gap: var(--space-2);
    align-items: center;
    min-height: 44px;
    padding: var(--space-2) var(--space-3);
    border-top: var(--line-width) solid var(--line);
    cursor: pointer;
  }

  .appearance-settings__theme:first-child {
    border-top: none;
  }

  .appearance-settings__theme:hover {
    background-color: var(--bg-hover);
  }

  .appearance-settings__theme:has(.appearance-settings__radio:focus-visible) {
    outline: var(--line-width-strong) solid var(--ring);
    outline-offset: calc(var(--line-width-strong) * -1);
  }

  .appearance-settings__radio {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: 0;
    opacity: 0;
  }

  .appearance-settings__theme-name {
    font-weight: var(--weight-semibold);
  }

  .appearance-settings__note {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .appearance-settings__check {
    display: flex;
    margin-left: auto;
    color: var(--accent);
  }

  .appearance-settings__path {
    display: flex;
    gap: var(--space-2);
    align-items: stretch;
  }

  .appearance-settings__path-value {
    flex: 1;
    min-width: 0;
    min-height: 44px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    padding: 0 var(--space-2);
    border: var(--line-width) solid var(--line);
    border-radius: var(--radius-sm);
    background-color: var(--bg-chrome);
    color: var(--fg-muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
    user-select: text;
  }

  .appearance-settings__copy {
    flex-shrink: 0;
    min-height: 44px;
    white-space: nowrap;
  }

  .appearance-settings__table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--text-sm);
  }

  .appearance-settings__table th {
    padding: var(--space-1_5) var(--space-2);
    border-bottom: var(--line-width) solid var(--line);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    text-align: left;
  }

  .appearance-settings__table td {
    padding: var(--space-1_5) var(--space-2);
    border-bottom: var(--line-width) solid var(--line);
  }

  @media (forced-colors: active) {
    .appearance-settings__check {
      color: Highlight;
    }
  }
</style>

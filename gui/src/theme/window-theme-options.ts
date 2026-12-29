/**
 * The choices of a theme, for one window and for the application, built in one
 * place so that every list names the same themes in the same order.
 */
import type { UiText } from '../display/ui-text';
import type { DisplayLine } from '../display/untrusted-text';
import { describeThemeName, themes } from '../ui-messages';
import { BUILT_IN_PALETTES, type Palette } from './palette';

/** One option of a theme select; `value` is what the selection stores. */
export interface ThemeOption {
  value: string;
  /** The theme's name as the option shows it. */
  label: UiText | DisplayLine;
}

/** One choice of the application's theme. */
export interface AppThemeOption extends ThemeOption {
  /** What the theme looks like: its palette, or each of those the system chooses between. */
  samples: readonly Palette[];
}

const BUILT_IN_NAMES: readonly (keyof typeof BUILT_IN_PALETTES)[] = ['dark', 'light'];

/**
 * Following the application comes first (the empty value, which clears the
 * override), then the built-in palettes, then the user's in the order the
 * themes file names them.
 * @param userPalettes the user's palettes, keyed by name
 */
export function windowThemeOptions(userPalettes: Readonly<Record<string, unknown>>): ThemeOption[] {
  return [
    { value: '', label: themes.windowFollowsAppOption },
    ...[...BUILT_IN_NAMES, ...Object.keys(userPalettes)].map((name) => ({
      value: name,
      label: describeThemeName(name),
    })),
  ];
}

/**
 * Following the system comes first, then the built-in palettes, then the
 * user's in the order the themes file names them.
 * @param userPalettes the user's palettes, keyed by name
 */
export function appThemeOptionsOf(
  userPalettes: Readonly<Record<string, Palette>>
): AppThemeOption[] {
  const { light, dark } = BUILT_IN_PALETTES;
  return [
    { value: 'system', label: themes.systemOption, samples: [light, dark] },
    { value: 'light', label: describeThemeName('light'), samples: [light] },
    { value: 'dark', label: describeThemeName('dark'), samples: [dark] },
    ...Object.entries(userPalettes).map(([name, palette]) => ({
      value: name,
      label: describeThemeName(name),
      samples: [palette],
    })),
  ];
}

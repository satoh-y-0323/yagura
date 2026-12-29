/**
 * The choices of the application's theme and what each one's sample is drawn with:
 * a sample in other colors than the choice gives would be a wrong promise.
 */
import { describe, expect, it } from 'vitest';

import { BUILT_IN_PALETTES, type Palette } from './palette';
import { isBuiltInSelection, resolveAppPalette } from './theme-resolve';
import { appThemeOptionsOf } from './window-theme-options';

const OWN: Palette = { ...BUILT_IN_PALETTES.dark, 'color-background': '#102030' };
const OPTIONS = appThemeOptionsOf({ mine: OWN });

describe('appThemeOptionsOf', () => {
  it('offers the system first, then the built-in themes, then the themes of the user', () => {
    expect(OPTIONS.map((option) => option.value)).toEqual(['system', 'light', 'dark', 'mine']);
  });

  it.each(OPTIONS.filter((option) => option.value !== 'system'))(
    'shows $value in the colors choosing it gives',
    ({ value, samples }) => {
      const selection = isBuiltInSelection(value) ? value : { named: value };

      expect(samples).toEqual([resolveAppPalette(selection, false, { mine: OWN })]);
    }
  );

  it('shows the light and the dark colors the system chooses between', () => {
    const system = OPTIONS.find((option) => option.value === 'system');

    expect(system?.samples).toEqual([
      resolveAppPalette('system', false, {}),
      resolveAppPalette('system', true, {}),
    ]);
  });
});

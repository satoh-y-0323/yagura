import { describe, expect, it } from 'vitest';

import { bandFit } from './band-fit';

const MEASURED = { window: 360, above: 50, band: 250, line: 20, isCutOff: false };

describe('bandFit', () => {
  it('needs the band whole and three lines of the terminal under it', () => {
    expect(bandFit(MEASURED)).toEqual({ fits: true, top: 50, height: 250 });
    expect(bandFit({ ...MEASURED, window: 359 }).fits).toBe(false);
    expect(bandFit({ ...MEASURED, above: 78 })).toEqual({ fits: false, top: 78, height: 250 });
  });

  it('does not fit a window narrower than what the band says', () => {
    expect(bandFit({ ...MEASURED, isCutOff: true }).fits).toBe(false);
  });
});

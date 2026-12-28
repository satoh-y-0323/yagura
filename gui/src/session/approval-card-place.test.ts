import { describe, expect, it } from 'vitest';

import { approvalCardPlace } from './approval-card-place';

const AREA = { width: 1000, height: 600 };
const band = (x: number, y: number, width: number, height: number) => ({
  position: { x, y },
  size: { width, height },
});

describe('approvalCardPlace', () => {
  it('is under the headers, as wide as it needs and as tall as there is room', () => {
    expect(approvalCardPlace(AREA, null)).toEqual({
      top: 68,
      width: 440,
      maxHeight: 516,
      coversBand: false,
    });
  });

  it('keeps inside a work area narrower than it is', () => {
    expect(approvalCardPlace({ width: 300, height: 600 }, null).width).toBe(268);
  });

  it('stays where it is while the band is beside it', () => {
    expect(approvalCardPlace(AREA, band(0, 50, 544, 150))).toEqual(approvalCardPlace(AREA, null));
  });

  it('goes below a band that takes its place, and ends above one further down', () => {
    expect(approvalCardPlace(AREA, band(0, 50, 1000, 150))).toMatchObject({
      top: 216,
      maxHeight: 368,
      coversBand: false,
    });
    expect(approvalCardPlace(AREA, band(400, 300, 545, 150))).toMatchObject({
      top: 68,
      maxHeight: 216,
      coversBand: false,
    });
  });

  it('lies over the band where neither side has room for it', () => {
    expect(approvalCardPlace({ width: 1000, height: 400 }, band(0, 50, 1000, 150))).toMatchObject({
      top: 68,
      maxHeight: 316,
      coversBand: true,
    });
  });
});

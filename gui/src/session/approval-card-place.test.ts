import { describe, expect, it } from 'vitest';

import { approvalCardPlace, approvalCardWidths } from './approval-card-place';

const AREA = { width: 1000, height: 600 };
const band = (x: number, y: number, width: number, height: number) => ({
  position: { x, y },
  size: { width, height },
});
const NEEDS = { narrow: 260, wide: 220 };

describe('approvalCardPlace', () => {
  it('is under the headers, as wide as it needs and as tall as there is room', () => {
    expect(approvalCardPlace(AREA, null, NEEDS)).toEqual({
      top: 68,
      width: 440,
      maxHeight: 516,
      coversBand: false,
      showsAll: true,
    });
  });

  it('keeps inside a work area narrower than it is', () => {
    expect(approvalCardPlace({ width: 300, height: 600 }, null, NEEDS).width).toBe(268);
  });

  it('does not take what is not measured yet for shown', () => {
    expect(approvalCardPlace(AREA, null, null)).toMatchObject({ width: 440, showsAll: false });
  });

  it('is not said to cover a band before it is measured', () => {
    expect(approvalCardPlace(AREA, band(0, 50, 1000, 400), null).coversBand).toBe(false);
  });

  it('stays where it is while the band is beside it', () => {
    expect(approvalCardPlace(AREA, band(0, 50, 544, 150), NEEDS)).toEqual(
      approvalCardPlace(AREA, null, NEEDS)
    );
  });

  it('goes below a band that takes its place, and ends above one further down', () => {
    expect(approvalCardPlace(AREA, band(0, 50, 1000, 150), NEEDS)).toMatchObject({
      top: 216,
      maxHeight: 368,
      coversBand: false,
      showsAll: true,
    });
    expect(approvalCardPlace(AREA, band(400, 360, 600, 150), NEEDS)).toMatchObject({
      top: 68,
      maxHeight: 276,
      coversBand: false,
      showsAll: true,
    });
  });

  it('is wider where its words then need no more than the height there is', () => {
    expect(approvalCardPlace(AREA, null, { narrow: 517, wide: 400 })).toMatchObject({
      top: 68,
      width: 720,
      showsAll: true,
    });
    expect(
      approvalCardPlace(AREA, band(0, 50, 1000, 150), { narrow: 369, wide: 368 })
    ).toMatchObject({ top: 216, width: 720, coversBand: false });
  });

  it('lies over the band, and then over the headers, where what it has to show needs it', () => {
    const low = { width: 1000, height: 400 };
    const over = band(0, 50, 1000, 150);
    expect(approvalCardPlace(low, over, NEEDS)).toMatchObject({
      top: 68,
      width: 440,
      maxHeight: 316,
      coversBand: true,
      showsAll: true,
    });
    expect(approvalCardPlace(low, over, { narrow: 384, wide: 350 })).toMatchObject({
      top: 8,
      width: 440,
      maxHeight: 384,
      coversBand: true,
      showsAll: true,
    });
  });

  it('takes all the room there is and says so where that is too little', () => {
    expect(approvalCardPlace({ width: 1000, height: 200 }, null, NEEDS)).toMatchObject({
      top: 8,
      width: 720,
      maxHeight: 184,
      showsAll: false,
    });
  });

  it('has room for the longest names in the low work area of a screen 800 wide', () => {
    const area = { width: 740, height: 400 };
    // Two names of 128 bytes in the widest letters, four lines of text and the mark for more.
    const letter = 13.7;
    const lineOfWords = approvalCardWidths(area.width).wide - 2 * 16 - 2 - 28;
    const headlineLines = Math.ceil((2 * 128 * letter + 200) / lineOfWords);
    const row = headlineLines * 21.75 + 2 * 19.8 + 4 + 30;
    const wide = 24 + 2 + row + 8 + (16 + 18 + 4 * 19.5) + 18;
    expect(approvalCardPlace(area, null, { narrow: 10_000, wide })).toMatchObject({
      showsAll: true,
    });
  });
});

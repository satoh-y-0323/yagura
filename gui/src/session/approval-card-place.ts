/**
 * Where over the work area the card that asks for permission is drawn: at the top right, clear of
 * the headers there and of the band, so that both can be answered. Pure: the caller measures.
 */
import type { Rect, Size } from '../layout/float-layout';

/** The widest the card gets, and the room kept around it, in CSS pixels. */
const CARD_WIDTH = 440;
const MARGIN = 16;
/** The room left for the header of a window, and of a page, which keep their buttons at the right. */
const HEADER_ROOM = 68;
/** The least height the card says anything useful in: its headline, its buttons and some of the body. */
const MIN_HEIGHT = 200;

/** Where the card is drawn, in CSS pixels from the top of the work area; its right edge is fixed. */
export interface ApprovalCardPlace {
  top: number;
  width: number;
  maxHeight: number;
  /** Whether it lies over the band, for which there was no other room. */
  coversBand: boolean;
}

/**
 * The card's place in an area of `area`.
 * @param band the box of the band shown at the same time, `null` when there is none
 */
export function approvalCardPlace(area: Size, band: Rect | null): ApprovalCardPlace {
  const width = Math.max(0, Math.min(CARD_WIDTH, area.width - 2 * MARGIN));
  const bottom = area.height - MARGIN;
  const between = (top: number, end: number, coversBand: boolean): ApprovalCardPlace => ({
    top,
    width,
    maxHeight: Math.max(0, end - top),
    coversBand,
  });
  const isBeside =
    band === null || band.position.x + band.size.width <= area.width - MARGIN - width;
  if (isBeside) {
    return between(HEADER_ROOM, bottom, false);
  }
  const above = between(HEADER_ROOM, band.position.y - MARGIN, false);
  const below = between(band.position.y + band.size.height + MARGIN, bottom, false);
  return (
    [above, below].find(({ maxHeight }) => maxHeight >= MIN_HEIGHT) ??
    between(HEADER_ROOM, bottom, true)
  );
}

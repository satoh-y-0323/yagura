/**
 * Where over the work area the card that asks for permission is drawn: at the top right, clear of
 * the headers there and of the band, so that both can be answered. What it has to show comes
 * first: where it has no room for that, the card is wider, then lies over the band, then over the
 * headers. Pure: the caller measures.
 */
import type { Rect, Size } from '../layout/float-layout';

/** The width of the card, and of one whose words need fewer lines, in CSS pixels. */
const NARROW_WIDTH = 440;
const WIDE_WIDTH = 720;
/** The room kept around the card. */
const MARGIN = 16;
/** The room left for the header of a window, and of a page, which keep their buttons at the right. */
const HEADER_ROOM = 68;
/** The room kept above and below a card that takes the whole height. */
const EDGE = 8;

/** The widths the card can have in a work area. */
export interface CardWidths {
  narrow: number;
  wide: number;
}

/** The least height the card needs at each of its widths to show what the user has to read. */
export type CardNeeds = CardWidths;

/** Where the card is drawn, in CSS pixels from the top of the work area; its right edge is fixed. */
export interface ApprovalCardPlace {
  top: number;
  width: number;
  maxHeight: number;
  /** Whether it takes the room of the band, for which there was no other. */
  coversBand: boolean;
  /** Whether it has room for all that the user has to read before they allow it. */
  showsAll: boolean;
}

export function approvalCardWidths(areaWidth: number): CardWidths {
  const room = Math.max(0, areaWidth - 2 * MARGIN);
  return { narrow: Math.min(NARROW_WIDTH, room), wide: Math.min(WIDE_WIDTH, room) };
}

/**
 * The card's place in an area of `area`.
 * @param band the box of the band shown at the same time, `null` when there is none
 * @param needs `null` until the card is measured
 */
export function approvalCardPlace(
  area: Size,
  band: Rect | null,
  needs: CardNeeds | null
): ApprovalCardPlace {
  const widths = approvalCardWidths(area.width);
  const narrow = { width: widths.narrow, need: needs?.narrow ?? 0 };
  const wide = { width: widths.wide, need: needs?.wide ?? 0 };
  const sizes = [narrow, wide];

  const between = (
    { width, need }: { width: number; need: number },
    top: number,
    end: number
  ): ApprovalCardPlace => {
    const maxHeight = Math.max(0, end - top);
    return {
      top,
      width,
      maxHeight,
      coversBand:
        band !== null &&
        band.position.x + band.size.width > area.width - MARGIN - width &&
        band.position.y < end &&
        band.position.y + band.size.height > top,
      showsAll: needs !== null && maxHeight >= need,
    };
  };

  const underHeaders = sizes.map((size) => between(size, HEADER_ROOM, area.height - MARGIN));
  const besideBand =
    band === null
      ? []
      : sizes.flatMap((size) => [
          between(size, HEADER_ROOM, band.position.y - MARGIN),
          between(size, band.position.y + band.size.height + MARGIN, area.height - MARGIN),
        ]);
  const wholeHeight = sizes.map((size) => between(size, EDGE, area.height - EDGE));

  const places = [
    ...underHeaders.filter(({ coversBand }) => !coversBand),
    ...besideBand,
    ...underHeaders,
    ...wholeHeight,
  ];
  if (needs === null) {
    // Nothing to go by yet, so it is not said to take the band's room.
    return { ...between(narrow, HEADER_ROOM, area.height - MARGIN), coversBand: false };
  }
  return places.find(({ showsAll }) => showsAll) ?? between(wide, EDGE, area.height - EDGE);
}

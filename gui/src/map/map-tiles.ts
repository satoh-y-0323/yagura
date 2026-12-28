/** The tiles of the map: how many a section puts side by side, and where an arrow key goes. */

/** The keys that move among the tiles. */
export type TileKey = 'ArrowLeft' | 'ArrowRight' | 'ArrowUp' | 'ArrowDown' | 'Home' | 'End';

const TILE_KEYS: readonly string[] = [
  'ArrowLeft',
  'ArrowRight',
  'ArrowUp',
  'ArrowDown',
  'Home',
  'End',
] satisfies TileKey[];

export function isTileKey(key: string): key is TileKey {
  return TILE_KEYS.includes(key);
}

/** Where a tile is, and the section it belongs to. */
export interface TileBounds {
  windowId: string;
  sectionId: string;
  left: number;
  top: number;
  width: number;
  height: number;
}

/** A tile as the axis of a move sees it: `start` to `end` ahead, `from` to `to` across it. */
interface Span {
  tile: TileBounds;
  start: number;
  end: number;
  from: number;
  to: number;
}

/** Turns the plane so that every arrow key moves towards larger values. */
function spanOf(tile: TileBounds, key: TileKey): Span {
  const right = tile.left + tile.width;
  const bottom = tile.top + tile.height;
  switch (key) {
    case 'ArrowLeft':
      return { tile, start: -right, end: -tile.left, from: tile.top, to: bottom };
    case 'ArrowUp':
      return { tile, start: -bottom, end: -tile.top, from: tile.left, to: right };
    case 'ArrowDown':
      return { tile, start: tile.top, end: bottom, from: tile.left, to: right };
    default:
      return { tile, start: tile.left, end: right, from: tile.top, to: bottom };
  }
}

/** The tile of the nearest line ahead, and in that line the one closest to `current`. */
function nearest(current: Span, ahead: readonly Span[]): Span | undefined {
  const lineEnd = Math.min(...ahead.map(({ end }) => end));
  const offCourse = ({ from, to }: Span): number =>
    Math.abs(from + to - (current.from + current.to));
  return ahead
    .filter(({ start }) => start < lineEnd)
    .reduce<Span | undefined>(
      (best, span) => (best === undefined || offCourse(span) < offCourse(best) ? span : best),
      undefined
    );
}

/**
 * The tile `key` goes to from `windowId`. An arrow stays in its section while there is a tile
 * that way, then goes on to the section drawn next to it; at an edge of the map it stays.
 *
 * @param tiles the tiles in reading order.
 */
export function tileKeyTarget(
  tiles: readonly TileBounds[],
  windowId: string,
  key: TileKey
): string {
  if (key === 'Home' || key === 'End') {
    return (key === 'Home' ? tiles[0] : tiles[tiles.length - 1])?.windowId ?? windowId;
  }
  const own = tiles.find((tile) => tile.windowId === windowId);
  if (own === undefined) {
    return windowId;
  }
  const current = spanOf(own, key);
  const ahead = tiles.map((tile) => spanOf(tile, key)).filter(({ start }) => start >= current.end);
  /** How far off the line of the move a tile is; 0 for one it runs into. */
  const aside = ({ from, to }: Span): number => Math.max(0, from - current.to, current.from - to);
  const isSideways = key === 'ArrowLeft' || key === 'ArrowRight';
  // Sideways never changes the row within a section; up and down may find a shorter one.
  const inSection = ahead.filter(
    (span) => span.tile.sectionId === own.sectionId && (!isSideways || aside(span) === 0)
  );
  const beyond = ahead.filter(({ tile }) => tile.sectionId !== own.sectionId);
  const leastAside = Math.min(...beyond.map(aside));
  const next =
    inSection.length > 0 ? inSection : beyond.filter((span) => aside(span) === leastAside);
  return nearest(current, next)?.tile.windowId ?? windowId;
}

/**
 * How many tiles a section asks to have side by side: as many as make two rows of them. A
 * section with less room has more rows. Nothing but the number of windows is asked.
 */
export function sectionColumns(windowCount: number): number {
  return Math.min(windowCount, Math.max(2, Math.ceil(windowCount / 2)));
}

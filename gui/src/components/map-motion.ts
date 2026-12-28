/**
 * Lets a window go from its frame in the work area to its tile on the map and back: where each
 * one was drawn is read before the change, and it starts there in its new shape after it.
 */
import { moveTiming } from './row-motion';

const FRAME = '[data-window-frame]';
const TILE = '[data-map-tile]';

interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Where each window is drawn, by its id. */
export type WindowBoxes = ReadonlyMap<string, Box>;

function boxOf(element: Element): Box | null {
  const { left, top, width, height } = element.getBoundingClientRect();
  return width > 0 && height > 0 ? { left, top, width, height } : null;
}

/** The frames and the tiles under `root`, each with the id of its window. */
function windowElements(root: ParentNode): [string, HTMLElement][] {
  return Array.from(
    root.querySelectorAll<HTMLElement>(`${FRAME}, ${TILE}`),
    (element): [string, HTMLElement] => [
      element.dataset.windowFrame ?? element.dataset.mapTile ?? '',
      element,
    ]
  );
}

/** Where the windows under `root` are drawn now, as frames or as tiles. */
export function windowBoxes(root: ParentNode): WindowBoxes {
  const boxes = new Map<string, Box>();
  for (const [windowId, element] of windowElements(root)) {
    const box = boxOf(element);
    if (box !== null) {
      boxes.set(windowId, box);
    }
  }
  return boxes;
}

/** The moves {@link moveWindows} started, by element, so that a new one takes over from the last. */
const moves = new WeakMap<Element, Animation>();

/**
 * Starts the move of every window under `root` that `before` has a place for. It takes
 * `--dur-move`; where that is nothing the windows are in their new places at once.
 */
export function moveWindows(root: ParentNode, before: WindowBoxes): void {
  const { duration, easing } = moveTiming();
  for (const [windowId, element] of windowElements(root)) {
    moves.get(element)?.cancel();
    const from = before.get(windowId);
    const to = boxOf(element);
    if (duration === 0 || from === undefined || to === null) {
      continue;
    }
    // Above its neighbours on the way, as the larger shape covers them.
    const shape = { transformOrigin: '0 0', zIndex: 2 };
    const scale = `scale(${from.width / to.width}, ${from.height / to.height})`;
    const offset = `translate(${from.left - to.left}px, ${from.top - to.top}px)`;
    moves.set(
      element,
      element.animate(
        [
          { ...shape, transform: `${offset} ${scale}` },
          { ...shape, transform: 'translate(0px, 0px) scale(1, 1)' },
        ],
        { duration, easing }
      )
    );
  }
}

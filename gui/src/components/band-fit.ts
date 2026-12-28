/**
 * Whether the permission band fits the window it stands in, by what is drawn. The band is
 * measured the same way whether it is shown or hidden, and nothing measured depends on the
 * answer, so the answer cannot swing back and forth.
 */
import type { ActionReturn } from 'svelte/action';

/** How many lines of the terminal, as tall as the band's own, stay in view under the band. */
const TERMINAL_LINES = 3;

/** The heights drawn, in pixels. */
export interface BandMeasure {
  /** The inside of the window. */
  window: number;
  /** What stands above the band: the header, and a notice if there is one. */
  above: number;
  /** The band with everything it says. */
  band: number;
  line: number;
  /** Whether the band is wider than the window. */
  isCutOff: boolean;
}

export interface BandFit {
  /** Whether all of the band can be read with some of the terminal under it. */
  fits: boolean;
  /** How far down the window the band starts, in pixels. */
  top: number;
  /** How tall the band is, in pixels. */
  height: number;
}

export function bandFit({ window, above, band, line, isCutOff }: BandMeasure): BandFit {
  return {
    fits: !isCutOff && above + band + TERMINAL_LINES * line <= window,
    top: above,
    height: band,
  };
}

/** Heights as laid out: a window on its way from the map is drawn smaller than it will be. */
function measure(band: HTMLElement): BandFit {
  let above = 0;
  for (let part = band.previousElementSibling; part !== null; part = part.previousElementSibling) {
    above += part instanceof HTMLElement ? part.offsetHeight : 0;
  }
  return bandFit({
    window: band.closest('[data-window-frame]')?.clientHeight ?? 0,
    above,
    band: band.offsetHeight,
    line: Number.parseFloat(getComputedStyle(band).lineHeight),
    isCutOff: band.scrollWidth > band.clientWidth,
  });
}

/**
 * Svelte action: tells `onFit` whether the band `node` fits its window, at once and each time
 * the answer changes; `null` for what is no band, which is not measured.
 */
export function reportsFit(
  node: HTMLElement,
  onFit: ((fit: BandFit) => void) | null
): ActionReturn<((fit: BandFit) => void) | null> {
  if (onFit === null) {
    return {};
  }
  let report = onFit;
  let last: BandFit | null = null;

  const look = (): void => {
    const fit = measure(node);
    if (fit.fits !== last?.fits || fit.top !== last.top || fit.height !== last.height) {
      last = fit;
      report(fit);
    }
  };

  look();
  const observer = new ResizeObserver(look);
  observer.observe(node);
  // The terminal under the band takes what is left, so its size tells of a notice above too.
  for (const other of [node.closest('[data-window-frame]'), node.nextElementSibling]) {
    if (other !== null) {
      observer.observe(other);
    }
  }
  return {
    update: (next) => {
      report = next ?? report;
    },
    destroy: () => {
      observer.disconnect();
    },
  };
}

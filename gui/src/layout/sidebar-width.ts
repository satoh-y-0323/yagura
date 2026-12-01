import type { StoredWidthSpec } from './stored-width';

/** Widest the sidebar may become, in CSS pixels; the main window's minimum counts with it. */
export const SIDEBAR_WIDTH_MAX = 560;

/** How the sidebar keeps its width: the range and the key it is persisted under. */
export const SIDEBAR_WIDTH: StoredWidthSpec = {
  key: 'yagura.sidebar-width',
  min: 200,
  defaultWidth: 288,
  max: SIDEBAR_WIDTH_MAX,
};

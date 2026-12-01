import type { StoredWidthSpec } from '../layout/stored-width';

/**
 * How the Chat drawer keeps its width: at least 300px, 380px at first, and at
 * most half of the space it shares with the work area.
 */
export const CHAT_DRAWER_WIDTH: StoredWidthSpec = {
  key: 'yagura.chat-drawer-width',
  min: 300,
  defaultWidth: 380,
  max: { fraction: 0.5 },
};

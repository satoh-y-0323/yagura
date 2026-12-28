import type { StoredWidthSpec } from '../layout/stored-width';

/**
 * How the Chat drawer keeps its width: at least 300px, 380px at first, and at
 * most what leaves the window beside it a terminal of 400px. The rest of the
 * 420px is the padding `FloatWindow` gives a terminal.
 */
export const CHAT_DRAWER_WIDTH: StoredWidthSpec = {
  key: 'yagura.chat-drawer-width',
  min: 300,
  defaultWidth: 380,
  max: { leaves: 420 },
};

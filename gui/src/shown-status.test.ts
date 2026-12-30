import { expect, it } from 'vitest';

import { shownStatuses } from './shown-status';

it('shows the wait for an answer apart from the one for a permission, each by its window', () => {
  const wanting = { seq: 1, kind: 'none', wants_answer: true } as const;
  const windows = [
    { windowId: 'asks', detected: { status: 'waiting_approval' }, statusDetail: wanting },
    { windowId: 'permits', detected: { status: 'waiting_approval' } },
    { windowId: 'works', detected: { status: 'running' }, statusDetail: wanting },
  ] as const;
  expect([...shownStatuses(windows)]).toEqual([
    ['asks', 'waiting_answer'],
    ['permits', 'waiting_approval'],
    ['works', 'running'],
  ]);
});

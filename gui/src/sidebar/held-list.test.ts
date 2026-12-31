/** A held list: whose rows are in it, where, and what is told of them. */
import { expect, it } from 'vitest';

import { heldSections } from './held-list';

const win = (windowId: string, said = 'then') => ({ windowId, said });

it('keeps every window in its place and tells the news of each', () => {
  const held = {
    waiting: [win('asker')],
    seen: [win('put-off')],
    working: [win('one'), win('two')],
    unknown: [win('odd')],
    idle: [win('quiet')],
  };
  const news = [win('two', 'now'), win('quiet', 'now'), win('asker', 'now'), win('one', 'now')];

  expect(heldSections(held, [win('new'), win('put-off', 'now'), ...news])).toEqual({
    waiting: [win('asker', 'now')],
    seen: [win('put-off', 'now')],
    working: [win('one', 'now'), win('two', 'now')],
    // Closed: the last that was told of it stays.
    unknown: [win('odd')],
    idle: [win('quiet', 'now')],
  });
});

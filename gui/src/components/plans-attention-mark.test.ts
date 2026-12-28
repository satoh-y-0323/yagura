/**
 * The plans' mark says how many plans it stands for without being hovered, and
 * assistive technology still hears the whole sentence in place of the bare number.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import type { PlansAttention } from '../plans/plan-board-model';
import PlansAttentionMark from './PlansAttentionMark.svelte';

function drawn(attention: NonNullable<PlansAttention>): { text: string; name: string | undefined } {
  const { body } = render(PlansAttentionMark, { props: { attention } });
  return {
    text: body.replace(/<!--.*?-->|<[^>]*>/g, '').trim(),
    name: /role="img" aria-label="([^"]*)"/.exec(body)?.[1],
  };
}

describe('PlansAttentionMark', () => {
  it.each([
    [{ kind: 'pending', count: 1 }, '1', '1 plan is waiting for your review'],
    // The most plans the daemon keeps.
    [{ kind: 'pending', count: 64 }, '64', '64 plans are waiting for your review'],
    [{ kind: 'changed', count: 2 }, '2', '2 plans changed since you approved them'],
  ] as const)('draws the number of %o and is named by the sentence', (attention, text, name) => {
    expect(drawn(attention)).toEqual({ text, name });
  });
});

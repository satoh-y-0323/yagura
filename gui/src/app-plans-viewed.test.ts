/**
 * When the Board page counts as the user having looked at the plan board:
 * the moment its Plans tab comes into view, not every time the page opens,
 * since the page may open on the Tickets tab.
 */
import { describe, expect, it } from 'vitest';

import { planBoardBecameVisible } from './tickets/ticket-board-model';

describe('planBoardBecameVisible', () => {
  it('counts opening the page while the Plans tab is the one selected', () => {
    expect(
      planBoardBecameVisible({ open: false, tab: 'board' }, { open: true, tab: 'board' })
    ).toBe(true);
  });

  it('does not count opening the page on the Tickets tab', () => {
    expect(
      planBoardBecameVisible({ open: false, tab: 'tickets' }, { open: true, tab: 'tickets' })
    ).toBe(false);
  });

  it('counts switching from the Tickets tab to the Plans tab, as a ticket plan link does', () => {
    expect(
      planBoardBecameVisible({ open: true, tab: 'tickets' }, { open: true, tab: 'board' })
    ).toBe(true);
  });

  it('does not count leaving the Plans tab or closing the page', () => {
    expect(
      planBoardBecameVisible({ open: true, tab: 'board' }, { open: true, tab: 'tickets' })
    ).toBe(false);
    expect(
      planBoardBecameVisible({ open: true, tab: 'board' }, { open: false, tab: 'board' })
    ).toBe(false);
  });
});

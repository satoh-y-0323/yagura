/**
 * What the user reads before a transcript is handed to another CLI: the place
 * whole, what handing it over means, and why it cannot be when it cannot.
 */
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import { continuing } from '../ui-messages';
import HandedPlace from './HandedPlace.svelte';

/** What is read of the section, its markup left out. */
function read(props: Record<string, unknown>): string {
  const { body } = render(HandedPlace, {
    props: {
      place: { path: '/home/someone/s.jsonl', usual: 'inside' },
      block: null,
      isAsking: false,
      hasChanged: false,
      blockId: 'block',
      onCheckAgain: () => undefined,
      ...props,
    },
  });
  return body
    .replace(/<!--.*?-->/g, '')
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ');
}

describe('HandedPlace', () => {
  it('says what handing it over means, with the place or without it', () => {
    for (const text of [read({}), read({ place: null, block: continuing.readingPlace })]) {
      expect(text).toContain(continuing.disclosures.readsAll);
      expect(text).toContain(continuing.disclosures.mayBeSent);
      expect(text).toContain(continuing.disclosures.placeOnly);
    }
  });

  it('warns beside the place that it may still be the one of the conversation before', () => {
    expect(read({})).toContain(`/home/someone/s.jsonl ${continuing.mayBePrevious}`);
  });

  it('says that a place is outside the usual folder only when that is known', () => {
    const outside = (usual: string): boolean =>
      read({ place: { path: '/s.jsonl', usual } }).includes(continuing.outsideUsual);

    expect([outside('outside'), outside('inside'), outside('unknown')]).toEqual([
      true,
      false,
      false,
    ]);
  });

  it('says where the usual folder leads when that folder is a link', () => {
    const place = { path: '/s.jsonl', usual: 'linked', usual_leads_to: '/data/re\u00a0cords' };
    const text = read({ place });

    expect(text).toMatch(/is a link, which leads to \/data\/re\\\S+cords\./);
    expect(read({})).not.toContain('is a link');
  });

  it('offers to check again once there is a reason, and not while it is being checked', () => {
    const offers = (props: Record<string, unknown>): boolean =>
      read(props).includes(continuing.checkAgain);

    expect(offers({ place: null, block: continuing.placeFailed })).toBe(true);
    expect(offers({ block: continuing.blocks.timed_out })).toBe(true);
    expect(offers({ place: null, block: continuing.readingPlace, isAsking: true })).toBe(false);
    expect(offers({})).toBe(false);
  });

  it('says why it cannot be handed over, and still shows the place', () => {
    const text = read({ block: continuing.blocks.missing });

    expect(text).toContain(continuing.blocks.missing);
    expect(text).toContain('/home/someone/s.jsonl');
  });

  it('says that the place is not the one shown before', () => {
    expect(read({ hasChanged: true })).toContain(continuing.changed);
    expect(read({})).not.toContain(continuing.changed);
  });
});

import { describe, expect, it } from 'vitest';

import type { FocusFacts } from './focus-moves';
import { isUserAtForm, openedWindowStep } from './opened-window';

const ON_A_FIELD: FocusFacts = {
  onBody: false,
  connected: true,
  rendered: true,
  disabled: false,
  inert: false,
  onWindowControl: false,
};
const ON_NOTHING: FocusFacts = { ...ON_A_FIELD, onBody: true, connected: false, rendered: false };

describe('isUserAtForm', () => {
  const at = (focus: FocusFacts, isFocusInForm: boolean, isCovered = false) =>
    isUserAtForm({ focus, isFocusInForm, isCovered });

  it('is true with focus in the form, and with focus on nothing', () => {
    expect(at(ON_A_FIELD, true)).toBe(true);
    expect(at(ON_NOTHING, false)).toBe(true);
  });

  it('is true when the field that had focus went with the form', () => {
    expect(at({ ...ON_A_FIELD, connected: false }, false)).toBe(true);
  });

  it('is false with focus on anything else, also on a button of a window', () => {
    expect(at(ON_A_FIELD, false)).toBe(false);
    expect(at({ ...ON_A_FIELD, onWindowControl: true }, false)).toBe(false);
  });

  it('is false while a page or a dialog is in front, wherever focus is', () => {
    expect(at(ON_NOTHING, false, true)).toBe(false);
    expect(at({ ...ON_A_FIELD, inert: true }, true, true)).toBe(false);
  });
});

describe('openedWindowStep', () => {
  it('goes to the window only when the user is still there', () => {
    expect(openedWindowStep({ isShown: true, isListRead: true, isUserHere: true })).toBe('go');
    expect(openedWindowStep({ isShown: true, isListRead: true, isUserHere: false })).toBe('stay');
  });

  it('goes to a window that shows although the list could not be read just now', () => {
    expect(openedWindowStep({ isShown: true, isListRead: false, isUserHere: true })).toBe('go');
  });

  it.each([true, false])('tells of a window no list has, with the user here: %s', (isUserHere) => {
    expect(openedWindowStep({ isShown: false, isListRead: false, isUserHere })).toBe('tell');
  });

  it('has nothing to tell of a window that has ended by the time the list is read', () => {
    expect(openedWindowStep({ isShown: false, isListRead: true, isUserHere: true })).toBe('stay');
  });
});

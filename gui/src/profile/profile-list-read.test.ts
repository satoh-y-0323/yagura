import { describe, expect, it } from 'vitest';

import { banners, forms } from '../ui-messages';
import {
  beginProfileListRead,
  PROFILE_LIST_UNREAD,
  profileListArrived,
  profileListFailed,
  withoutProfileListFailure,
  type ProfileListRead,
} from './profile-list-read';

const FAILURE = banners.daemonIncompatible;
const INCOMPLETE = forms.profileLegend;

/** What the first screen draws of it. */
const shown = ({ isRead, warning }: ProfileListRead): unknown => ({ isRead, warning });
const UNREAD = { isRead: false, warning: null };
const WHOLE = { isRead: true, warning: null };
const FAILED = { isRead: true, warning: FAILURE };

/** A read that failed while no daemon answered. */
function failedBefore(): ProfileListRead {
  const reading = beginProfileListRead(PROFILE_LIST_UNREAD);
  return profileListFailed(reading, reading.begun, FAILURE);
}

/** The form for the first window comes up and reads the list. */
function comesUp(state: ProfileListRead): ProfileListRead {
  return beginProfileListRead(withoutProfileListFailure(state));
}

describe('the read of the profile list', () => {
  it('tells nothing before the first one has ended', () => {
    expect(shown(beginProfileListRead(PROFILE_LIST_UNREAD))).toEqual(UNREAD);
  });

  it('does not tell a form that comes up of a failure from before', () => {
    const before = failedBefore();
    expect(shown(before)).toEqual(FAILED);

    const up = comesUp(before);
    expect(shown(up)).toEqual(UNREAD);
    expect(shown(profileListArrived(up, null))).toEqual(WHOLE);
  });

  it('tells that form when its own read fails too', () => {
    const up = comesUp(failedBefore());
    expect(shown(profileListFailed(up, up.begun, FAILURE))).toEqual(FAILED);
  });

  it('leaves out a failure that comes after a later read has begun, which still tells its own', () => {
    const early = beginProfileListRead(PROFILE_LIST_UNREAD);
    const up = comesUp(early);
    const late = profileListFailed(up, early.begun, FAILURE);
    expect(shown(late)).toEqual(UNREAD);
    expect(shown(profileListFailed(late, up.begun, FAILURE))).toEqual(FAILED);

    const arrived = profileListArrived(up, null);
    expect(shown(profileListFailed(arrived, early.begun, FAILURE))).toEqual(WHOLE);
  });

  it('keeps a list that was read while it is read again', () => {
    const read = profileListArrived(beginProfileListRead(PROFILE_LIST_UNREAD), INCOMPLETE);
    expect(shown(comesUp(read))).toEqual({ isRead: true, warning: INCOMPLETE });
  });
});

/**
 * How far reading the list of launch profiles has got, for the forms that offer them. Reads can
 * overlap, and one made before a daemon answered can end after a later one began.
 */
import type { UiText } from '../display/ui-text';

export interface ProfileListRead {
  /** How many reads were begun; the count at its beginning tells a read from the others. */
  readonly begun: number;
  /** Whether a read has ended, however it did; until then there is nothing to offer or to tell. */
  readonly isRead: boolean;
  /** Why the list is missing or incomplete, `null` when nothing is wrong. */
  readonly warning: UiText | null;
  readonly hasFailed: boolean;
}

export const PROFILE_LIST_UNREAD: ProfileListRead = {
  begun: 0,
  isRead: false,
  warning: null,
  hasFailed: false,
};

/** Counts one more read, which `begun` of the result stands for. */
export function beginProfileListRead(state: ProfileListRead): ProfileListRead {
  return { ...state, begun: state.begun + 1 };
}

/**
 * Takes in a list that arrived.
 *
 * @param warning what the list lacks, `null` when it is whole
 */
export function profileListArrived(
  state: ProfileListRead,
  warning: UiText | null
): ProfileListRead {
  return { ...state, isRead: true, warning, hasFailed: false };
}

/**
 * Takes in the failure of `read`. Only that of the last one begun counts: a later read tells by
 * itself how it is now.
 */
export function profileListFailed(
  state: ProfileListRead,
  read: number,
  warning: UiText
): ProfileListRead {
  return read === state.begun ? { ...state, isRead: true, warning, hasFailed: true } : state;
}

/**
 * Drops a failure, for a form that comes up and reads the list anew: it is as if none had been read,
 * until that read ends. The caller begins that read, so that this does not last.
 */
export function withoutProfileListFailure(state: ProfileListRead): ProfileListRead {
  return state.hasFailed ? { ...PROFILE_LIST_UNREAD, begun: state.begun } : state;
}

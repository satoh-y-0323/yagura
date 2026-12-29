/**
 * How a refused window launch is presented, and what it costs the launch
 * memory. Both are value -> value mappings kept out of the components, which
 * have no rendering harness to measure them through.
 *
 * Display wording is taken as an argument: only `ui-messages.ts` may reach
 * the i18n resources.
 */

import { lineForFailure } from './command-failure-model';
import type { UiText } from './display/ui-text';
import type { DisplayLine } from './display/untrusted-text';
import { NAME_TAKEN_CODE, type CommandFailure } from './ipc/session-boundary';
// The same folding and capping every other operation failure goes through:
// the reason is external text of the same kind, so it gets the same
// treatment rather than a second copy of it. All are read through the facade,
// never i18n/ directly.
import { describeOperationFailure, errors } from './ui-messages';

/** The argument name the core reports for a refused working directory. */
const WORKING_DIRECTORY_ARGUMENT = 'cwd';

/** The argument name the core reports for a refused window name. */
const NAME_ARGUMENT = 'name';

/** The argument name the core reports for a refused role. */
const ROLE_ARGUMENT = 'role';

/** The argument name the core reports for a refused model. */
const MODEL_ARGUMENT = 'model';

/** The argument name the core reports for a refused effort. */
const EFFORT_ARGUMENT = 'effort';

/** The argument name the core reports for a refused way of telling the state. */
const DETECTION_ARGUMENT = 'detection';

/** The dialog fields a refusal can be told under. */
export type OpenFailureField = 'cwd' | 'name' | 'role' | 'model' | 'effort' | 'detection';

/** Why the last submission of a form was refused, and the field it is told under. */
export interface OpenRefusal {
  /** `null` ties the reason to no field of the form. */
  field: OpenFailureField | 'command' | null;
  /** The field the refusal is about, which the form may not have; `null` for none. */
  about: OpenFailureField | null;
  /** The CLI that was chosen when the refusal came. */
  profile: string;
  line: UiText | DisplayLine;
}

/**
 * The refusal of a launch as a form tells it.
 *
 * @param profile the CLI that is chosen now
 * @param fieldOnForm the field of the form a refusal about a field is told under
 */
export function openRefusal(
  failure: CommandFailure,
  profile: string,
  fieldOnForm: (about: OpenFailureField | null) => OpenFailureField | null
): OpenRefusal {
  const about = openFailureField(failure);
  return {
    field: fieldOnForm(about),
    about,
    profile,
    line: describeWindowOpenFailure(errors.openWindowFailed, failure),
  };
}

/** What a form says itself when Custom command is chosen and holds no command. */
export function missingCommand(): OpenRefusal {
  return { field: 'command', about: null, profile: '', line: errors.missingCommand };
}

/** What decides which fields the form has now. */
export interface OpenFormFacts {
  /** Whether the Custom command is chosen, not a profile. */
  isCustom: boolean;
  /** Whether there is a role to choose. */
  offersRoles: boolean;
  /** The launch options the chosen profile takes. */
  axes: readonly ('model' | 'effort')[];
}

/**
 * Builds the line shown when a window could not be opened.
 *
 * A rejection shows the daemon's own reason rather than the whole sentence,
 * and one whose reason carries nothing falls back to the code the daemon
 * answered with: the summary alone would name no cause, while the code is the
 * one handle left on the refusal. Whether the reason carries anything is
 * decided by the formatter rather than restated here.
 *
 * A taken name is followed by how to get past it: an empty name gets the
 * default name, which the daemon numbers instead of refusing.
 *
 * @param summary the operation-specific wording, or the window's display name, supplied by the caller
 * @param failure why the attempt failed
 */
export function describeWindowOpenFailure(
  summary: UiText | DisplayLine,
  failure: CommandFailure
): UiText | DisplayLine {
  return lineForFailure(failure, () => describeLaunchFailure(summary, failure));
}

/** The launch's own line for a failure the daemon's wire revision did not cause. */
function describeLaunchFailure(
  summary: UiText | DisplayLine,
  failure: CommandFailure
): UiText | DisplayLine {
  if (failure.kind !== 'rejected') {
    return describeOperationFailure(summary, failure.text);
  }
  const line = describeOperationFailure(summary, failure.message);
  const reason = line !== summary ? line : describeOperationFailure(summary, failure.code);
  return failure.code === NAME_TAKEN_CODE ? errors.nameTakenOpenFailure(reason) : reason;
}

/**
 * Whether the remembered working directory is still worth offering after a
 * failed launch.
 *
 * Only the argument the daemon named decides this. The reason text is not
 * consulted: a refusal that merely mentions a directory is not a refusal of
 * the one that was sent, and a refusal of the one that was sent need not
 * mention it.
 *
 * @param failure why the attempt failed
 */
export function shouldDropRememberedCwd(failure: CommandFailure): boolean {
  return failure.kind === 'rejected' && failure.rejectedArgument === WORKING_DIRECTORY_ARGUMENT;
}

/**
 * The dialog field a failed launch is told under: the one whose argument the
 * daemon, or the check in front of it, named, or `null` when none was named.
 * As with {@link shouldDropRememberedCwd}, the reason text is not consulted.
 *
 * @param failure why the attempt failed
 */
export function openFailureField(failure: CommandFailure): OpenFailureField | null {
  if (failure.kind !== 'rejected' && failure.kind !== 'local') {
    return null;
  }
  switch (failure.rejectedArgument) {
    case WORKING_DIRECTORY_ARGUMENT:
      return 'cwd';
    case NAME_ARGUMENT:
      return 'name';
    case ROLE_ARGUMENT:
      return 'role';
    case MODEL_ARGUMENT:
      return 'model';
    case EFFORT_ARGUMENT:
      return 'effort';
    case DETECTION_ARGUMENT:
      return 'detection';
    default:
      return null;
  }
}

/**
 * The field of the form a refusal of `about` is told under, `null` when the form
 * has none for it: another CLI can be chosen while the answer is awaited, and
 * the reason then has to be told somewhere else.
 */
export function failureFieldOnForm(
  about: OpenFailureField | null,
  facts: OpenFormFacts
): OpenFailureField | null {
  return about !== null && hasField(about, facts) ? about : null;
}

function hasField(field: OpenFailureField, facts: OpenFormFacts): boolean {
  switch (field) {
    case 'cwd':
    case 'name':
      return true;
    case 'role':
      return facts.offersRoles;
    case 'model':
    case 'effort':
      return !facts.isCustom && facts.axes.includes(field);
    case 'detection':
      return facts.isCustom;
  }
}

/**
 * Whether a refusal has nothing to do with the CLI that is `chosen` now: it is
 * about a value only the CLI that was chosen when it came takes.
 */
export function isFailureOver(
  { about, profile }: { about: OpenFailureField | null; profile: string },
  chosen: string
): boolean {
  return chosen !== profile && (about === 'model' || about === 'effort' || about === 'detection');
}

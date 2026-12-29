/**
 * Unsaved Settings edits, held outside the page so that closing the page by
 * any route keeps them. Each edited thing (the role table, a profile's
 * arguments, a profile's Model aliases) has at most one draft. A draft is the
 * value the thing shows until it is saved or discarded; a saved value that
 * arrives never replaces it, and a draft that reads the same as a saved value
 * ends. The shell holds the drafts as one immutable value. No IPC, no DOM.
 */
import type { LaunchOptionAlias } from '../ipc/model-boundary';
import type { RolePromptUnreadableReason } from '../ipc/plan-boundary';
import type { KeyedRow } from './keyed-rows';
import type { SettingsSection } from './settings-sections';

/** The prompt field of a role row once it has been opened. */
export interface RoleDraftPrompt {
  /** The text the field was opened on, which an edit is measured against. */
  base: string;
  /** The text in the field now. */
  text: string;
  /** Why the file could not be read, when the field was opened over a file that could not be; else `null`. */
  unreadable: RolePromptUnreadableReason | null;
}

/** One row of the role table being edited: every field is text, blank meaning not set. */
export interface RoleDraftRow {
  name: string;
  profile: string;
  model: string;
  effort: string;
  /** The name the saved table holds this row under; `null` for a row added in this draft. */
  loadedName: string | null;
  /** The prompt field, `null` until it is opened. */
  prompt: RoleDraftPrompt | null;
}

/** The role table being edited: its rows and the Default role picker's choice. */
export interface RolesDraft {
  rows: readonly KeyedRow<RoleDraftRow>[];
  defaultRole: string | null;
}

/** Every unsaved draft. Treated as immutable: each change returns a new value. */
export interface SettingsDrafts {
  readonly roles: RolesDraft | null;
  /** Each profile's arguments, by profile id. */
  readonly arguments: ReadonlyMap<string, readonly KeyedRow<string>[]>;
  /** Each profile's Model aliases, by profile id. */
  readonly modelAliases: ReadonlyMap<string, readonly LaunchOptionAlias[]>;
}

/**
 * Names one edited thing: where its draft is kept and how its values
 * compare. Made only by {@link rolesDraftKey}, {@link argumentsDraftKey} and
 * {@link modelAliasesDraftKey}.
 */
export interface DraftKey<T> {
  /** Whether two values read the same; the ids of rows are not compared. */
  readonly same: (left: T, right: T) => boolean;
  /** The thing's draft in `drafts`, `null` for none. */
  readonly read: (drafts: SettingsDrafts) => T | null;
  /** `drafts` with the thing's draft set to `value`, or removed for `null`. */
  readonly write: (drafts: SettingsDrafts, value: T | null) => SettingsDrafts;
}

/** How an editor hands the shell an edit: the thing's new value and the saved value it was made from. */
export type PutDraft = <T>(key: DraftKey<T>, value: T, saved: T) => void;

/** How an editor asks the shell to end the draft of a thing. */
export type DiscardDraft = <T>(key: DraftKey<T>) => void;

/** What the sidebar and the Settings nav tell of the drafts. */
export interface UnsavedSummary {
  /** Whether any thing has a draft. */
  any: boolean;
  /** The sections with a draft; a profile's arguments and Model aliases count under Profiles. */
  sections: ReadonlySet<SettingsSection>;
  /** The profiles with a draft of their arguments or Model aliases. */
  profiles: ReadonlySet<string>;
}

function sameRows<T>(
  left: readonly KeyedRow<T>[],
  right: readonly KeyedRow<T>[],
  same: (a: T, b: T) => boolean
): boolean {
  return (
    left.length === right.length &&
    left.every((row, index) => {
      const other = right[index];
      return other !== undefined && same(row.value, other.value);
    })
  );
}

/** The text a save would write for the row, `null` when its prompt field holds no edit. */
function editedPrompt(row: RoleDraftRow): string | null {
  return row.prompt !== null && row.prompt.text !== row.prompt.base ? row.prompt.text : null;
}

/** Whether two rows of the role table read the same, unsaved prompts included. */
export function sameRole(left: RoleDraftRow, right: RoleDraftRow): boolean {
  return (
    left.name === right.name &&
    left.profile === right.profile &&
    left.model === right.model &&
    left.effort === right.effort &&
    left.loadedName === right.loadedName &&
    editedPrompt(left) === editedPrompt(right)
  );
}

function withEntry<V>(
  map: ReadonlyMap<string, V>,
  profile: string,
  value: V | null
): ReadonlyMap<string, V> {
  if (value === null && !map.has(profile)) {
    return map;
  }
  const next = new Map(map);
  if (value === null) {
    next.delete(profile);
  } else {
    next.set(profile, value);
  }
  return next;
}

const ROLES_KEY: DraftKey<RolesDraft> = {
  same: (left, right) =>
    left.defaultRole === right.defaultRole && sameRows(left.rows, right.rows, sameRole),
  read: (drafts) => drafts.roles,
  write: (drafts, value) =>
    value === null && drafts.roles === null ? drafts : { ...drafts, roles: value },
};

/** The role table's key. */
export function rolesDraftKey(): DraftKey<RolesDraft> {
  return ROLES_KEY;
}

/** The key of `profile`'s arguments, compared by value and order. */
export function argumentsDraftKey(profile: string): DraftKey<readonly KeyedRow<string>[]> {
  return {
    same: (left, right) => sameRows(left, right, (a, b) => a === b),
    read: (drafts) => drafts.arguments.get(profile) ?? null,
    write: (drafts, value) => {
      const next = withEntry(drafts.arguments, profile, value);
      return next === drafts.arguments ? drafts : { ...drafts, arguments: next };
    },
  };
}

/** The key of `profile`'s Model aliases, compared alias by alias in order. */
export function modelAliasesDraftKey(profile: string): DraftKey<readonly LaunchOptionAlias[]> {
  return {
    same: (left, right) =>
      left.length === right.length &&
      left.every((entry, index) => {
        const other = right[index];
        return other !== undefined && entry.alias === other.alias && entry.value === other.value;
      }),
    read: (drafts) => drafts.modelAliases.get(profile) ?? null,
    write: (drafts, value) => {
      const next = withEntry(drafts.modelAliases, profile, value);
      return next === drafts.modelAliases ? drafts : { ...drafts, modelAliases: next };
    },
  };
}

/** No drafts at all. */
export function emptySettingsDrafts(): SettingsDrafts {
  return { roles: null, arguments: new Map(), modelAliases: new Map() };
}

/** The draft of `key`, `null` when the thing has none. */
export function draftValue<T>(drafts: SettingsDrafts, key: DraftKey<T>): T | null {
  return key.read(drafts);
}

/** What the thing shows: its draft, or `saved` itself when it has none. */
export function shownValue<T>(drafts: SettingsDrafts, key: DraftKey<T>, saved: T): T {
  return key.read(drafts) ?? saved;
}

/**
 * The drafts after the thing was edited to `value`. A value that reads the
 * same as `saved` leaves the thing with no draft, so it is not counted unsaved.
 */
export function putDraft<T>(
  drafts: SettingsDrafts,
  key: DraftKey<T>,
  value: T,
  saved: T
): SettingsDrafts {
  return key.write(drafts, key.same(value, saved) ? null : value);
}

/**
 * The drafts once `stored` is known to be saved: a saved value that arrived,
 * or the value the editor's own save sent when that save succeeded. The
 * draft ends only when it reads the same as `stored`, so an edit made after a
 * save began, or one a value saved elsewhere does not match, stays.
 */
export function settleDraft<T>(
  drafts: SettingsDrafts,
  key: DraftKey<T>,
  stored: T
): SettingsDrafts {
  const draft = key.read(drafts);
  return draft !== null && key.same(draft, stored) ? key.write(drafts, null) : drafts;
}

/** The drafts without the draft of `key`; every other draft stays. */
export function discardDraft<T>(drafts: SettingsDrafts, key: DraftKey<T>): SettingsDrafts {
  return key.write(drafts, null);
}

function keptProfiles<V>(
  map: ReadonlyMap<string, V>,
  profiles: ReadonlySet<string>
): ReadonlyMap<string, V> {
  const kept = [...map].filter(([profile]) => profiles.has(profile));
  return kept.length === map.size ? map : new Map(kept);
}

/**
 * The drafts without those of a profile not in `profiles` (the ids the
 * profile list now holds). The role table's draft belongs to no profile and stays.
 */
export function pruneDrafts(drafts: SettingsDrafts, profiles: ReadonlySet<string>): SettingsDrafts {
  const keptArguments = keptProfiles(drafts.arguments, profiles);
  const keptAliases = keptProfiles(drafts.modelAliases, profiles);
  return keptArguments === drafts.arguments && keptAliases === drafts.modelAliases
    ? drafts
    : { ...drafts, arguments: keptArguments, modelAliases: keptAliases };
}

/** Which sections and which profiles have a draft, and whether any thing does. */
export function unsavedSummary(drafts: SettingsDrafts): UnsavedSummary {
  const profiles = new Set([...drafts.arguments.keys(), ...drafts.modelAliases.keys()]);
  const sections = new Set<SettingsSection>();
  if (profiles.size > 0) {
    sections.add('profiles');
  }
  if (drafts.roles !== null) {
    sections.add('roles');
  }
  return { any: sections.size > 0, sections, profiles };
}

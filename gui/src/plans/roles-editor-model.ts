import type { UiText } from '../display/ui-text';
import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
import type {
  PromptCarry,
  RoleDetail,
  RoleEntry,
  RoleInfo,
  RolePromptSummary,
  RolePromptUnreadableReason,
  RoleTable,
} from '../ipc/plan-boundary';
import {
  profileLimit,
  roleChoices,
  type LaunchProfile,
  type RoleChoice,
} from '../profile/launch-profile-choices';
import type { KeyedRow } from '../settings/keyed-rows';
import {
  sameRole,
  type RoleDraftPrompt,
  type RoleDraftRow,
  type RolesDraft,
} from '../settings/settings-drafts';
import { describeJoinedParts, plans, settings } from '../ui-messages';

/** The most a role's prompt may hold, in bytes after its line breaks are made single. */
export const ROLE_PROMPT_LIMIT_BYTES = 16_384;

/** One choice of the Default role picker: the row's name and that name for display. */
export interface DefaultRoleChoice {
  name: string;
  label: DisplayLine;
}

/**
 * Why a task of a role that uses `profileId` cannot open a window here,
 * `null` when it can or the profile is unknown. Only a profile that cannot
 * take the task's instruction at launch is noted.
 */
export function roleLaunchNote(
  profiles: readonly Pick<LaunchProfile, 'id' | 'displayName' | 'limits'>[],
  profileId: string
): UiText | null {
  const limit = profileLimit(profiles, profileId, 'launch_prompt');
  const profile = profiles.find((entry) => entry.id === profileId);
  if (limit === null || profile === undefined) {
    return null;
  }
  return plans.roleLaunchLimited(profile.displayName, limit.guidance?.text ?? null);
}

/**
 * The role table as the rows a draft of it holds: every field is text, blank
 * meaning not set. Each row remembers the name it was saved under and has no
 * prompt field open.
 */
export function roleDraftRows(roles: readonly RoleEntry[]): RoleDraftRow[] {
  return roles.map((role) => ({
    name: role.name,
    profile: role.profile,
    model: role.model ?? '',
    effort: role.effort ?? '',
    loadedName: role.name,
    prompt: null,
  }));
}

/**
 * The default role once the rows are edited: kept while a row still carries
 * its name, `null` once that row is deleted or renamed.
 */
export function defaultRoleAfterEdit(
  defaultRole: string | null,
  rows: readonly { name: string }[]
): string | null {
  return rows.some((row) => row.name === defaultRole) ? defaultRole : null;
}

/** The Default role picker's choices, one per row in row order; a row's name may be one just typed. */
export function defaultRoleChoices(rows: readonly { name: string }[]): DefaultRoleChoice[] {
  return rows.map((row) => ({ name: row.name, label: sanitizeForDisplay(row.name) }));
}

/**
 * What a role does, in one line. It names what the role gives its windows: the profile by its name, or its
 * id when it is not listed, then the model and the effort that are set.
 */
export function roleSummary(
  profiles: readonly Pick<LaunchProfile, 'id' | 'displayName'>[],
  row: Pick<RoleDraftRow, 'profile' | 'model' | 'effort'>
): UiText {
  if (row.profile === '') {
    return settings.roleWithoutCli;
  }
  const profile = profiles.find((entry) => entry.id === row.profile);
  const assignment = describeJoinedParts([
    profile?.displayName ?? sanitizeForDisplay(row.profile),
    sanitizeForDisplay(row.model),
    sanitizeForDisplay(row.effort),
  ]);
  return assignment === null ? settings.roleWithoutCli : settings.roleOpensWith(assignment);
}

/** The ids of the rows of a draft that do not read as in the saved table, so a new one or an edited one. */
export function editedRoleRows(draft: RolesDraft, saved: RolesDraft): ReadonlySet<string> {
  return new Set(
    draft.rows
      .filter((row) => !saved.rows.some((entry) => sameRole(entry.value, row.value)))
      .map((row) => row.id)
  );
}

/** Whether `profileId` is a listed profile that gives its windows no way to read a role. */
function givesNoRole(
  profiles: readonly Pick<LaunchProfile, 'id' | 'takesRole'>[],
  profileId: string
): boolean {
  const profile = profiles.find((entry) => entry.id === profileId);
  return profile !== undefined && !profile.takesRole;
}

/** The size of `text` as it is saved: UTF-8 bytes, every line break counted as the one it is stored as. */
export function rolePromptBytes(text: string): number {
  return new TextEncoder().encode(text.replace(/\r\n?/g, '\n')).length;
}

/** Whether `text` is too long to save. */
export function rolePromptOverLimit(text: string): boolean {
  return rolePromptBytes(text) > ROLE_PROMPT_LIMIT_BYTES;
}

/** The size beside the limit, as shown under the field. */
export function rolePromptCounter(text: string): UiText {
  return plans.rolePromptCounter(rolePromptBytes(text), ROLE_PROMPT_LIMIT_BYTES);
}

/** Why the table cannot be saved because of a prompt, `null` when no prompt is over the limit. */
export function rolePromptSaveBlock(rows: readonly RoleDraftRow[]): UiText | null {
  return rows.some((row) => row.prompt !== null && rolePromptOverLimit(row.prompt.text))
    ? plans.rolePromptTooLarge(ROLE_PROMPT_LIMIT_BYTES)
    : null;
}

/**
 * What a folded row says about its prompt. A prompt its windows may never see
 * is called not read, whatever state the file is in.
 */
export function rolePromptMark(
  prompt: RolePromptSummary,
  profiles: readonly Pick<LaunchProfile, 'id' | 'takesRole'>[],
  profileId: string
): UiText {
  if (givesNoRole(profiles, profileId)) {
    return plans.rolePromptMarkNotRead;
  }
  switch (prompt.state) {
    case 'absent':
      return plans.rolePromptMarkNone;
    case 'present':
      return plans.rolePromptSize(prompt.bytes);
    case 'waiting':
      return plans.rolePromptMarkWaiting;
    case 'unreadable':
      return plans.rolePromptMarkUnreadable;
  }
}

/** The line above the field of a row whose profile gives its windows no way to read a role, else `null`. */
export function rolePromptNote(
  profiles: readonly Pick<LaunchProfile, 'id' | 'takesRole'>[],
  profileId: string
): UiText | null {
  return givesNoRole(profiles, profileId) ? plans.rolePromptNotRead : null;
}

/** Why the prompt file of the role `name` could not be read, and what saving does about it. */
export function rolePromptUnreadableLine(
  name: DisplayLine,
  reason: RolePromptUnreadableReason
): UiText {
  switch (reason) {
    case 'io':
      return plans.rolePromptUnreadable.io(name);
    case 'too_large':
      return plans.rolePromptUnreadable.too_large(name, ROLE_PROMPT_LIMIT_BYTES);
    case 'not_utf8':
      return plans.rolePromptUnreadable.not_utf8(name);
    case 'empty':
      return plans.rolePromptUnreadable.empty(name);
    case 'forbidden_char':
      return plans.rolePromptUnreadable.forbidden_char(name);
  }
}

/** Why the prompt of the role `name` is not in `roles/{name}.md` yet, and what saving does about it. */
export function rolePromptWaitingLine(name: DisplayLine): UiText {
  return plans.rolePromptWaiting(name);
}

/**
 * Whether the prompt of a row still waits to be moved into place: the saved
 * table says so, and the open field (`prompt`, `null` while closed) has not
 * read a body since. Opening a field settles the move first, so a body it read
 * is in place and the older table's word no longer holds.
 */
function promptStillWaits(saved: RolePromptSummary, prompt: RoleDraftPrompt | null): boolean {
  const readBody = prompt !== null && prompt.unreadable === null && prompt.base !== '';
  return saved.state === 'waiting' && !readBody;
}

/** Whether the prompt of `row`, with its open field `prompt` (`null` while closed), waits to be moved into place. */
export function rolePromptWaits(
  row: RoleDraftRow,
  prompt: RoleDraftPrompt | null,
  saved: readonly RolePromptSavedState[]
): boolean {
  const entry = saved.find((candidate) => candidate.name === row.loadedName);
  return entry !== undefined && promptStillWaits(entry.prompt, prompt);
}

/** How opening a row's prompt field ended. */
export type RolePromptOpening =
  { kind: 'opened'; prompt: RoleDraftPrompt } | { kind: 'failed'; error: unknown };

/**
 * Opens a row's prompt field on what the row holds once the draft is saved. A
 * row from the saved table is read under the name it was saved under, even
 * when it is renamed since: the prompt follows the rename. A row added in the
 * draft has no file yet and opens empty without asking. An unreadable file
 * opens empty and says why; a read that fails leaves the field closed.
 */
export async function openRolePromptField(
  getRole: (name: string) => Promise<RoleDetail>,
  row: RoleDraftRow
): Promise<RolePromptOpening> {
  if (row.loadedName === null) {
    return { kind: 'opened', prompt: { base: '', text: '', unreadable: null } };
  }
  let detail: RoleDetail;
  try {
    detail = await getRole(row.loadedName);
  } catch (error) {
    return { kind: 'failed', error };
  }
  switch (detail.prompt.state) {
    case 'present':
      return {
        kind: 'opened',
        prompt: { base: detail.prompt.text, text: detail.prompt.text, unreadable: null },
      };
    case 'absent':
      return { kind: 'opened', prompt: { base: '', text: '', unreadable: null } };
    case 'unreadable':
      return {
        kind: 'opened',
        prompt: { base: '', text: '', unreadable: detail.prompt.reason },
      };
  }
}

/**
 * The prompts that follow renamed rows: for each row saved under a name and
 * named otherwise now, from the saved name to the new one. A row whose field
 * was never opened or cannot be read is included; a row added in the draft
 * has nothing to carry.
 */
export function rolePromptCarries(rows: readonly RoleDraftRow[]): PromptCarry[] {
  const carries: PromptCarry[] = [];
  for (const row of rows) {
    if (row.loadedName !== null && row.loadedName !== row.name) {
      carries.push({ from: row.loadedName, to: row.name });
    }
  }
  return carries;
}

/** One prompt a save writes: under the row's name now, `null` text deleting the file. */
export interface RolePromptWrite {
  name: string;
  text: string | null;
  /** The text the field was opened on, `null` when that was empty. */
  seen: string | null;
}

/**
 * The prompts a save writes after the table: the rows whose field holds text
 * other than what it was opened on, under the name each has now. An emptied
 * field deletes the file. A file that could not be read is left alone until
 * something is written over it.
 */
export function rolePromptWrites(rows: readonly RoleDraftRow[]): RolePromptWrite[] {
  const writes: RolePromptWrite[] = [];
  for (const row of rows) {
    if (row.prompt !== null && row.prompt.text !== row.prompt.base) {
      writes.push({
        name: row.name,
        text: row.prompt.text === '' ? null : row.prompt.text,
        seen: row.prompt.base === '' ? null : row.prompt.base,
      });
    }
  }
  return writes;
}

/** The daemon calls a save of the role table makes. */
export interface RoleSavePorts {
  saveRoles: (
    roles: RoleEntry[],
    defaultRole: string | null,
    carries: PromptCarry[]
  ) => Promise<RoleTable>;
  saveRolePrompt: (name: string, text: string | null, seen: string | null) => Promise<RoleDetail>;
}

/** What a save of the role table came to. */
export interface RoleSaveResult {
  /** The table as stored, each written row's prompt state as the write left it. */
  table: RoleTable;
  /** The prompts that could not be written, by the name each was written under. */
  failures: { name: string; error: unknown }[];
  /** The rows whose prompt write moved text the user had not seen to `roles/removed/`. */
  movedAside: string[];
}

function summaryOfDetail(detail: RoleDetail): RolePromptSummary {
  switch (detail.prompt.state) {
    case 'present':
      return { state: 'present', bytes: rolePromptBytes(detail.prompt.text) };
    case 'absent':
      return { state: 'absent' };
    case 'unreadable':
      return { state: 'unreadable', reason: detail.prompt.reason };
  }
}

/**
 * Saves the role table, then the prompts that changed, one at a time in row
 * order. The table goes first so the renamed rows' prompts have moved and a
 * new name exists before its text is written; a refused table writes nothing
 * and is thrown on. A prompt that cannot be written does not stop the others.
 */
export async function saveRoleTable(
  ports: RoleSavePorts,
  input: { table: RoleEntry[]; defaultRole: string | null; rows: readonly RoleDraftRow[] }
): Promise<RoleSaveResult> {
  const stored = await ports.saveRoles(
    input.table,
    input.defaultRole,
    rolePromptCarries(input.rows)
  );
  const failures: RoleSaveResult['failures'] = [];
  const movedAside: string[] = [];
  const written = new Map<string, RolePromptSummary>();
  for (const write of rolePromptWrites(input.rows)) {
    try {
      const detail = await ports.saveRolePrompt(write.name, write.text, write.seen);
      written.set(write.name, summaryOfDetail(detail));
      if (detail.moved_aside) {
        movedAside.push(write.name);
      }
    } catch (error) {
      failures.push({ name: write.name, error });
    }
  }
  const roles = stored.roles.map((role) => {
    const prompt = written.get(role.name);
    return prompt === undefined ? role : { ...role, prompt };
  });
  return { table: { ...stored, roles }, failures, movedAside };
}

/** What a save tells the user beyond what the rows show, in the tone it is told in. */
export interface RoleSaveNotice {
  tone: 'warning' | 'info';
  title: UiText;
  detail: UiText;
}

/**
 * The notices a save leaves: one warning naming the rows whose prompt waits to
 * be moved into place, and one note for each prompt whose earlier text was moved aside.
 */
export function roleSaveNotices(result: RoleSaveResult): RoleSaveNotice[] {
  const notices: RoleSaveNotice[] = [];
  const waiting = result.table.roles
    .filter((role) => role.prompt.state === 'waiting')
    .map((role) => sanitizeForDisplay(role.name));
  if (waiting.length > 0) {
    notices.push({
      tone: 'warning',
      title: plans.roleSavedWaitingTitle(waiting),
      detail: plans.roleSavedWaitingDetail(waiting),
    });
  }
  for (const name of result.movedAside) {
    const shown = sanitizeForDisplay(name);
    notices.push({
      tone: 'info',
      title: plans.rolePromptSavedTitle(shown),
      detail: plans.rolePromptMovedAsideDetail(shown),
    });
  }
  return notices;
}

/**
 * The draft that is left once the table was saved. Rows are matched by id.
 * Every row that was sent is now saved under the name it was sent with, and
 * a prompt that was written is what its field was opened on, so neither is
 * saved again. A prompt that could not be written stays an edit. What was
 * typed, renamed, added or removed after the save began is kept as it is.
 */
export function rowsAfterRoleSave(
  current: readonly KeyedRow<RoleDraftRow>[],
  sent: readonly KeyedRow<RoleDraftRow>[],
  failures: readonly { name: string }[]
): KeyedRow<RoleDraftRow>[] {
  const sentById = new Map(sent.map((row) => [row.id, row.value]));
  const failed = new Set(failures.map((failure) => failure.name));
  return current.map((row) => {
    const was = sentById.get(row.id);
    if (was === undefined) {
      return row;
    }
    const wasWritten =
      was.prompt !== null && was.prompt.text !== was.prompt.base && !failed.has(was.name);
    // A write replaces the file, so a field opened over an unreadable one no longer is.
    const prompt =
      wasWritten && was.prompt !== null && row.value.prompt !== null
        ? { base: was.prompt.text, text: row.value.prompt.text, unreadable: null }
        : row.value.prompt;
    return { id: row.id, value: { ...row.value, loadedName: was.name, prompt } };
  });
}

/** A folded row's mark for its prompt and how it is drawn. */
export interface RolePromptRowMark {
  text: UiText;
  tone: 'on' | 'warn' | 'plain';
  /** Whether it says that there is no prompt, which needs no word before it. */
  isNone: boolean;
}

/**
 * What a row's prompt mark says, from the state of its field when it is open
 * and else from the saved table's state for the name the row was saved under.
 * An unreadable file stays unreadable until something is written over it; a
 * prompt that waits stays waiting until its open field has read the text.
 */
export function rolePromptRowMark(
  row: RoleDraftRow,
  prompt: RoleDraftPrompt | null,
  saved: readonly RolePromptSavedState[],
  profiles: readonly Pick<LaunchProfile, 'id' | 'takesRole'>[]
): RolePromptRowMark {
  const savedState: RolePromptSummary = saved.find((entry) => entry.name === row.loadedName)
    ?.prompt ?? { state: 'absent' };
  let state: RolePromptSummary;
  if (prompt === null) {
    state = savedState;
  } else if (prompt.unreadable !== null && prompt.text === prompt.base) {
    state = { state: 'unreadable', reason: prompt.unreadable };
  } else if (promptStillWaits(savedState, prompt) && prompt.text === prompt.base) {
    state = savedState;
  } else if (prompt.text === '') {
    state = { state: 'absent' };
  } else {
    state = { state: 'present', bytes: rolePromptBytes(prompt.text) };
  }
  const isRead = !givesNoRole(profiles, row.profile);
  const tone =
    !isRead || state.state === 'absent' ? 'plain' : state.state === 'present' ? 'on' : 'warn';
  return {
    text: rolePromptMark(state, profiles, row.profile),
    tone,
    isNone: isRead && state.state === 'absent',
  };
}

/** The state of one saved row's prompt, as the table reports it. */
export interface RolePromptSavedState {
  name: string;
  prompt: RolePromptSummary;
}

/**
 * What the GUI knows about the role table beside its rows: `[]` alone cannot
 * tell a table never read from a table read with no rows.
 */
export interface RolesReadState {
  /** True once a read or a save returned the table in this process; a failure never clears it. */
  known: boolean;
  /** The line for the last read's failure, `null` after a success. */
  failure: UiText | null;
}

/** Before any read. */
export const ROLES_UNREAD: RolesReadState = { known: false, failure: null };

/** A read or a save returned the table. */
export function rolesReadSucceeded(): RolesReadState {
  return { known: true, failure: null };
}

/** A read failed: the table (and whether it is known) stays as it was; only the failure is kept. */
export function rolesReadFailed(state: RolesReadState, failure: UiText): RolesReadState {
  return { known: state.known, failure };
}

/** What New window shows for roles. */
export interface NewWindowRoleOffer {
  /** The roles to offer; empty leaves the Role field out. */
  options: RoleChoice[];
  /** The notice for an unreadable table, shown with or without the field. */
  warning: UiText | null;
}

/** The Role field of New window: while the last read failed, no role is offered. */
export function newWindowRoleOffer(
  state: RolesReadState,
  roles: readonly RoleInfo[],
  profiles: Parameters<typeof roleChoices>[1]
): NewWindowRoleOffer {
  const options = state.failure === null ? roleChoices(roles, profiles) : [];
  return { options, warning: state.failure };
}

/**
 * The role the dialog holds: the chosen one while the offer still has it, else
 * None (`''`). A role is never chosen on the user's behalf.
 */
export function chosenRoleIn(offer: NewWindowRoleOffer, chosen: string): string {
  return offer.options.some((option) => option.name === chosen) ? chosen : '';
}

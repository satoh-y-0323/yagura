/**
 * The session client's thin commands and its event subscription: which Tauri
 * command each call invokes with which arguments, how a reply is read, and
 * how each pushed event reaches its handler (or the boundary-error sink).
 *
 * `@tauri-apps/api/core` and `@tauri-apps/api/event` are mocked, so every
 * assertion is about the calls this module makes and what it hands back.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';

const { invokeMock, listenMock, unlistenMock } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  unlistenMock: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));
vi.mock('@tauri-apps/api/event', () => ({ listen: listenMock }));

import { BoundaryError, CommandFailureError, SESSION_EVENT, type Frame } from './session-boundary';
import { sanitizeForDisplay } from '../display/untrusted-text';
import { invokeListMcpRegistrations } from './mcp-registration-client';
import { invokeListModelChoices } from './model-client';
import { invokeListPlans } from './plan-client';
import { invokeGetProfileDetail } from './profile-detail-client';
import { invokeListTicketWorkspaces } from './ticket-client';
import {
  invokeClearWindowSelection,
  invokeCloseWindow,
  invokeCopyWindowSelection,
  invokeDecideApproval,
  invokeGetApprovalSettings,
  invokeGetRecoveryStatus,
  invokeKeymapFilePath,
  invokeListDetections,
  invokeListProfiles,
  invokeListRestoreCandidates,
  invokeListWindows,
  invokeLoadKeymap,
  invokeLoadThemes,
  invokeNextFrames,
  invokeOpenWindow,
  invokeReconnectDaemon,
  invokeRenameWindow,
  invokeSaveKeymap,
  invokeSetProfileEnabled,
  invokeSetWindowPalette,
  invokeSetWindowVisible,
  subscribeSession,
  subscribeWindowList,
  type AppEventHandlers,
  type WindowEventHandlers,
  type WirePalette,
} from './session-client';

type ListenCallback = (event: { payload: unknown }) => void;

type Wire = Record<string, unknown>;

const handlersByEvent = new Map<string, ListenCallback>();

beforeEach(() => {
  invokeMock.mockReset();
  listenMock.mockReset();
  unlistenMock.mockReset();
  handlersByEvent.clear();
  listenMock.mockImplementation((name: string, callback: ListenCallback) => {
    handlersByEvent.set(name, callback);
    return Promise.resolve(unlistenMock);
  });
});

async function messageOf(promise: Promise<unknown>): Promise<string> {
  try {
    await promise;
  } catch (error) {
    expect(error).toBeInstanceOf(BoundaryError);
    return (error as Error).message;
  }
  throw new Error('the reply was accepted');
}

function frameWire(seq: number): Wire {
  return {
    seq,
    cols: 2,
    rows: 1,
    reset: false,
    last: true,
    attrs: [],
    lines: [],
    cursor: { row: 0, col: 0, visible: true, shape: 'block' },
    view: { display_offset: 0, history_rows: 0, mouse_reporting: false, alt_screen: false },
  };
}

describe('the thin window commands', () => {
  const palette: WirePalette = {
    foreground: [1, 2, 3],
    background: [4, 5, 6],
    cursor: [7, 8, 9],
    ansi: [],
  };

  it('sends the palette and the visibility of a window by name', async () => {
    invokeMock.mockResolvedValue(undefined);
    await invokeSetWindowPalette('w', palette);
    await invokeSetWindowVisible('w', false);
    expect(invokeMock).toHaveBeenNthCalledWith(1, 'set_window_palette', {
      window_id: 'w',
      palette,
    });
    expect(invokeMock).toHaveBeenNthCalledWith(2, 'set_window_visible', {
      window_id: 'w',
      visible: false,
    });
  });

  it('reads the selection of a window as text or null, and clears it by window', async () => {
    invokeMock.mockResolvedValueOnce('picked');
    await expect(invokeCopyWindowSelection('w')).resolves.toBe('picked');
    expect(invokeMock).toHaveBeenLastCalledWith('copy_window_selection', { window_id: 'w' });
    invokeMock.mockResolvedValueOnce(null);
    await expect(invokeCopyWindowSelection('w')).resolves.toBeNull();
    invokeMock.mockResolvedValueOnce(5);
    await expect(invokeCopyWindowSelection('w')).rejects.toBeInstanceOf(BoundaryError);
    invokeMock.mockResolvedValueOnce(undefined);
    await invokeClearWindowSelection('w');
    expect(invokeMock).toHaveBeenLastCalledWith('clear_window_selection', { window_id: 'w' });
  });

  it('answers an approval with the request id and the verdict', async () => {
    invokeMock.mockResolvedValue('decided');
    await expect(invokeDecideApproval('r1', true)).resolves.toBe('decided');
    expect(invokeMock).toHaveBeenCalledWith('decide_approval', {
      request_id: 'r1',
      approved: true,
    });
  });

  it('asks for the recovery status and for a reconnect by command name', async () => {
    invokeMock.mockResolvedValueOnce({ status: 'retrying', rev: 3 });
    await expect(invokeGetRecoveryStatus()).resolves.toMatchObject({ status: 'retrying', rev: 3 });
    expect(invokeMock).toHaveBeenLastCalledWith('get_recovery_status');
    invokeMock.mockResolvedValueOnce(undefined);
    await invokeReconnectDaemon();
    expect(invokeMock).toHaveBeenLastCalledWith('reconnect_daemon');
  });

  it('reads the last daemon connection by command name and narrows the reply', async () => {
    const { invokeGetDaemonConnection } = await import('./session-client');
    invokeMock.mockResolvedValueOnce(null);
    await expect(invokeGetDaemonConnection()).resolves.toBeNull();
    expect(invokeMock).toHaveBeenLastCalledWith('get_daemon_connection');
    invokeMock.mockResolvedValueOnce({ status_boot: { origin: 2, seq: 1 }, compatible: true });
    await expect(invokeGetDaemonConnection()).resolves.toEqual({
      status_boot: { origin: 2, seq: 1 },
      spawn_warning: null,
      compatible: true,
    });
    invokeMock.mockResolvedValueOnce({ status_boot: null, spawn_warning: 5, compatible: true });
    await expect(invokeGetDaemonConnection()).rejects.toThrow(BoundaryError);
  });

  it('reads whether the daemon can be used by command name and narrows the reply', async () => {
    const { invokeGetDaemonCompatibility } = await import('./session-client');
    invokeMock.mockResolvedValueOnce({ incompatible: true, rev: 4 });
    await expect(invokeGetDaemonCompatibility()).resolves.toEqual({ incompatible: true, rev: 4 });
    expect(invokeMock).toHaveBeenLastCalledWith('get_daemon_compatibility');
    invokeMock.mockResolvedValueOnce({ incompatible: 'yes', rev: 4 });
    await expect(invokeGetDaemonCompatibility()).rejects.toThrow(BoundaryError);
  });

  it('renames a window and returns the stored name', async () => {
    invokeMock.mockResolvedValueOnce('stored');
    await expect(invokeRenameWindow('w', 'asked')).resolves.toBe('stored');
    expect(invokeMock).toHaveBeenLastCalledWith('rename_window', { window_id: 'w', name: 'asked' });
    invokeMock.mockResolvedValueOnce(4);
    expect(await messageOf(invokeRenameWindow('w', 'x'))).toBe('rename_window: expected a string');
  });

  it('closes a window with the force flag it was given', async () => {
    invokeMock.mockResolvedValue('closed');
    await invokeCloseWindow('w', true);
    expect(invokeMock).toHaveBeenCalledWith('close_window', { window_id: 'w', force: true });
  });
});

describe('invokeNextFrames', () => {
  it('sends the acknowledgements and pairs each frame with its window', async () => {
    invokeMock.mockResolvedValue([
      ['a', frameWire(1)],
      ['b', frameWire(2)],
    ]);
    const onInvalid = vi.fn();
    const frames = await invokeNextFrames([{ window_id: 'a', seq: 0 }], onInvalid);
    expect(invokeMock).toHaveBeenCalledWith('next_frames', { acks: [{ window_id: 'a', seq: 0 }] });
    expect(frames.map(([id, frame]: [string, Frame]) => [id, frame.seq])).toEqual([
      ['a', 1],
      ['b', 2],
    ]);
    expect(onInvalid).not.toHaveBeenCalled();
  });

  it('reports a part that fails validation and returns the rest', async () => {
    invokeMock.mockResolvedValue([
      ['a', frameWire(1)],
      ['b', { seq: 'x' }],
      [7, frameWire(2)],
      'not-a-pair',
      ['c', frameWire(3)],
    ]);
    const errors: unknown[] = [];
    const frames = await invokeNextFrames([], (error) => errors.push(error));
    expect(frames.map(([id]) => id)).toEqual(['a', 'c']);
    expect(errors).toHaveLength(3);
    expect(errors.every((error) => error instanceof BoundaryError)).toBe(true);
    expect((errors[0] as Error).message).toMatch(/^next_frames\.frame\.seq/);
    expect((errors[1] as Error).message).toBe('next_frames.entry: expected a window id');
    expect((errors[2] as Error).message).toMatch(/^next_frames\.entry: expected an array/);
  });

  it('refuses a reply that is not a list', async () => {
    invokeMock.mockResolvedValue({});
    expect(await messageOf(invokeNextFrames([], vi.fn()))).toBe('next_frames: expected an array');
  });
});

describe('the restore candidates command', () => {
  it('keeps the candidates and when they were recorded', async () => {
    invokeMock.mockResolvedValue({
      windows: [{ position: 0, command: ['a'], cwd: '/', name: 'n' }],
      taken_at_epoch_s: 99,
    });
    const result = await invokeListRestoreCandidates();
    expect(invokeMock).toHaveBeenCalledWith('list_restore_candidates');
    expect(result.candidates).toHaveLength(1);
    expect(result.takenAtEpochS).toBe(99);
  });

  it('names the command when the reply is wrong', async () => {
    invokeMock.mockResolvedValue(5);
    expect(await messageOf(invokeListRestoreCandidates())).toMatch(/^list_restore_candidates/);
    invokeMock.mockResolvedValue({ windows: [], taken_at_epoch_s: 'x' });
    expect(await messageOf(invokeListRestoreCandidates())).toMatch(
      /^list_restore_candidates\.taken_at_epoch_s: expected an integer/
    );
  });
});

describe('the approval settings reply', () => {
  it('names the part that is wrong', async () => {
    invokeMock.mockResolvedValue(5);
    expect(await messageOf(invokeGetApprovalSettings())).toMatch(/^approval_settings/);
    const settings = (overrides: Wire): Wire => ({
      playbook: 'loaded',
      tools: [],
      plans_require_approval: false,
      ...overrides,
    });
    invokeMock.mockResolvedValue(settings({ tools: 5 }));
    expect(await messageOf(invokeGetApprovalSettings())).toBe(
      'approval_settings.tools: expected an array'
    );
    invokeMock.mockResolvedValue(settings({ tools: [5] }));
    expect(await messageOf(invokeGetApprovalSettings())).toBe(
      'approval_settings.tools: expected an object'
    );
  });
});

function profileWire(overrides: Wire = {}): Wire {
  return {
    id: 'p',
    display_name: 'P',
    detection: 'det',
    detection_warning: 'warn',
    cwd: '/work',
    command: ['p'],
    available: true,
    unavailable_reason: 'why',
    unavailable_kind: 'needs_native_program',
    unavailable_guidance: { text: 'guide', command: 'run-it', url: 'https://example.com/guide' },
    model: { aliases: [{ alias: 'fast', value: 'm' }] },
    effort: null,
    enabled: false,
    ...overrides,
  };
}

describe('invokeListProfiles', () => {
  it('keeps every field of a profile', async () => {
    invokeMock.mockResolvedValue({ profiles: [profileWire()], warnings: ['w'] });
    const result = await invokeListProfiles();
    expect(invokeMock).toHaveBeenCalledWith('list_profiles');
    expect(result.profiles[0]).toEqual({
      id: 'p',
      displayId: 'p',
      displayName: 'P',
      displayDetection: 'det',
      displayDetectionWarning: 'warn',
      cwd: '/work',
      displayCommand: 'p',
      available: true,
      reason: 'why',
      unavailableKind: 'needs_native_program',
      guidance: {
        text: 'guide',
        command: 'run-it',
        displayCommand: 'run-it',
        url: 'https://example.com/guide',
        displayUrl: 'https://example.com/guide',
      },
      model: { aliases: [{ alias: 'fast', value: 'm', displayAlias: 'fast', displayValue: 'm' }] },
      effort: null,
      enabled: false,
      limits: [],
    });
    expect(result.warnings).toEqual(['w']);
  });

  it.each(['http://example.com/guide', 'javascript:alert(1)', 'file:///etc/passwd'])(
    'shows no page for guidance whose page %s is not https',
    async (url) => {
      const guidance = { text: 't', command: 'c', url };
      invokeMock.mockResolvedValueOnce({
        profiles: [
          profileWire({
            unavailable_guidance: guidance,
            limits: [{ capability: 'effort', reason: 'r', guidance }],
          }),
        ],
      });
      const result = await invokeListProfiles();
      const shown = { text: 't', command: 'c', displayCommand: 'c', url: null, displayUrl: null };
      expect(result.profiles[0]?.guidance).toEqual(shown);
      expect(result.profiles[0]?.limits[0]?.guidance).toEqual(shown);
    }
  );

  it('keeps the detection warning only as display text, each control a space and each hidden character written out', async () => {
    invokeMock.mockResolvedValueOnce({
      profiles: [
        profileWire({ detection_warning: 'definition \u202Eexe.txt\u200B was\u0007 not found' }),
        profileWire({ detection_warning: null }),
      ],
    });
    const [warned, clean] = (await invokeListProfiles()).profiles;
    expect(warned?.displayDetectionWarning).toBe(
      'definition \\u{202E}exe.txt\\u{200B} was  not found'
    );
    expect(clean?.displayDetectionWarning).toBeNull();
  });

  it('reads guidance with no command or page as nulls', async () => {
    invokeMock.mockResolvedValueOnce({
      profiles: [profileWire({ unavailable_guidance: { text: 't', command: null, url: null } })],
    });
    const result = await invokeListProfiles();
    expect(result.profiles[0]?.guidance).toEqual({
      text: 't',
      command: null,
      displayCommand: null,
      url: null,
      displayUrl: null,
    });
  });

  it('reads a missing or null warnings list as empty', async () => {
    invokeMock.mockResolvedValueOnce({ profiles: [] });
    await expect(invokeListProfiles()).resolves.toEqual({ profiles: [], warnings: [] });
    invokeMock.mockResolvedValueOnce({ profiles: [], warnings: null });
    await expect(invokeListProfiles()).resolves.toEqual({ profiles: [], warnings: [] });
  });

  it.each<[string, Wire, RegExp]>([
    ['profiles not an array', { profiles: 5 }, /^list_profiles\.profiles: expected an array/],
    ['a profile not an object', { profiles: [5] }, /^list_profiles\.profiles: expected an object/],
    [
      'unavailable_kind not a string',
      { profiles: [profileWire({ unavailable_kind: 5 })] },
      /^list_profiles\.unavailable_kind: expected a string/,
    ],
    [
      'guidance not an object',
      { profiles: [profileWire({ unavailable_guidance: 'guide' })] },
      /^list_profiles\.unavailable_guidance: expected an object/,
    ],
    [
      'guidance text missing',
      { profiles: [profileWire({ unavailable_guidance: { command: null, url: null } })] },
      /^list_profiles\.unavailable_guidance\.text: expected a string/,
    ],
    [
      'guidance command not a string',
      { profiles: [profileWire({ unavailable_guidance: { text: 't', command: 5, url: null } })] },
      /^list_profiles\.unavailable_guidance\.command: expected a string/,
    ],
    [
      'guidance url not a string',
      { profiles: [profileWire({ unavailable_guidance: { text: 't', command: null, url: 5 } })] },
      /^list_profiles\.unavailable_guidance\.url: expected a string/,
    ],
    [
      'available not a boolean',
      { profiles: [profileWire({ available: 'yes' })] },
      /^list_profiles\.profiles\.available: expected a boolean/,
    ],
    [
      'command not an array',
      { profiles: [profileWire({ command: 'p' })] },
      /^list_profiles\.profiles\.command: expected an array/,
    ],
    [
      'command holding a number',
      { profiles: [profileWire({ command: ['p', 1] })] },
      /^list_profiles\.profiles\.command: expected a string entry/,
    ],
    [
      'model not an object',
      { profiles: [profileWire({ model: 5 })] },
      /^list_profiles\.profiles\.model: expected an object or null/,
    ],
    [
      'effort aliases not an array',
      { profiles: [profileWire({ effort: { aliases: 5 } })] },
      /^list_profiles\.profiles\.effort\.aliases: expected an array/,
    ],
    [
      'an alias entry not an object',
      { profiles: [profileWire({ effort: { aliases: [5] } })] },
      /effort\.aliases: expected an object entry/,
    ],
    [
      'an alias without a value',
      { profiles: [profileWire({ effort: { aliases: [{ alias: 'a' }] } })] },
      /effort\.aliases: expected string alias\/value fields/,
    ],
    [
      'an alias without a name',
      { profiles: [profileWire({ effort: { aliases: [{ value: 'a' }] } })] },
      /effort\.aliases: expected string alias\/value fields/,
    ],
    [
      'enabled not a boolean',
      { profiles: [profileWire({ enabled: 'no' })] },
      /^list_profiles\.profiles\.enabled: expected a boolean/,
    ],
    [
      'warnings holding a number',
      { profiles: [], warnings: [1] },
      /^list_profiles\.warnings: expected a string entry/,
    ],
    [
      'warnings not an array',
      { profiles: [], warnings: 'w' },
      /^list_profiles\.warnings: expected an array/,
    ],
    [
      'detection_warning not text',
      { profiles: [profileWire({ detection_warning: 5 })] },
      /^list_profiles\.detection_warning: expected a string/,
    ],
    [
      'cwd not text',
      { profiles: [profileWire({ cwd: 5 })] },
      /^list_profiles\.cwd: expected a string/,
    ],
  ])('names the part when %s', async (_name, reply, pattern) => {
    invokeMock.mockResolvedValue(reply);
    expect(await messageOf(invokeListProfiles())).toMatch(pattern);
  });

  it('reads a profile with no enabled key as enabled', async () => {
    const wire = profileWire();
    delete wire['enabled'];
    invokeMock.mockResolvedValue({ profiles: [wire] });
    expect((await invokeListProfiles()).profiles[0]?.enabled).toBe(true);
  });

  it('names the command when the reply is not an object', async () => {
    invokeMock.mockResolvedValue(5);
    expect(await messageOf(invokeListProfiles())).toMatch(/^list_profiles: expected an object/);
  });
});

describe('the profile and detection commands', () => {
  it('names set_profile_enabled and its enabled flag', async () => {
    invokeMock.mockResolvedValue({ profile: 'p', enabled: 'x' });
    expect(await messageOf(invokeSetProfileEnabled('p', true))).toBe(
      'set_profile_enabled.enabled: expected a boolean'
    );
  });

  it('names list_detections and its names', async () => {
    invokeMock.mockResolvedValueOnce({ names: ['a', 'b'], warning: 'w' });
    await expect(invokeListDetections()).resolves.toEqual({ names: ['a', 'b'], warning: 'w' });
    expect(invokeMock).toHaveBeenLastCalledWith('list_detections');
    invokeMock.mockResolvedValueOnce({ names: 5 });
    expect(await messageOf(invokeListDetections())).toBe(
      'list_detections.names: expected an array'
    );
    invokeMock.mockResolvedValueOnce(5);
    expect(await messageOf(invokeListDetections())).toMatch(/^list_detections/);
  });

  it('names open_window when its reply is wrong', async () => {
    invokeMock.mockResolvedValue({ window_id: 5 });
    expect(await messageOf(invokeOpenWindow({ command: ['x'], cwd: '/' }))).toBe(
      'open_window.window_id: expected a string'
    );
  });
});

describe('the themes file path command', () => {
  it('reads the themes file path as text or null', async () => {
    const { invokeThemesFilePath } = await import('./session-client');
    invokeMock.mockResolvedValueOnce('/cfg/themes.toml');
    await expect(invokeThemesFilePath()).resolves.toBe('/cfg/themes.toml');
    expect(invokeMock).toHaveBeenLastCalledWith('themes_file_path');
    invokeMock.mockResolvedValueOnce(null);
    await expect(invokeThemesFilePath()).resolves.toBeNull();
    invokeMock.mockResolvedValueOnce(5);
    expect(await messageOf(invokeThemesFilePath())).toBe(
      'themes_file_path: expected a string or null, got number'
    );
  });
});

describe('the keymap commands', () => {
  it('reads the keymap file path as text or null', async () => {
    invokeMock.mockResolvedValueOnce('/cfg/keymap.toml');
    await expect(invokeKeymapFilePath()).resolves.toBe('/cfg/keymap.toml');
    expect(invokeMock).toHaveBeenLastCalledWith('keymap_file_path');
    invokeMock.mockResolvedValueOnce(null);
    await expect(invokeKeymapFilePath()).resolves.toBeNull();
    invokeMock.mockResolvedValueOnce(5);
    expect(await messageOf(invokeKeymapFilePath())).toBe(
      'keymap_file_path: expected a string or null, got number'
    );
  });

  it('turns a named refusal into a value and anything else into a BoundaryError', async () => {
    invokeMock.mockRejectedValueOnce('too_large');
    await expect(invokeSaveKeymap({})).resolves.toEqual({ ok: false, reason: 'too_large' });
    invokeMock.mockRejectedValueOnce('no_config_root');
    await expect(invokeSaveKeymap({})).resolves.toEqual({ ok: false, reason: 'no_config_root' });
    invokeMock.mockRejectedValueOnce('write_failed');
    await expect(invokeSaveKeymap({})).resolves.toEqual({ ok: false, reason: 'write_failed' });
    invokeMock.mockRejectedValueOnce('exploded');
    expect(await messageOf(invokeSaveKeymap({}))).toBe(
      'save_keymap: unrecognized rejection "exploded"'
    );
    invokeMock.mockRejectedValueOnce(new Error('x'));
    expect(await messageOf(invokeSaveKeymap({}))).toMatch(/^save_keymap: unrecognized rejection/);
    invokeMock.mockResolvedValueOnce(undefined);
    await expect(invokeSaveKeymap({ a: 'b' })).resolves.toEqual({ ok: true });
    expect(invokeMock).toHaveBeenLastCalledWith('save_keymap', { keys: { a: 'b' } });
  });

  it('names load_keymap and the part of its reply that is wrong', async () => {
    invokeMock.mockResolvedValueOnce({ keys: { a: 'Ctrl+A' }, legacy_entries: 2 });
    await expect(invokeLoadKeymap()).resolves.toEqual({
      keys: { a: 'Ctrl+A' },
      legacy_entries: 2,
    });
    expect(invokeMock).toHaveBeenLastCalledWith('load_keymap');
    invokeMock.mockResolvedValueOnce(5);
    expect(await messageOf(invokeLoadKeymap())).toMatch(/^load_keymap: expected an object/);
    invokeMock.mockResolvedValueOnce({ keys: 5, legacy_entries: 0 });
    expect(await messageOf(invokeLoadKeymap())).toMatch(/^load_keymap\.keys: expected an object/);
    invokeMock.mockResolvedValueOnce({ keys: { act: 1 }, legacy_entries: 0 });
    expect(await messageOf(invokeLoadKeymap())).toBe('load_keymap.keys.act: expected a string');
    invokeMock.mockResolvedValueOnce({ keys: {}, legacy_entries: -1 });
    expect(await messageOf(invokeLoadKeymap())).toBe(
      'load_keymap.legacy_entries: expected a non-negative integer'
    );
    invokeMock.mockResolvedValueOnce({ keys: {}, legacy_entries: 0, failure: 'x' });
    expect(await messageOf(invokeLoadKeymap())).toBe(
      'load_keymap.failure: unrecognized failure "x"'
    );
    invokeMock.mockResolvedValueOnce({ keys: {}, legacy_entries: 0, failure: 4 });
    expect(await messageOf(invokeLoadKeymap())).toBe('load_keymap.failure: unrecognized failure 4');
  });
});

describe('invokeLoadThemes refusals', () => {
  function themesWire(overrides: Wire = {}): Wire {
    return { themes: { dark: { bg: '#000' } }, vendor_assignments: { v: 'dark' }, ...overrides };
  }

  it('keeps themes, assignments and the default', async () => {
    invokeMock.mockResolvedValue(themesWire({ default_theme: 'dark' }));
    const result = await invokeLoadThemes();
    expect(invokeMock).toHaveBeenCalledWith('load_themes');
    expect(result.themes['dark']?.['bg']).toBe('#000');
    expect(result.vendorAssignments).toEqual({ v: 'dark' });
    expect(result.defaultTheme).toBe('dark');
  });

  it.each<[string, unknown, string]>([
    ['a reply that is not an object', 5, 'load_themes: expected an object'],
    [
      'themes that are not an object',
      themesWire({ themes: 5 }),
      'load_themes.themes: expected an object',
    ],
    [
      'a theme that is not an object',
      themesWire({ themes: { dark: 5 } }),
      'load_themes.themes.dark: expected an object',
    ],
    [
      'a token that is not text',
      themesWire({ themes: { dark: { bg: 5 } } }),
      'load_themes.themes.dark.bg: expected a string',
    ],
    [
      'assignments that are not an object',
      themesWire({ vendor_assignments: 5 }),
      'load_themes.vendor_assignments: expected an object',
    ],
    [
      'an assignment that is not text',
      themesWire({ vendor_assignments: { v: 5 } }),
      'load_themes.vendor_assignments.v: expected a string',
    ],
    [
      'a default theme that is not text',
      themesWire({ default_theme: 5 }),
      'load_themes.default_theme: expected a string',
    ],
    [
      'an unknown failure',
      themesWire({ failure: 'x' }),
      'load_themes.failure: unrecognized failure "x"',
    ],
    [
      'a failure that is not text',
      themesWire({ failure: 5 }),
      'load_themes.failure: unrecognized failure 5',
    ],
  ])('names the part for %s', async (_name, reply, message) => {
    invokeMock.mockResolvedValue(reply);
    expect(await messageOf(invokeLoadThemes())).toBe(message);
  });
});

describe('subscribeSession routing', () => {
  function appHandlers(overrides: Partial<AppEventHandlers> = {}): AppEventHandlers {
    return {
      onDaemonConnected: vi.fn(),
      onBoundaryError: vi.fn(),
      ...overrides,
    };
  }

  function windowHandlers(): WindowEventHandlers {
    return {
      onFrame: vi.fn(() => null),
      onExit: vi.fn(),
      onLink: vi.fn(),
    };
  }

  function push(name: string, payload: unknown): void {
    const handler = handlersByEvent.get(name);
    if (handler === undefined) {
      throw new Error(`no listener for ${name}`);
    }
    handler({ payload });
  }

  it('routes each application event to its handler with the narrowed payload', async () => {
    const app = appHandlers({
      onStatus: vi.fn(),
      onApprovalRequested: vi.fn(),
      onApprovalWithdrawn: vi.fn(),
      onApprovalReset: vi.fn(),
      onApprovalRegistrationRefused: vi.fn(),
      onDaemonRecovery: vi.fn(),
      onDaemonCompatibility: vi.fn(),
    });
    await subscribeSession(() => undefined, app);

    push(SESSION_EVENT.daemonConnected, { status_boot: { origin: 7, seq: 3 }, compatible: true });
    expect(app.onDaemonConnected).toHaveBeenCalledWith({
      status_boot: { origin: 7, seq: 3 },
      spawn_warning: null,
      compatible: true,
    });
    push(SESSION_EVENT.status, { window_id: 'w', status: 'idle' });
    expect(app.onStatus).toHaveBeenCalledWith({
      window_id: 'w',
      detected: { status: 'idle' },
      exit_code: null,
    });
    push(SESSION_EVENT.approvalRequested, {
      request: {
        request_id: 'r',
        tool: 't',
        requester: { kind: 'external' },
      },
    });
    expect(app.onApprovalRequested).toHaveBeenCalledTimes(1);
    push(SESSION_EVENT.approvalWithdrawn, { request_id: 'r', reason: 'timeout' });
    expect(app.onApprovalWithdrawn).toHaveBeenCalledWith({ request_id: 'r', reason: 'timeout' });
    push(SESSION_EVENT.approvalReset, { requests: [] });
    expect(app.onApprovalReset).toHaveBeenCalledWith({ requests: [] });
    push(SESSION_EVENT.approvalRegistrationRefused, {});
    expect(app.onApprovalRegistrationRefused).toHaveBeenCalledWith({});
    push(SESSION_EVENT.daemonRecovery, { status: 'retrying', rev: 1 });
    expect(app.onDaemonRecovery).toHaveBeenCalledTimes(1);
    push(SESSION_EVENT.daemonCompatibility, { incompatible: true, rev: 2 });
    expect(app.onDaemonCompatibility).toHaveBeenCalledWith({ incompatible: true, rev: 2 });
    expect(app.onBoundaryError).not.toHaveBeenCalled();
  });

  it('accepts every application event when the optional handlers are absent', async () => {
    const app = appHandlers();
    await subscribeSession(() => undefined, app);
    push(SESSION_EVENT.status, { window_id: 'w', status: 'idle' });
    push(SESSION_EVENT.approvalRequested, {
      request: { request_id: 'r', tool: 't', requester: { kind: 'external' } },
    });
    push(SESSION_EVENT.approvalWithdrawn, { request_id: 'r', reason: 'timeout' });
    push(SESSION_EVENT.approvalReset, { requests: [] });
    push(SESSION_EVENT.approvalRegistrationRefused, {});
    push(SESSION_EVENT.daemonRecovery, { status: 'idle', rev: 0 });
    expect(app.onBoundaryError).not.toHaveBeenCalled();
  });

  it('reports a bad application payload to the boundary-error sink and not to its handler', async () => {
    const app = appHandlers({
      onStatus: vi.fn(),
      onDaemonRecovery: vi.fn(),
      onDaemonCompatibility: vi.fn(),
    });
    await subscribeSession(() => undefined, app);
    push(SESSION_EVENT.status, { status: 'idle' });
    push(SESSION_EVENT.daemonRecovery, 5);
    push(SESSION_EVENT.daemonCompatibility, { incompatible: true });
    push(SESSION_EVENT.daemonConnected, { status_boot: null, spawn_warning: 5, compatible: true });
    expect(app.onStatus).not.toHaveBeenCalled();
    expect(app.onDaemonRecovery).not.toHaveBeenCalled();
    expect(app.onDaemonCompatibility).not.toHaveBeenCalled();
    expect(app.onDaemonConnected).not.toHaveBeenCalled();
    expect(app.onBoundaryError).toHaveBeenCalledTimes(4);
  });

  it('hands the availability the core read again, and a lost GUI presence, to their handlers', async () => {
    const onDesktopNoticeAvailability = vi.fn();
    const onGuiPresenceLost = vi.fn();
    const app = appHandlers({ onDesktopNoticeAvailability, onGuiPresenceLost });
    await subscribeSession(() => undefined, app);

    push('desktop-notice://availability', { availability: 'blocked-for-user' });
    expect(onDesktopNoticeAvailability).toHaveBeenCalledWith({ availability: 'blocked-for-user' });
    // The lost event carries nothing; what the presence is now is read through the command.
    push('gui-presence://lost', null);
    expect(onGuiPresenceLost.mock.calls).toEqual([[]]);
    expect(app.onBoundaryError).not.toHaveBeenCalled();

    push('desktop-notice://availability', { availability: 'off' });
    expect(onDesktopNoticeAvailability).toHaveBeenCalledTimes(1);
    expect(app.onBoundaryError).toHaveBeenCalledTimes(1);
  });

  it('routes a window event to the handlers of the window it names', async () => {
    const mine = windowHandlers();
    const app = appHandlers();
    await subscribeSession((id) => (id === 'w' ? mine : undefined), app);

    push(SESSION_EVENT.exit, { window_id: 'w', exit_code: 3 });
    push(SESSION_EVENT.windowLink, {
      window_id: 'w',
      state: 'lost',
      reason: 'reconnect_failed',
      epoch: 2,
    });
    push(SESSION_EVENT.windowLink, { window_id: 'w', state: 'superseded', epoch: 3 });
    expect(mine.onExit).toHaveBeenCalledWith({ window_id: 'w', exit_code: 3 });
    expect(vi.mocked(mine.onLink).mock.calls).toEqual([
      [{ window_id: 'w', state: 'lost', reason: 'reconnect_failed', epoch: 2 }],
      [{ window_id: 'w', state: 'superseded', epoch: 3 }],
    ]);
  });

  it('drops a window event for a window nobody holds, and reports a bad one', async () => {
    const app = appHandlers();
    await subscribeSession(() => undefined, app);
    push(SESSION_EVENT.exit, { window_id: 'ghost', exit_code: 0 });
    expect(app.onBoundaryError).not.toHaveBeenCalled();
    push(SESSION_EVENT.exit, { exit_code: 0 });
    push(SESSION_EVENT.windowLink, 5);
    push(SESSION_EVENT.windowLink, null);
    expect(app.onBoundaryError).toHaveBeenCalledTimes(3);
  });

  it('cancels every subscription it made', async () => {
    const unlisten = await subscribeSession(() => undefined, appHandlers());
    expect(listenMock).toHaveBeenCalledTimes(handlersByEvent.size);
    expect(unlistenMock).not.toHaveBeenCalled();
    unlisten();
    expect(unlistenMock).toHaveBeenCalledTimes(handlersByEvent.size);
  });
});

describe('subscribeWindowList', () => {
  it('listens to the window list the core polls and reports a bad snapshot', async () => {
    const onList = vi.fn();
    const onBoundaryError = vi.fn();
    await subscribeWindowList(onList, onBoundaryError);
    const handler = handlersByEvent.get('session://window-list');
    expect(handler).toBeDefined();
    handler?.({ payload: { windows: [] } });
    expect(onList).toHaveBeenCalledWith({ windows: [] });
    handler?.({ payload: 5 });
    expect(onBoundaryError).toHaveBeenCalledTimes(1);
    expect(onList).toHaveBeenCalledTimes(1);
  });
});

/**
 * Every command that reaches the daemon fails with the one structured shape
 * the core serializes, whichever client calls it. Each client hands the
 * caller the same Error, told by the core's own sentence, so a caller reads
 * the kind of failure rather than the wording of it.
 */
describe('a daemon command refusal reaches the caller as the one failure error', () => {
  const REJECTION = {
    kind: 'rejected',
    code: 'invalid_argument',
    message: 'unknown plan',
    rejected_argument: 'plan_id',
    text: 'the daemon rejected the request: invalid_argument: unknown plan',
  };
  const GATE_REFUSAL = {
    kind: 'unsupported',
    request_type: 'list_plans',
    text: 'not sent, as the connected daemon speaks another wire revision: list_plans',
  };

  it.each<[string, () => Promise<unknown>]>([
    ['session client', () => invokeListWindows()],
    ['plan client', () => invokeListPlans()],
    ['ticket client', () => invokeListTicketWorkspaces()],
    ['model client', () => invokeListModelChoices('claude-code', 1)],
    ['profile-detail client', () => invokeGetProfileDetail('claude-code')],
    ['MCP-registration client', () => invokeListMcpRegistrations(1)],
  ])('the %s narrows every kind of refusal into it', async (_client, call) => {
    const caught = async (rejection: unknown): Promise<unknown> => {
      invokeMock.mockRejectedValueOnce(rejection);
      return call().then(
        () => 'resolved',
        (error: unknown) => error
      );
    };

    const rejected = await caught(REJECTION);
    expect(rejected).toBeInstanceOf(CommandFailureError);
    expect(rejected).toMatchObject({
      message: REJECTION.text,
      failure: {
        kind: 'rejected',
        code: 'invalid_argument',
        message: 'unknown plan',
        rejectedArgument: 'plan_id',
        text: REJECTION.text,
      },
    });

    const gated = await caught(GATE_REFUSAL);
    expect(gated).toBeInstanceOf(CommandFailureError);
    expect(gated).toMatchObject({
      message: GATE_REFUSAL.text,
      failure: { kind: 'unsupported', requestType: 'list_plans', text: GATE_REFUSAL.text },
    });

    const bare = await caught('invalid args for command');
    expect(bare).toBeInstanceOf(CommandFailureError);
    expect(bare).toMatchObject({
      message: 'invalid args for command',
      failure: { kind: 'bare', text: 'invalid args for command' },
    });

    const malformed = await caught({ kind: 'rejected', code: 'invalid_argument' });
    expect(malformed).toBeInstanceOf(BoundaryError);
  });
});

describe('invokeShowDesktopNotice', () => {
  it('asks the core to show the notice by its target, title and body', async () => {
    const { invokeShowDesktopNotice } = await import('./session-client');
    const { desktopNoticeForPermission } = await import('../notices/desktop-notices');
    const { readPreferences } = await import('../notices/notification-preferences');
    const notice = desktopNoticeForPermission(
      {
        request_id: 'r',
        tool: 't',
        displayTool: sanitizeForDisplay('t'),
        requester: { kind: 'unknown', window_id: null, name: null },
        text: null,
      },
      readPreferences(null)
    );
    if (notice === null) {
      throw new Error('no notice for a permission request with every row on');
    }
    invokeMock.mockResolvedValue(null);

    await invokeShowDesktopNotice(notice);

    expect(invokeMock).toHaveBeenCalledWith('show_desktop_notice', {
      target: { kind: 'permission', requester: 'unknown' },
      title: notice.title,
      body: null,
    });
  });
});

describe('invokeGetDesktopNoticeAvailability', () => {
  it('reads whether the system shows desktop notices by command name and narrows the reply', async () => {
    const { invokeGetDesktopNoticeAvailability } = await import('./session-client');

    invokeMock.mockResolvedValueOnce({ availability: 'no-server' });
    await expect(invokeGetDesktopNoticeAvailability()).resolves.toEqual({
      availability: 'no-server',
    });
    expect(invokeMock).toHaveBeenLastCalledWith('get_desktop_notice_availability');

    invokeMock.mockResolvedValueOnce({ availability: 5 });
    await expect(invokeGetDesktopNoticeAvailability()).rejects.toBeInstanceOf(BoundaryError);
  });
});

describe('invokeGetGuiPresence', () => {
  it('reads whether this GUI holds its instance presence by command name and narrows the reply', async () => {
    const { invokeGetGuiPresence } = await import('./session-client');

    invokeMock.mockResolvedValueOnce({ status: 'unavailable', reason: 'os error 5' });
    await expect(invokeGetGuiPresence()).resolves.toEqual({ status: 'unavailable' });
    expect(invokeMock).toHaveBeenLastCalledWith('get_gui_presence');

    invokeMock.mockResolvedValueOnce(null);
    await expect(invokeGetGuiPresence()).resolves.toBeNull();

    invokeMock.mockResolvedValueOnce({ status: 'gone' });
    await expect(invokeGetGuiPresence()).rejects.toBeInstanceOf(BoundaryError);
  });
});

describe('invokeTakePendingDesktopNotice', () => {
  it('takes where the last clicked notice leads with no argument, or null when nothing waits', async () => {
    const { invokeTakePendingDesktopNotice } = await import('./session-client');

    invokeMock.mockResolvedValueOnce({ kind: 'window', window_id: 'w' });
    await expect(invokeTakePendingDesktopNotice()).resolves.toEqual({
      kind: 'window',
      window_id: 'w',
    });
    expect(invokeMock).toHaveBeenLastCalledWith('take_pending_desktop_notice');

    invokeMock.mockResolvedValueOnce({ kind: 'permission', requester: 'external' });
    await expect(invokeTakePendingDesktopNotice()).resolves.toEqual({
      kind: 'permission',
      requester: 'external',
    });

    invokeMock.mockResolvedValueOnce(null);
    await expect(invokeTakePendingDesktopNotice()).resolves.toBeNull();
  });
});

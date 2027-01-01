/**
 * Continuing a window's work in another CLI, at the boundary: what the two
 * commands send, and how the daemon's word about the transcript is read.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

import { invokeContinueWindow, invokeGetTranscriptPlace } from './continue-client';
import { BoundaryError, type TranscriptPlace } from './session-boundary';

const PLACE: TranscriptPlace = {
  path: '/home/someone/\u00a0s.jsonl',
  real_path: '/data/s.jsonl',
  handed_path: '\\\\wsl.localhost\\Ubuntu\\data\\s.jsonl',
  usual: 'outside',
  environment: 'Ubuntu',
};

beforeEach(() => {
  invokeMock.mockReset();
});

describe('invokeGetTranscriptPlace', () => {
  it('asks for the window alone, or for the launch profile of the receiving CLI as well', async () => {
    invokeMock.mockResolvedValue({ place: PLACE });

    await invokeGetTranscriptPlace('w1', null);
    await invokeGetTranscriptPlace('w1', 'codex-cli');

    expect(invokeMock.mock.calls).toEqual([
      ['get_transcript_place', { window_id: 'w1' }],
      ['get_transcript_place', { window_id: 'w1', profile: 'codex-cli' }],
    ]);
  });

  it('keeps every part of the place as the daemon told it', async () => {
    invokeMock.mockResolvedValueOnce({ place: PLACE });

    expect(await invokeGetTranscriptPlace('w1', null)).toEqual({ place: PLACE, block: null });
  });

  it('keeps where the usual folder leads when that folder is a link', async () => {
    const place = { path: '/s.jsonl', usual: 'linked', usual_leads_to: '/data/records' };
    invokeMock.mockResolvedValueOnce({ place });

    expect((await invokeGetTranscriptPlace('w1', null)).place).toEqual(place);
  });

  it.each([
    ['missing', 'missing'],
    ['timed_out', 'timed_out'],
    ['on_network', 'on_network'],
    ['a_reason_of_a_later_daemon', 'unreadable'],
  ])('reads the block %s as %s', async (told, read) => {
    invokeMock.mockResolvedValueOnce({
      place: { path: '/s.jsonl', usual: 'unknown' },
      block: told,
    });

    expect((await invokeGetTranscriptPlace('w1', null)).block).toBe(read);
  });

  it.each([
    ['no place', {}],
    ['a place without its path', { place: { usual: 'inside' } }],
    ['a path that is no text', { place: { path: 1, usual: 'inside' } }],
    ['a word for the usual folder that is none', { place: { path: '/s', usual: 'maybe' } }],
    ['a block that is no text', { place: { path: '/s', usual: 'inside' }, block: true }],
  ])('refuses a reply with %s', async (_label, reply) => {
    invokeMock.mockResolvedValueOnce(reply);

    await expect(invokeGetTranscriptPlace('w1', null)).rejects.toThrow(BoundaryError);
  });
});

describe('invokeContinueWindow', () => {
  const REQUEST = { windowId: 'w1', profile: 'codex-cli', request: 'Go on.', seen: PLACE };

  it('sends the place the user saw exactly as it was told', async () => {
    invokeMock.mockResolvedValueOnce({ window_id: 'w2' });

    const opened = await invokeContinueWindow({ ...REQUEST, cwd: '/work' });

    expect(opened).toEqual({ windowId: 'w2', detectionWarning: null });
    expect(invokeMock).toHaveBeenCalledWith('continue_window', {
      window_id: 'w1',
      profile: 'codex-cli',
      cwd: '/work',
      request: 'Go on.',
      seen: PLACE,
    });
  });

  it('leaves a blank folder out, which is the one of the window whose work goes on', async () => {
    invokeMock.mockResolvedValueOnce({ window_id: 'w2' });

    await invokeContinueWindow({ ...REQUEST, cwd: '' });

    expect(invokeMock.mock.calls[0]?.[1]).not.toHaveProperty('cwd');
  });
});

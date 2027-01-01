/**
 * Client for continuing a window's work in another CLI: where the window's
 * transcript is, and the opening of the window that goes on from it. The place
 * the daemon tells is kept as it came, since it is sent back to be held
 * against the daemon's own before anything is handed over.
 */
import { invokeDaemonCommand } from './command-invoke';
import {
  narrowTranscriptPlaceReply,
  type TranscriptPlace,
  type TranscriptPlaceReply,
} from './session-boundary';
import { narrowOpenWindowResult, type OpenWindowResult } from './session-client';

/** What a window that goes on with another's work is opened with. */
export interface ContinueRequest {
  /** The window whose work goes on. */
  windowId: string;
  /** The launch profile of the window to open. */
  profile: string;
  /** Its folder; blank for the one of the window whose work goes on. */
  cwd: string;
  /** What its CLI is asked to do next. */
  request: string;
  /** The place the user was shown. */
  seen: TranscriptPlace;
}

/**
 * Asks where a window's transcript is, and with `profile` whether the CLI of
 * that launch profile can be handed it.
 *
 * @throws when the core rejects the request or the reply fails validation.
 */
export async function invokeGetTranscriptPlace(
  windowId: string,
  profile: string | null
): Promise<TranscriptPlaceReply> {
  return narrowTranscriptPlaceReply(
    await invokeDaemonCommand('get_transcript_place', {
      window_id: windowId,
      ...(profile === null ? {} : { profile }),
    })
  );
}

/**
 * Opens a window that goes on with another's work.
 *
 * @throws when the core rejects the request -- `transcript_changed` when the
 * place is no longer the one in `seen` -- or the reply fails validation.
 */
export async function invokeContinueWindow(request: ContinueRequest): Promise<OpenWindowResult> {
  const { windowId, profile, cwd, seen } = request;
  return narrowOpenWindowResult(
    await invokeDaemonCommand('continue_window', {
      window_id: windowId,
      profile,
      ...(cwd === '' ? {} : { cwd }),
      request: request.request,
      seen,
    })
  );
}

import type { DisplayLine } from '../display/untrusted-text';
import type { WindowEntry } from '../stores/window-registry';

/** What a window asks or does, in its CLI's own words; `null` when it did not say. */
export function saidBy({ statusDetail }: Pick<WindowEntry, 'statusDetail'>): DisplayLine | null {
  return statusDetail === undefined || statusDetail.kind === 'none' ? null : statusDetail.text;
}

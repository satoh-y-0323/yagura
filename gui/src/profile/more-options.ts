/**
 * What the New window dialog has set under **More options**, told beside it
 * while it is closed, so a value kept from an earlier launch is never sent
 * unseen.
 */
import { sanitizeForDisplay, type DisplayLine } from '../display/untrusted-text';
import { mappedLaunchOptionValues, type LaunchProfile } from './launch-profile-choices';

/** What the fields under More options hold. */
export interface MoreOptionsValues {
  /** The chosen profile; `''` is the Custom command. */
  profile: string;
  role: string;
  model: string;
  effort: string;
  name: string;
  detection: string;
}

/** One field that holds something other than its default. */
export interface SetOption {
  key: 'role' | 'model' | 'effort' | 'name' | 'detection';
  value: DisplayLine;
}

/**
 * The fields that change what Open does, in the order they are shown: a value
 * the chosen profile does not take is left out, as it is not sent.
 *
 * @param values what the fields hold
 * @param profiles the launch profiles on offer
 */
export function setOptions(
  values: MoreOptionsValues,
  profiles: readonly LaunchProfile[]
): SetOption[] {
  const isCustom = values.profile === '';
  const { model, effort } = isCustom
    ? { model: '', effort: '' }
    : mappedLaunchOptionValues(profiles, values.profile, values);
  const held: [SetOption['key'], string][] = [
    ['role', isCustom ? '' : values.role],
    ['model', model],
    ['effort', effort],
    ['name', values.name.trim()],
    ['detection', isCustom ? values.detection : ''],
  ];
  return held
    .filter(([, value]) => value !== '')
    .map(([key, value]) => ({ key, value: sanitizeForDisplay(value) }));
}

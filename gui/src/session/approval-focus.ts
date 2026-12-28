/**
 * Where the keyboard goes back to once a request for permission is answered. Pure: the shell
 * tells where the focus moves.
 */

/** Where an element is, as far as a request for permission goes. */
export type FocusSite =
  /** In a request. */
  | 'asked'
  /** In what is open over the page for a while: a dialog, the palette, a menu or a list. */
  | 'over'
  /** Anywhere else. */
  | 'page'
  /** On nothing, or in another application. */
  | 'nowhere';

/**
 * The place to go back to after the focus moved. It is taken when the focus comes to a request
 * and kept until the user goes elsewhere on the page: to another application and back, or through
 * a dialog, they come back to the same request.
 * @param origin the place held until now, `null` for none
 * @param originNow reads the place the focus came from
 */
export function originAfterMove<O>(
  origin: O | null,
  { from, to }: { from: FocusSite; to: FocusSite },
  originNow: () => O
): O | null {
  switch (to) {
    case 'asked':
      return origin ?? (from === 'asked' ? null : originNow());
    case 'over':
    case 'nowhere':
      return origin;
    case 'page':
      return null;
  }
}

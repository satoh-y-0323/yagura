/** How wide a text is drawn, estimated from its letters: no font is measured. */

// From the CJK radicals on, letters are about twice as wide.
const FIRST_WIDE_CODE_POINT = 0x2e80;

/** About how many narrow letters `text` is as wide as. */
export function letterWidth(text: string): number {
  let width = 0;
  for (const letter of text) {
    width += (letter.codePointAt(0) ?? 0) >= FIRST_WIDE_CODE_POINT ? 2 : 1;
  }
  return width;
}

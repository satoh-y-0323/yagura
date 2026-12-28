import { describe, it, expect } from 'vitest';

import { CHAT_DRAWER_WIDTH as DRAWER } from '../chat/chat-drawer-width';
import { keptSidebarWidth, shownSidebarWidth, SIDEBAR_WIDTH } from './sidebar-width';
import {
  clampStoredWidth,
  createStoredWidth,
  keptWidth,
  readStoredWidth,
  stepStoredWidth,
  storedWidthRange,
  type StoredWidthSpec,
} from './stored-width';

/** A column of at most half of what it shares. */
const HALF: StoredWidthSpec = {
  key: 'half',
  min: 300,
  defaultWidth: 380,
  max: { fraction: 0.5 },
};

const SIDEBAR_KEY = 'yagura.sidebar-width';
const DRAWER_KEY = 'yagura.chat-drawer-width';

function makeFakeStorage(): {
  storage: Pick<Storage, 'getItem' | 'setItem'>;
  store: Map<string, string>;
} {
  const store = new Map<string, string>();
  return {
    storage: {
      getItem: (key) => store.get(key) ?? null,
      setItem: (key, value) => {
        store.set(key, value);
      },
    },
    store,
  };
}

describe('sidebar width - clamps to [200, 560], boundaries included', () => {
  it.each([
    [199, 200],
    [0, 200],
    [-1000, 200],
    [561, 560],
    [10000, 560],
  ])('rounds %j to %j', (input, expected) => {
    expect(clampStoredWidth(SIDEBAR_WIDTH, input)).toBe(expected);
  });

  it.each([[200], [560], [288], [350]])('returns %j unchanged inside the range', (input) => {
    expect(clampStoredWidth(SIDEBAR_WIDTH, input)).toBe(input);
  });

  it.each([[NaN], [Infinity], [-Infinity]])('falls back to the default 288 for %j', (input) => {
    expect(clampStoredWidth(SIDEBAR_WIDTH, input)).toBe(288);
  });
});

describe('sidebar width - a list the layout made narrower than the user did', () => {
  it.each([
    ['not drawn yet', 360, null, 360],
    ['as wide as it was set', 360, 360, 360],
    ['only rounded', 288.6, 288, 288.6],
    ['made narrower', 360, 230, 230],
  ])('is shown in the width it has: %s', (_, kept, measured, shown) => {
    expect(shownSidebarWidth(kept, measured)).toBe(shown);
  });

  it.each([
    ['narrower, from where the edge is', 360, 230, 214, 214],
    ['wider, for which there is no room', 360, 230, 246, 360],
    ['back to where the press was', 360, 230, 230, 360],
    ['wider, with room', 288, 288, 304, 304],
    ['beyond the range', 288, 288, 900, 560],
  ])('keeps the right width when its edge is moved %s', (_, kept, shown, wanted, expected) => {
    expect(keptSidebarWidth(kept, shown, wanted)).toBe(expected);
  });
});

describe('sidebar width - reading a stored value never throws and lands in range', () => {
  it.each([
    [null, 288],
    ['', 288],
    ['not-a-number', 288],
    ['12px', 288],
    ['Infinity', 288],
    ['-Infinity', 288],
    ['100', 200],
    ['660', 560],
    ['288.5', 288.5],
    ['999.9', 560],
  ])('%j reads back as %j', (raw, expected) => {
    let result: number | undefined;
    expect(() => {
      result = readStoredWidth(SIDEBAR_WIDTH, raw);
    }).not.toThrow();
    expect(result).toBe(expected);
  });

  it.each(['   ', '\t\n'])('treats the blank value %j as absent', (raw) => {
    expect(readStoredWidth(SIDEBAR_WIDTH, raw)).toBe(288);
  });

  it('reads a number that has surrounding whitespace', () => {
    expect(readStoredWidth(SIDEBAR_WIDTH, ' 300 ')).toBe(300);
  });
});

describe('sidebar width - persisted under yagura.sidebar-width', () => {
  it('keeps the width under the yagura.sidebar-width key', () => {
    const { storage, store } = makeFakeStorage();
    createStoredWidth(SIDEBAR_WIDTH, storage).save(300);
    expect([...store.entries()]).toEqual([[SIDEBAR_KEY, '300']]);
  });

  it('reads the width back from the yagura.sidebar-width key', () => {
    const { storage, store } = makeFakeStorage();
    store.set(SIDEBAR_KEY, '350');
    store.set(DRAWER_KEY, '420');
    expect(createStoredWidth(SIDEBAR_WIDTH, storage).load()).toBe(350);
  });

  it.each([
    [400, 400],
    [1060, 560],
    [-300, 200],
  ])('save(%j) then load() gives %j', (saved, expected) => {
    const { storage } = makeFakeStorage();
    const width = createStoredWidth(SIDEBAR_WIDTH, storage);
    width.save(saved);
    expect(width.load()).toBe(expected);
  });

  it('load() gives the default 288 when nothing has been stored yet', () => {
    const { storage } = makeFakeStorage();
    expect(createStoredWidth(SIDEBAR_WIDTH, storage).load()).toBe(288);
  });

  it('the sidebar is between 200 and 560 wide', () => {
    expect(storedWidthRange(SIDEBAR_WIDTH)).toEqual({ min: 200, max: 560 });
  });
});

describe('stored width - degrades instead of throwing when storage is broken', () => {
  it('load() gives the default when getItem throws', () => {
    const throwingStorage: Pick<Storage, 'getItem' | 'setItem'> = {
      getItem: () => {
        throw new Error('boom');
      },
      setItem: () => {},
    };
    let loaded: number | undefined;
    expect(() => {
      loaded = createStoredWidth(SIDEBAR_WIDTH, throwingStorage).load();
    }).not.toThrow();
    expect(loaded).toBe(288);
  });

  it('save() does not throw when setItem throws', () => {
    const throwingStorage: Pick<Storage, 'getItem' | 'setItem'> = {
      getItem: () => null,
      setItem: () => {
        throw new Error('boom');
      },
    };
    expect(() => createStoredWidth(SIDEBAR_WIDTH, throwingStorage).save(300)).not.toThrow();
  });

  it('load() gives the default when the stored value is corrupted', () => {
    const corruptedStorage: Pick<Storage, 'getItem' | 'setItem'> = {
      getItem: () => 'not-a-number',
      setItem: () => {},
    };
    expect(createStoredWidth(SIDEBAR_WIDTH, corruptedStorage).load()).toBe(288);
  });
});

describe('a fractional maximum - clamps to [300, floor(context / 2)], boundaries included', () => {
  it.each([
    // [px, contextWidth, expected]
    [299, 1000, 300],
    [0, 1000, 300],
    [-500, 1000, 300],
    [300, 1000, 300],
    [380, 1000, 380],
    [500, 1000, 500],
    [501, 1000, 500],
    [10000, 1000, 500],
    // odd and fractional context widths: the maximum is floored
    [700, 1401, 700],
    [701, 1401, 700],
    [701, 1400.9, 700],
    [700.5, 1401, 700],
  ])('clamps %j in a context of %j to %j', (px, contextWidth, expected) => {
    expect(clampStoredWidth(HALF, px, contextWidth)).toBe(expected);
  });

  it('the maximum follows the context width rather than a fixed number', () => {
    expect(clampStoredWidth(HALF, 10000, 800)).toBe(400);
    expect(clampStoredWidth(HALF, 10000, 1400)).toBe(700);
  });
});

describe('a fractional maximum - in a narrow context the half maximum wins over the minimum', () => {
  it.each([
    [50, 400, 200],
    [300, 400, 200],
    [350, 400, 200],
    [10000, 400, 200],
    [10, 599, 299],
  ])('clamps %j in a context of %j to %j', (px, contextWidth, expected) => {
    expect(clampStoredWidth(HALF, px, contextWidth)).toBe(expected);
  });

  it('when half the context equals the minimum, every width becomes the minimum', () => {
    for (const px of [0, 299, 300, 301, 1000]) {
      expect(clampStoredWidth(HALF, px, 600)).toBe(300);
    }
  });
});

describe('a fractional maximum - a non-finite width is the default passed through the same range', () => {
  it.each([[NaN], [Infinity], [-Infinity]])('%j in a wide context gives the default 380', (px) => {
    expect(clampStoredWidth(HALF, px, 1000)).toBe(380);
  });

  it.each([[NaN], [Infinity], [-Infinity]])(
    '%j in a context narrower than twice the default gives half the context',
    (px) => {
      expect(clampStoredWidth(HALF, px, 700)).toBe(350);
    }
  );

  it.each([[NaN], [Infinity], [-Infinity]])(
    '%j in a context narrower than twice the minimum still gives half the context',
    (px) => {
      expect(clampStoredWidth(HALF, px, 400)).toBe(200);
    }
  );
});

describe('a fractional maximum - the range a separator reports', () => {
  it.each([
    [1000, { min: 300, max: 500 }],
    [1401, { min: 300, max: 700 }],
    // the maximum wins, so the reported minimum never exceeds the maximum
    [400, { min: 200, max: 200 }],
  ])('in a context of %j the range is %j', (contextWidth, expected) => {
    expect(storedWidthRange(HALF, contextWidth)).toEqual(expected);
  });
});

describe('drawer width - leaves the window beside it 420px, and is never below 300', () => {
  it.each([
    // [px, contextWidth, expected]: 723 is the row of an application 800px wide
    [380, 723, 303],
    [300, 723, 300],
    [0, 723, 300],
    [380, 799.9, 379],
    [380, 800, 380],
    [10000, 1200, 780],
    // with no room for both the drawer keeps its minimum
    [380, 600, 300],
    [NaN, 1000, 380],
  ])('clamps %j in a context of %j to %j', (px, contextWidth, expected) => {
    expect(clampStoredWidth(DRAWER, px, contextWidth)).toBe(expected);
  });

  it.each([
    [1000, { min: 300, max: 580 }],
    [500, { min: 300, max: 300 }],
    [undefined, { min: 300, max: Infinity }],
  ])('in a context of %j a separator reports %j', (contextWidth, expected) => {
    expect(storedWidthRange(DRAWER, contextWidth)).toEqual(expected);
  });

  it.each([
    ['wider, for which there is no room', 500, 303, 319, 500],
    ['back to where it was', 500, 303, 303, 500],
    ['narrower, from where the edge is', 500, 303, 301, 301],
    ['wider, with room', 303, 303, 303.5, 303],
  ])(
    'a drawer drawn narrower keeps its width when moved %s',
    (_, kept, shown, wanted, expected) => {
      expect(keptWidth(DRAWER, kept, shown, wanted, 723)).toBe(expected);
    }
  );
});

describe('drawer width - a stored value is raised to the minimum, with no context upper bound', () => {
  it.each([
    ['299', 300],
    ['0', 300],
    ['-40', 300],
    ['300', 300],
    ['380', 380],
    ['350.5', 350.5],
    // the upper bound depends on the context, which is applied when drawing
    ['900', 900],
    ['10000', 10000],
  ])('%j reads back as %j', (raw, expected) => {
    expect(readStoredWidth(DRAWER, raw)).toBe(expected);
  });
});

describe('drawer width - persisted under its own key', () => {
  it(`save() writes under ${DRAWER_KEY}`, () => {
    const { storage, store } = makeFakeStorage();
    createStoredWidth(DRAWER, storage).save(420);

    expect([...store.keys()]).toEqual([DRAWER_KEY]);
    expect(Number(store.get(DRAWER_KEY))).toBe(420);
  });

  it(`load() reads what is stored under ${DRAWER_KEY}`, () => {
    const { storage, store } = makeFakeStorage();
    store.set(DRAWER_KEY, '440');
    store.set(SIDEBAR_KEY, '400');

    expect(createStoredWidth(DRAWER, storage).load()).toBe(440);
  });

  it.each([
    [320, 320],
    [5000, 5000],
    [50, 300],
    [NaN, 380],
  ])('save(%j) then load() gives %j', (saved, expected) => {
    const { storage } = makeFakeStorage();
    const width = createStoredWidth(DRAWER, storage);
    width.save(saved);
    expect(width.load()).toBe(expected);
  });

  it('load() gives the default 380 when nothing has been stored yet', () => {
    const { storage } = makeFakeStorage();
    expect(createStoredWidth(DRAWER, storage).load()).toBe(380);
  });
});

describe('stepping by 16px from the keyboard goes through the same range', () => {
  it.each([
    [300, 'wider', 316],
    [300, 'narrower', 284],
    [550, 'wider', 560],
    [560, 'wider', 560],
    [210, 'narrower', 200],
    [200, 'narrower', 200],
  ] as const)('the sidebar at %j stepped %s is %j', (px, direction, expected) => {
    expect(stepStoredWidth(SIDEBAR_WIDTH, px, direction)).toBe(expected);
  });

  it.each([
    [400, 'wider', 1000, 416],
    [490, 'wider', 1000, 500],
    [310, 'narrower', 1000, 300],
    [200, 'narrower', 400, 200],
    [200, 'wider', 400, 200],
  ] as const)(
    'a column of at most half at %j stepped %s in a context of %j is %j',
    (px, direction, contextWidth, expected) => {
      expect(stepStoredWidth(HALF, px, direction, contextWidth)).toBe(expected);
    }
  );
});

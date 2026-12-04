import { describe, expect, it } from 'vitest';
import { devRunRefusal } from './workspace-bins.mjs';

type Env = Record<string, string | undefined>;

const WINDOW = 'tmp-work';
const WINDOW_SERVER = 'yagura-tmp-work';
const DEFAULT_SERVER = 'yagura';
const OTHER = 'tmp-dev';
const BRIDGE = 'C:/yagura/yagura-mcp.exe';
const OWN_SIDE = process.platform === 'win32' ? 'windows' : 'unix';
const OTHER_SIDE = OWN_SIDE === 'windows' ? 'unix' : 'windows';

function refusal(env: Env): string | null {
  return (devRunRefusal as (env: Env) => string | null)(env);
}

describe('devRunRefusal', () => {
  it('refuses to start the window instance again and names it', () => {
    const reason = refusal({
      YAGURA_WINDOW_SERVER: WINDOW_SERVER,
      YAGURA_INSTANCE: WINDOW,
      YAGURA_MCP_BRIDGE: BRIDGE,
    });
    expect(typeof reason).toBe('string');
    expect(reason).toContain(WINDOW);
  });

  it('refuses a mark whose id is YAGURA_INSTANCE without judging the id', () => {
    for (const id of ['Tmp-Work', 'tmp-work-', 'a b']) {
      const reason = refusal({ YAGURA_WINDOW_SERVER: `yagura-${id}`, YAGURA_INSTANCE: id });
      expect(typeof reason).toBe('string');
      expect(reason).toContain(id);
    }
  });

  it('lets a named window start a differently named instance', () => {
    expect(
      refusal({
        YAGURA_WINDOW_SERVER: WINDOW_SERVER,
        YAGURA_INSTANCE: OTHER,
        YAGURA_MCP_BRIDGE: BRIDGE,
      })
    ).toBeNull();
  });

  it('lets a named window start the default instance', () => {
    expect(refusal({ YAGURA_WINDOW_SERVER: WINDOW_SERVER, YAGURA_MCP_BRIDGE: BRIDGE })).toBeNull();
    expect(
      refusal({
        YAGURA_WINDOW_SERVER: WINDOW_SERVER,
        YAGURA_INSTANCE: '',
        YAGURA_MCP_BRIDGE: BRIDGE,
      })
    ).toBeNull();
  });

  it('refuses the default instance inside a window the default instance marks', () => {
    expect(typeof refusal({ YAGURA_WINDOW_SERVER: DEFAULT_SERVER })).toBe('string');
    expect(
      typeof refusal({
        YAGURA_WINDOW_SERVER: DEFAULT_SERVER,
        YAGURA_INSTANCE: '',
        YAGURA_MCP_BRIDGE: BRIDGE,
      })
    ).toBe('string');
  });

  it('lets the default instance window start a named instance', () => {
    expect(
      refusal({
        YAGURA_WINDOW_SERVER: DEFAULT_SERVER,
        YAGURA_INSTANCE: OTHER,
        YAGURA_MCP_BRIDGE: BRIDGE,
      })
    ).toBeNull();
  });

  it('refuses the default instance inside a window that carries no instance mark', () => {
    expect(typeof refusal({ YAGURA_MCP_BRIDGE: BRIDGE })).toBe('string');
    expect(typeof refusal({ YAGURA_MCP_BRIDGE: BRIDGE, YAGURA_INSTANCE: '' })).toBe('string');
    expect(typeof refusal({ YAGURA_WINDOW_SERVER: '', YAGURA_MCP_BRIDGE: BRIDGE })).toBe('string');
  });

  it('does not judge a window without an instance mark that names an instance', () => {
    expect(refusal({ YAGURA_MCP_BRIDGE: BRIDGE, YAGURA_INSTANCE: OTHER })).toBeNull();
    expect(refusal({ YAGURA_MCP_BRIDGE: BRIDGE, YAGURA_INSTANCE: WINDOW })).toBeNull();
  });

  it('does not judge a window whose mark is no registration name or names another id', () => {
    for (const mark of [WINDOW, 'yagura-', 'yagura-Tmp-Work', 'yagura-tmp-work-']) {
      expect(refusal({ YAGURA_WINDOW_SERVER: mark, YAGURA_MCP_BRIDGE: BRIDGE })).toBeNull();
      expect(
        refusal({ YAGURA_WINDOW_SERVER: mark, YAGURA_INSTANCE: WINDOW, YAGURA_MCP_BRIDGE: BRIDGE })
      ).toBeNull();
    }
  });

  it("does not judge a window of the other side's daemon whatever its mark says", () => {
    for (const env of [
      { YAGURA_WINDOW_SERVER: WINDOW_SERVER, YAGURA_INSTANCE: WINDOW, YAGURA_MCP_BRIDGE: BRIDGE },
      { YAGURA_WINDOW_SERVER: DEFAULT_SERVER },
      { YAGURA_MCP_BRIDGE: BRIDGE },
    ]) {
      expect(refusal({ ...env, YAGURA_WINDOW_HOST: OTHER_SIDE })).toBeNull();
    }
  });

  it("refuses as before in a window of its own side's daemon or with the side mark empty", () => {
    for (const side of [OWN_SIDE, '']) {
      const reason = refusal({
        YAGURA_WINDOW_SERVER: WINDOW_SERVER,
        YAGURA_INSTANCE: WINDOW,
        YAGURA_MCP_BRIDGE: BRIDGE,
        YAGURA_WINDOW_HOST: side,
      });
      expect(typeof reason).toBe('string');
      expect(reason).toContain(WINDOW);
    }
  });

  it('does not judge a window whose side mark is neither side', () => {
    for (const side of ['linux', 'win32', 'other']) {
      expect(
        refusal({
          YAGURA_WINDOW_SERVER: WINDOW_SERVER,
          YAGURA_INSTANCE: WINDOW,
          YAGURA_MCP_BRIDGE: BRIDGE,
          YAGURA_WINDOW_HOST: side,
        })
      ).toBeNull();
    }
  });

  it('does not refuse outside a window', () => {
    expect(refusal({})).toBeNull();
    expect(refusal({ YAGURA_INSTANCE: OTHER })).toBeNull();
    expect(refusal({ YAGURA_WINDOW_SERVER: '', YAGURA_MCP_BRIDGE: '' })).toBeNull();
  });
});

import { describe, expect, it } from 'vitest';
import { devRunRefusal } from './workspace-bins.mjs';

type Env = Record<string, string | undefined>;

const WINDOW = 'tmp-work';
const OTHER = 'tmp-dev';
const BRIDGE = 'C:/yagura/yagura-mcp.exe';

function refusal(env: Env): string | null {
  return (devRunRefusal as (env: Env) => string | null)(env);
}

describe('devRunRefusal', () => {
  it('refuses to start the window instance again and names it', () => {
    const reason = refusal({
      YAGURA_WINDOW_INSTANCE: WINDOW,
      YAGURA_INSTANCE: WINDOW,
      YAGURA_MCP_BRIDGE: BRIDGE,
    });
    expect(typeof reason).toBe('string');
    expect(reason).toContain(WINDOW);
  });

  it('lets a named window start a differently named instance', () => {
    expect(
      refusal({ YAGURA_WINDOW_INSTANCE: WINDOW, YAGURA_INSTANCE: OTHER, YAGURA_MCP_BRIDGE: BRIDGE })
    ).toBeNull();
  });

  it('lets a named window start the default instance', () => {
    expect(refusal({ YAGURA_WINDOW_INSTANCE: WINDOW, YAGURA_MCP_BRIDGE: BRIDGE })).toBeNull();
    expect(
      refusal({ YAGURA_WINDOW_INSTANCE: WINDOW, YAGURA_INSTANCE: '', YAGURA_MCP_BRIDGE: BRIDGE })
    ).toBeNull();
  });

  it('refuses the default instance inside a window that carries no instance mark', () => {
    expect(typeof refusal({ YAGURA_MCP_BRIDGE: BRIDGE })).toBe('string');
    expect(typeof refusal({ YAGURA_MCP_BRIDGE: BRIDGE, YAGURA_INSTANCE: '' })).toBe('string');
    expect(typeof refusal({ YAGURA_WINDOW_INSTANCE: '', YAGURA_MCP_BRIDGE: BRIDGE })).toBe(
      'string'
    );
  });

  it('lets a window without an instance mark start a named instance', () => {
    expect(refusal({ YAGURA_MCP_BRIDGE: BRIDGE, YAGURA_INSTANCE: OTHER })).toBeNull();
  });

  it('does not refuse outside a window', () => {
    expect(refusal({})).toBeNull();
    expect(refusal({ YAGURA_INSTANCE: OTHER })).toBeNull();
    expect(refusal({ YAGURA_WINDOW_INSTANCE: '', YAGURA_MCP_BRIDGE: '' })).toBeNull();
  });
});

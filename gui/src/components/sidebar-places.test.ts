/**
 * The buttons of the sidebar that go somewhere say where the user is and what
 * waits there, with words as with icons.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import { banners, chat, nav, plans, sidebar } from '../ui-messages';
import SidebarPlaces from './SidebarPlaces.svelte';
import SidebarTools from './SidebarTools.svelte';

const noop = (): void => undefined;

interface DrawnButton {
  name: string | undefined;
  /** The words a user sees on it, its marks' included. */
  text: string;
  /** What assistive technology adds to the name. */
  hint: string | undefined;
  state: string[];
  /** The looks of its marks. */
  marks: string[];
}

function buttonsOf(body: string): Record<string, DrawnButton> {
  const drawn = Array.from(
    body.matchAll(/<button\b([^>]*)>([\s\S]*?)<\/button>/g),
    ([, attributes = '', content = '']): [string, DrawnButton] => [
      /data-place="([^"]*)"/.exec(attributes)?.[1] ?? '',
      {
        name: /aria-label="([^"]*)"/.exec(attributes)?.[1],
        text: content
          .replace(/<span[^>]* hidden[^>]*>[^<]*<\/span>/g, '')
          .replace(/<!--.*?-->|<[^>]*>/g, '')
          .replace(/\s+/g, ' ')
          .trim(),
        hint: /<span[^>]* hidden[^>]*>([^<]*)<\/span>/.exec(content)?.[1],
        state: Array.from(
          attributes.matchAll(/aria-(current|pressed|expanded)="([^"]*)"/g),
          ([, state, value]) => `${state}=${value}`
        ),
        marks: Array.from(
          content.matchAll(/data-look="(lamp|ink|pill)"/g),
          ([, look = '']) => look
        ),
      },
    ]
  );
  return Object.fromEntries(drawn);
}

function places(props: Record<string, unknown>): Record<string, DrawnButton> {
  return buttonsOf(
    render(SidebarPlaces, {
      props: {
        isIconOnly: false,
        hasUntoldUnknown: false,
        surface: 'windows',
        onWindowsSelect: noop,
        plansAttention: null,
        hasUnappliedPlans: false,
        onBoardToggle: noop,
        chatNeedsUser: false,
        isChatOpen: false,
        onChatToggle: noop,
        ...props,
      },
    }).body
  );
}

function tools(props: Record<string, unknown>): Record<string, DrawnButton> {
  return buttonsOf(
    render(SidebarTools, {
      props: {
        surface: 'windows',
        notificationsUnseen: 0,
        isNotificationsOpen: false,
        onNotificationsToggle: noop,
        onNotificationsButton: noop,
        hasUnsavedSettings: false,
        onSettingsToggle: noop,
        ...props,
      },
    }).body
  );
}

describe('SidebarPlaces', () => {
  it('shows words in the list and icons of the same names in the strip, unmarked while nothing waits', () => {
    for (const isIconOnly of [false, true]) {
      const drawn = places({ isIconOnly });
      expect(Object.keys(drawn)).toEqual(['windows', 'board', 'chat']);
      for (const [place, button] of Object.entries(drawn)) {
        const word = nav[place as 'windows' | 'board' | 'chat'];
        expect(button).toMatchObject({ name: word, text: isIconOnly ? '' : word, marks: [] });
      }
    }
  });

  it('tells one place as the current one, and Chat as open beside it', () => {
    const current = (props: Record<string, unknown>): Record<string, string[]> =>
      Object.fromEntries(
        Object.entries({ ...places(props), ...tools(props) }).map(([place, { state }]) => [
          place,
          state,
        ])
      );

    expect(current({ surface: 'windows' })).toMatchObject({
      windows: ['current=page'],
      board: [],
      chat: ['pressed=false'],
      settings: [],
    });
    // The map is another view of the windows.
    expect(current({ surface: 'map' })).toEqual(current({ surface: 'windows' }));
    expect(current({ surface: 'board', isChatOpen: true })).toMatchObject({
      windows: [],
      board: ['current=page'],
      chat: ['pressed=true'],
      settings: [],
    });
    expect(current({ surface: 'settings' })).toMatchObject({
      windows: [],
      board: [],
      settings: ['current=page'],
    });
  });

  it.each([false, true])(
    'says what waits on the Board and in Chat (icons only: %s)',
    (isIconOnly) => {
      const drawn = places({
        isIconOnly,
        plansAttention: { kind: 'pending', count: 3 },
        hasUnappliedPlans: true,
        chatNeedsUser: true,
      });

      expect(drawn.board).toMatchObject({
        name: nav.boardUnapplied,
        text: isIconOnly ? '3' : `${nav.board} 3`,
        hint: plans.plansAttentionBadge(true, 3),
        marks: ['pill', 'ink'],
      });
      expect(drawn.chat).toMatchObject({ hint: chat.needsYouBadge, marks: ['lamp'] });
    }
  );

  it('marks the windows only for an unknown status that nothing else tells', () => {
    expect(places({ isIconOnly: true, hasUntoldUnknown: true }).windows).toMatchObject({
      hint: sidebar.statusUnknown,
      marks: ['pill'],
    });
  });
});

describe('SidebarTools', () => {
  it('counts the notifications not seen yet and tells an unsaved change in Settings', () => {
    expect(tools({})).toMatchObject({
      notifications: { name: banners.notifications, state: ['expanded=false'], marks: [] },
      settings: { name: nav.settings, marks: [] },
    });
    expect(
      tools({ notificationsUnseen: 2, isNotificationsOpen: true, hasUnsavedSettings: true })
    ).toMatchObject({
      notifications: {
        name: banners.notificationsUnseen(2),
        text: '2',
        state: ['expanded=true'],
        marks: ['pill'],
      },
      settings: { name: nav.settingsUnsaved, marks: ['ink'] },
    });
  });
});

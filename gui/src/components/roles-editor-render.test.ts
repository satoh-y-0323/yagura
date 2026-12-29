/**
 * What Settings > Roles and New window draw when the role table is unread or
 * unreadable. Settings is the gate that keeps a table that was never read from
 * being saved over `roles.toml`, so it is measured on the rendered HTML.
 */
import { render } from 'svelte/server';
import { describe, it, expect } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { RoleInfo } from '../ipc/plan-boundary';
import { describeBoundaryNotice } from '../notices/boundary-notice';
import { emptySettingsDrafts } from '../settings/settings-drafts';
import { forms, plans } from '../ui-messages';

import AddWindowDialog from './AddWindowDialog.svelte';
import RolesEditor from './RolesEditor.svelte';

const noop = (): void => undefined;
const failure = describeBoundaryNotice({ operation: 'rolesList', detail: 'unreachable' });

const ROW: RoleInfo = {
  name: 'owner',
  displayName: sanitizeForDisplay('owner'),
  profile: 'claude-code',
  model: null,
  effort: null,
  prompt: { state: 'absent' },
};

function renderEditor(props: {
  isKnown: boolean;
  readFailure: typeof failure | null;
  roles: RoleInfo[];
}): string {
  return render(RolesEditor, {
    props: {
      ...props,
      defaultRole: null,
      onSave: noop,
      isSaving: false,
      profileOptions: [],
      knownProfiles: [],
      onReadRole: () => Promise.reject(new Error('not read in this test')),
      onReadFailure: noop,
      drafts: emptySettingsDrafts(),
      onPutDraft: noop,
      onDiscardDraft: noop,
      onShowHome: noop,
    },
  }).body;
}

describe('Settings > Roles on a table that was never read', () => {
  const html = renderEditor({ isKnown: false, readFailure: failure, roles: [] });

  it('shows the warning', () => {
    expect(html).toContain(String(failure));
  });

  it('draws no row, Add role, Default role or save', () => {
    expect(html).not.toContain(plans.addRoleButton);
    expect(html).not.toContain(plans.defaultRoleLabel);
    expect(html).not.toContain('roles-editor__rows');
    expect(html).not.toContain('<select');
    expect(html).not.toContain('<button');
  });

  it('draws nothing while the first read has not ended', () => {
    const waiting = renderEditor({ isKnown: false, readFailure: null, roles: [] });

    expect(waiting).not.toContain(plans.addRoleButton);
    expect(waiting).not.toContain('role="alert"');
  });
});

describe('Settings > Roles after one successful read', () => {
  it('keeps the rows and their editing and adds the warning after a failed read', () => {
    const html = renderEditor({ isKnown: true, readFailure: failure, roles: [ROW] });

    expect(html).toContain(String(failure));
    expect(html).toContain('roles-editor__rows');
    expect(html).toContain(plans.addRoleButton);
    expect(html).toContain(plans.defaultRoleLabel);
  });

  it('shows no warning when the last read succeeded', () => {
    const html = renderEditor({ isKnown: true, readFailure: null, roles: [ROW] });

    expect(html).not.toContain(String(failure));
    expect(html).toContain(plans.addRoleButton);
  });
});

describe('New window and an unreadable role table', () => {
  function renderDialog(props: Record<string, unknown>): string {
    return render(AddWindowDialog, {
      props: {
        isOpen: true,
        onCancel: noop,
        onCwdChange: noop,
        onBrowse: noop,
        onDetectionChange: noop,
        onLoadDetections: noop,
        onProfileChange: noop,
        onRoleChange: noop,
        onCommandChange: noop,
        onNameChange: noop,
        onSubmitAttempt: noop,
        onModelChange: noop,
        onEffortChange: noop,
        onSubmit: () => Promise.resolve(),
        ...props,
      },
    }).body;
  }

  it('shows the warning although there is no Role field to put it in', () => {
    const html = renderDialog({ roleWarning: failure, roleOptions: [] });

    expect(html).toContain(String(failure));
    expect(html).not.toContain(`>${forms.roleLabel}<`);
  });

  it('shows the Role field and no warning when roles are offered', () => {
    const html = renderDialog({
      roleWarning: null,
      roleOptions: [{ name: 'owner', label: 'owner', unavailableReason: null }],
    });

    expect(html).toContain(`>${forms.roleLabel}<`);
    expect(html).not.toContain(String(failure));
  });
});

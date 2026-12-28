/**
 * Unapplied assignment edits held outside the plans page: kept per plan and
 * task, ended by Discard, a successful Clear, a successful apply of the same
 * value, or a read that shows the same value, pruned when the plan or the
 * task is gone, and read by the approval gate and the unapplied marks through
 * one predicate.
 */
import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { PlanInfo, PlanTaskInfo, TaskAssignment } from '../ipc/plan-boundary';
import { unappliedTaskIds, type EditorFields } from './plan-board-model';
import {
  discardPlanDraft,
  draftsWithoutTask,
  emptyPlanDrafts,
  isUnappliedDraft,
  planDraftsOf,
  plansToSettle,
  plansWithUnapplied,
  prunePlanDrafts,
  putPlanDraft,
  settlePlanDraft,
  settleReadPlan,
  type PlanDrafts,
} from './plan-drafts';

const SHOWN: TaskAssignment = { profile: 'claude', model: 'opus', effort: 'high' };
const SHOWN_FIELDS: EditorFields = { profile: 'claude', model: 'opus', effort: 'high' };
const CODEX: EditorFields = { profile: 'codex', model: '', effort: 'medium' };
const GROK: EditorFields = { profile: 'grok', model: '', effort: '' };

function task(taskId: string, assignment: TaskAssignment | null = SHOWN): PlanTaskInfo {
  return {
    task_id: taskId,
    title: sanitizeForDisplay(`Task ${taskId}`),
    role: null,
    depends_on: [],
    writes: [],
    wave: 0,
    parent: null,
    user: null,
    resolved:
      assignment === null
        ? { source: 'unassigned', assignment: null }
        : { source: 'parent', assignment },
    window_id: null,
    window_opened: false,
    report: null,
    review_mark: null,
    has_instruction: false,
    instruction: null,
    instruction_attachment_id: null,
  };
}

function plan(planId: string, tasks: PlanTaskInfo[]): PlanInfo {
  return {
    plan_id: planId,
    title: sanitizeForDisplay(`Plan ${planId}`),
    cwd: 'C:\\work\\repo',
    owner_window: null,
    waves: [tasks.map((entry) => entry.task_id)],
    tasks,
    roles_warning: null,
    review: 'pending',
    version: 0,
  };
}

const ALPHA = task('alpha');
const BETA = task('beta');

function planIds(drafts: PlanDrafts): string[] {
  return [...plansWithUnapplied(drafts)].sort();
}

describe('drafts are kept per plan and task', () => {
  it('keeps the same task id of two plans apart, and ending one leaves the other', () => {
    let drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);
    drafts = putPlanDraft(drafts, 'plan-b', ALPHA, GROK);

    expect(planDraftsOf(drafts, 'plan-a')).toEqual({ alpha: CODEX });
    expect(planDraftsOf(drafts, 'plan-b')).toEqual({ alpha: GROK });

    drafts = discardPlanDraft(drafts, 'plan-a', 'alpha');

    expect(planDraftsOf(drafts, 'plan-a')).toEqual({});
    expect(planDraftsOf(drafts, 'plan-b')).toEqual({ alpha: GROK });
  });

  it('keeps an edit until it is discarded or its Clear succeeds, and ends only that task', () => {
    let drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);
    drafts = putPlanDraft(drafts, 'plan-a', BETA, GROK);

    const afterDiscard = discardPlanDraft(drafts, 'plan-a', 'alpha');
    expect(planDraftsOf(afterDiscard, 'plan-a')).toEqual({ beta: GROK });

    const afterClear = discardPlanDraft(drafts, 'plan-a', 'beta');
    expect(planDraftsOf(afterClear, 'plan-a')).toEqual({ alpha: CODEX });
  });

  it('keeps no draft for an edit equal to what the task shows', () => {
    expect(planIds(putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, SHOWN_FIELDS))).toEqual([]);

    const typedBack = putPlanDraft(
      putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX),
      'plan-a',
      ALPHA,
      SHOWN_FIELDS
    );
    expect(planDraftsOf(typedBack, 'plan-a')).toEqual({});
    expect(planIds(typedBack)).toEqual([]);
  });
});

describe('a successful apply ends the draft it sent', () => {
  it('ends the draft when it still holds the value sent', () => {
    const drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);

    expect(planDraftsOf(settlePlanDraft(drafts, 'plan-a', 'alpha', CODEX), 'plan-a')).toEqual({});
  });

  it('keeps an edit made after the value was sent', () => {
    let drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);
    drafts = putPlanDraft(drafts, 'plan-a', ALPHA, GROK);

    expect(planDraftsOf(settlePlanDraft(drafts, 'plan-a', 'alpha', CODEX), 'plan-a')).toEqual({
      alpha: GROK,
    });
  });
});

describe('drafts of what is gone are pruned', () => {
  it('drops the drafts of a plan the plan list no longer holds, even one never read', () => {
    let drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);
    drafts = putPlanDraft(drafts, 'plan-b', ALPHA, GROK);

    const pruned = prunePlanDrafts(drafts, new Set(['plan-a']));

    expect(planDraftsOf(pruned, 'plan-a')).toEqual({ alpha: CODEX });
    expect(planDraftsOf(pruned, 'plan-b')).toEqual({});
  });

  it('drops the draft of a task the read plan no longer has, and leaves plans not read', () => {
    let drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);
    drafts = putPlanDraft(drafts, 'plan-a', BETA, GROK);
    drafts = putPlanDraft(drafts, 'plan-b', BETA, GROK);

    const settled = settleReadPlan(drafts, plan('plan-a', [task('alpha')]));

    expect(planDraftsOf(settled, 'plan-a')).toEqual({ alpha: CODEX });
    expect(planDraftsOf(settled, 'plan-b')).toEqual({ beta: GROK });
  });
});

describe('the drafts that end because their task is gone', () => {
  it('are of the read plan only, and not those of the tasks it still has', () => {
    const drafts = putPlanDraft(
      putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX),
      'plan-a',
      BETA,
      CODEX
    );
    const read = plan('plan-a', [ALPHA]);

    expect(draftsWithoutTask(drafts, read)).toEqual(['beta']);
    expect(draftsWithoutTask(drafts, plan('plan-b', [ALPHA]))).toEqual([]);
  });
});

describe('a read that shows the drafted value ends the draft', () => {
  it('ends the draft, so the approval gate and the unapplied mark empty together', () => {
    let drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);
    drafts = putPlanDraft(drafts, 'plan-a', BETA, GROK);
    const read = plan('plan-a', [
      task('alpha', { profile: 'codex', model: null, effort: 'medium' }),
      task('beta'),
    ]);

    const once = settleReadPlan(drafts, read);
    expect(unappliedTaskIds(read, planDraftsOf(once, 'plan-a'))).toEqual(['beta']);
    expect(planIds(once)).toEqual(['plan-a']);

    const readAgain = plan('plan-a', [
      task('alpha', { profile: 'codex', model: null, effort: 'medium' }),
      task('beta', { profile: 'grok', model: null, effort: null }),
    ]);
    const twice = settleReadPlan(once, readAgain);
    expect(unappliedTaskIds(readAgain, planDraftsOf(twice, 'plan-a'))).toEqual([]);
    expect(planIds(twice)).toEqual([]);
  });
});

describe('one predicate decides what is unapplied', () => {
  const unassigned = task('alpha', null);
  const optionsUnset = task('alpha', { profile: 'codex', model: null, effort: null });

  it.each<[string, PlanTaskInfo, EditorFields]>([
    ['the shown assignment', ALPHA, SHOWN_FIELDS],
    ['another profile', ALPHA, { ...SHOWN_FIELDS, profile: 'codex' }],
    ['another model', ALPHA, { ...SHOWN_FIELDS, model: 'sonnet' }],
    ['another effort', ALPHA, { ...SHOWN_FIELDS, effort: 'low' }],
    ['blank fields on an unassigned task', unassigned, { profile: '', model: '', effort: '' }],
    ['a profile on an unassigned task', unassigned, { profile: 'claude', model: '', effort: '' }],
    ['blank options where none is set', optionsUnset, { profile: 'codex', model: '', effort: '' }],
  ])('the gate, the mark and the predicate agree for %s', (_case, shownTask, fields) => {
    const unapplied = isUnappliedDraft(shownTask, fields);
    const read = plan('plan-a', [shownTask]);
    const drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', shownTask, fields);

    expect(unappliedTaskIds(read, { alpha: fields }).length > 0).toBe(unapplied);
    expect(unappliedTaskIds(read, planDraftsOf(drafts, 'plan-a')).length > 0).toBe(unapplied);
    expect(plansWithUnapplied(drafts).has('plan-a')).toBe(unapplied);
  });
});

describe('the plans with unapplied edits', () => {
  it('lists only the plans that hold an unapplied edit', () => {
    let drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);
    drafts = putPlanDraft(drafts, 'plan-b', ALPHA, GROK);
    drafts = putPlanDraft(drafts, 'plan-c', BETA, CODEX);
    drafts = discardPlanDraft(drafts, 'plan-b', 'alpha');

    expect(planIds(drafts)).toEqual(['plan-a', 'plan-c']);
    expect(planIds(emptyPlanDrafts())).toEqual([]);
  });
});

describe('the plans to read so that their drafts meet the current value', () => {
  let drafts = putPlanDraft(emptyPlanDrafts(), 'plan-a', ALPHA, CODEX);
  drafts = putPlanDraft(drafts, 'plan-b', BETA, GROK);

  it.each<[string, Parameters<typeof plansToSettle>[0], string[]]>([
    ['a change of a plan holding drafts', { kind: 'plan-changed', planId: 'plan-a' }, ['plan-a']],
    ['a change of a plan holding none', { kind: 'plan-changed', planId: 'plan-c' }, []],
    ['a saved role table', { kind: 'roles-saved' }, ['plan-a', 'plan-b']],
    ['a registration that may have missed pushes', { kind: 'resubscribed' }, ['plan-a', 'plan-b']],
    ['a change of the window list', { kind: 'window-list-changed' }, []],
  ])('reads, after %s, the listed plans in draft order', (_case, event, expected) => {
    expect(plansToSettle(event, drafts)).toEqual(expected);
  });
});

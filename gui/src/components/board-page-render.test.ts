/** What the Board draws of a plan, as rendered HTML: names, never ids, and a light only on what waits. */
import { render } from 'svelte/server';
import type { ComponentProps } from 'svelte';
import { describe, expect, it } from 'vitest';

import { sanitizeForDisplay } from '../display/untrusted-text';
import type { PlanInfo } from '../ipc/plan-boundary';
import { listed, plan, planSummary, task } from '../test-utils/plans';
import { plans } from '../ui-messages';

import BoardPage from './BoardPage.svelte';

const nothing = (): void => undefined;
const NOW_MS = 60 * 60_000;

function draw(shown: PlanInfo, props: Partial<ComponentProps<typeof BoardPage>> = {}): string {
  const { body } = render(BoardPage, {
    props: {
      onClose: nothing,
      plansAttention: null,
      planList: [
        planSummary(shown.plan_id, {
          title: shown.title,
          review: shown.review,
          task_count: shown.tasks.length,
        }),
      ],
      selectedPlanId: shown.plan_id,
      plan: shown,
      knownPlans: new Map(),
      windows: [],
      nowMs: NOW_MS,
      drafts: {},
      unappliedPlanIds: new Set<string>(),
      ownerAssignmentFailure: null,
      onSelectPlan: nothing,
      onDeletePlan: nothing,
      onPutDraft: nothing,
      onDiscardDraft: nothing,
      onSetTaskAssignment: nothing,
      onClearTaskAssignment: nothing,
      onSetPlanOwner: nothing,
      onApprovePlan: nothing,
      onGoToWindow: nothing,
      profileOptions: [],
      onReadAttachment: () => Promise.reject(new Error('nothing is read on the server')),
      onCopyText: () => Promise.resolve(),
      ...props,
    },
  });
  return body;
}

function wordsOf(html: string): string {
  return html
    .replace(/<!--.*?-->|<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

/** The cards drawn, by the id of their task. */
function cardsOf(html: string): Map<string, { attributes: string; words: string }> {
  return new Map(
    [
      ...html.matchAll(/<li class="task-card[^"]*" data-task-card="([^"]*)"([^>]*)>(.*?)<\/li>/gs),
    ].map(([, id = '', attributes = '', inner = '']) => [id, { attributes, words: wordsOf(inner) }])
  );
}

describe('the Board page', () => {
  it('lights only the tasks whose window waits for the user, the longer the brighter', () => {
    const ids = ['w-long', 'w-short', 'w-works', 'w-gone'];
    const html = draw(
      plan({ waves: [ids], tasks: ids.map((id) => task(id, 0, { window_id: id })) }),
      {
        windows: [
          { ...listed('w-long', 'one', 'waiting_input'), statusAtMs: NOW_MS - 20 * 60_000 },
          { ...listed('w-short', 'two', 'waiting_input'), statusAtMs: NOW_MS - 60_000 },
          listed('w-works', 'three', 'running'),
        ],
      }
    );
    const lampOf = (id: string): string | undefined =>
      /data-lamp="([^"]*)"/.exec(cardsOf(html).get(id)?.attributes ?? '')?.[1];

    expect(ids.map(lampOf)).toEqual(['strong', 'outline', undefined, undefined]);
    expect(cardsOf(html).get('w-gone')?.words).toContain(plans.taskWindowClosed);
    expect(wordsOf(html)).toContain(plans.progress(0, 4, 4, 2));
  });

  it('draws every task of a large plan by name and never writes an id', () => {
    const ids = Array.from({ length: 30 }, (_, index) => `opaque-${index}`);
    const tasks = ids.map((id, index) =>
      task(id, index, {
        title: sanitizeForDisplay(`Step ${index + 1}`),
        depends_on: ids.slice(0, index),
      })
    );
    const html = draw(plan({ waves: ids.map((id) => [id]), tasks }));

    expect(cardsOf(html).size).toBe(30);
    expect(cardsOf(html).get('opaque-2')?.words).toContain('Starts after “Step 1” and 1 more');
    expect(wordsOf(html)).not.toContain('opaque-');
  });

  it('holds the approval while an edit is not applied, and says so once the plan is approved', () => {
    const waiting = plan({ review: 'pending' });
    const approveButton = (html: string): string | undefined =>
      /<button[^>]*data-focus-part="approve"[^>]*>/.exec(html)?.[0];

    expect(approveButton(draw(waiting))).not.toContain('aria-disabled');
    const held = draw(waiting, { drafts: { alpha: { profile: 'codex', model: '', effort: '' } } });
    expect(approveButton(held)).toContain('aria-disabled="true"');
    expect(wordsOf(held)).toContain(plans.approvePlanBlockedHint);

    const approved = draw(plan({ review: 'approved' }));
    expect(approveButton(approved)).toBeUndefined();
    expect(wordsOf(approved)).toContain(plans.planApproved);
  });

  it('offers the oldest other plan to approve, and none when only this one waits', () => {
    const shown = plan({ review: 'pending' });
    const own = planSummary(shown.plan_id, { review: 'pending' });

    expect(wordsOf(draw(shown))).not.toContain(plans.otherPending(1));
    expect(
      wordsOf(draw(shown, { planList: [planSummary('plan-b', { review: 'pending' }), own] }))
    ).toContain(plans.otherPending(1));
  });

  it('names its owner, and warns when no open window owns it', () => {
    const owned = wordsOf(draw(plan(), { windows: [listed('w-owner', 'planner', 'idle')] }));

    expect(owned).toContain(plans.ownerLine(sanitizeForDisplay('planner')));
    expect(owned).not.toContain(plans.noOwnerBanner);
    expect(wordsOf(draw(plan()))).toContain(plans.noOwnerBanner);
  });
});

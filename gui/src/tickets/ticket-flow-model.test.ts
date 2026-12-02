/**
 * The ticket flow's display and reading rules, measured as pure functions:
 * how a ticket, its plans and their windows lay out as stages, whose turn it
 * is, which badge a card or an owner's window header carries, and which reads
 * a push or a finished read calls for.
 *
 * The module is loaded inside each test so a name that does not exist fails
 * that test alone.
 */
import { describe, expect, it } from 'vitest';

import { formatTicketText, sanitizeForDisplay } from '../display/untrusted-text';
import { CommandFailureError } from '../ipc/session-boundary';
import type { DetectedStatusView, TaskReportMark } from '../ipc/session-boundary';
import type {
  PlanInfo,
  PlanReview,
  PlanSummary,
  PlanTaskInfo,
  TaskReport,
  TicketRef,
} from '../ipc/plan-boundary';
import type { Ticket } from '../ipc/ticket-boundary';
import type { FlowPlanRead } from './ticket-flow-model';

function flowModel() {
  return import('./ticket-flow-model');
}

interface FixtureWindow {
  windowId: string;
  displayName: ReturnType<typeof sanitizeForDisplay>;
  detected: DetectedStatusView;
  taskReport?: TaskReportMark;
}

function win(
  windowId: string,
  detected: DetectedStatusView,
  taskReport?: TaskReportMark
): FixtureWindow {
  const base = { windowId, displayName: sanitizeForDisplay(windowId), detected };
  return taskReport === undefined ? base : { ...base, taskReport };
}

const IDLE: DetectedStatusView = { status: 'idle' };
const RUNNING: DetectedStatusView = { status: 'running' };
const APPROVAL: DetectedStatusView = { status: 'waiting_approval' };
const INPUT: DetectedStatusView = { status: 'waiting_input' };
const UNKNOWN: DetectedStatusView = { status: 'unknown', reason: null };

function report(outcome: 'succeeded' | 'failed'): TaskReport {
  return { outcome, summary: sanitizeForDisplay(outcome), path: null, reported_at: 0 };
}

function task(taskId: string, overrides: Partial<PlanTaskInfo> = {}): PlanTaskInfo {
  return {
    task_id: taskId,
    title: sanitizeForDisplay(`Task ${taskId}`),
    role: null,
    depends_on: [],
    writes: [],
    wave: 0,
    parent: null,
    user: null,
    resolved: { source: 'unassigned', assignment: null },
    window_id: null,
    report: null,
    review_mark: null,
    has_instruction: false,
    ...overrides,
  };
}

function plan(planId: string, overrides: Partial<PlanInfo> = {}): PlanInfo {
  return {
    plan_id: planId,
    title: sanitizeForDisplay(`Plan ${planId}`),
    cwd: 'C:\\work\\repo',
    owner_window: null,
    waves: [],
    tasks: [],
    roles_warning: null,
    review: null,
    version: 0,
    ticket: 12,
    ...overrides,
  };
}

function ticket(planIds: string[], overrides: Partial<Ticket> = {}): Ticket {
  return {
    number: 12,
    title: sanitizeForDisplay('Fix the ledger'),
    body: formatTicketText('body'),
    state: 'in-progress',
    displayState: sanitizeForDisplay('In progress'),
    milestone: null,
    displayMilestone: null,
    fields: [],
    results: [],
    plans: planIds.map((planId) => ({ planId, displayPlanId: sanitizeForDisplay(planId) })),
    created_at: 0,
    updated_at: 0,
    ...overrides,
  };
}

function plans(...entries: PlanInfo[]): ReadonlyMap<string, PlanInfo | 'unreadable'> {
  return new Map(entries.map((entry) => [entry.plan_id, entry]));
}

function summary(
  planId: string,
  ref: TicketRef | null,
  options: { owner?: string | null; review?: PlanReview | null } = {}
): PlanSummary {
  return {
    plan_id: planId,
    title: sanitizeForDisplay(`Plan ${planId}`),
    owner_window: options.owner ?? null,
    task_count: 0,
    review: options.review ?? null,
    unseen_changes: false,
    ticket_ref: ref,
  };
}

describe('buildTicketFlow stages', () => {
  it('lays out Ticket, Plans, Work, Results in that order with the ticket content', async () => {
    const { buildTicketFlow } = await flowModel();
    const flow = buildTicketFlow(
      ticket(['p1'], { milestone: 'm1', displayMilestone: sanitizeForDisplay('M1') }),
      plans(plan('p1', { tasks: [task('t1')] })),
      [],
      false
    );

    expect(flow.stages.map((stage) => stage.kind)).toEqual(['ticket', 'plans', 'work', 'results']);
    const head = flow.stages[0];
    expect(head).toMatchObject({
      kind: 'ticket',
      number: 12,
      title: 'Fix the ledger',
      displayState: 'In progress',
      displayMilestone: 'M1',
    });
  });

  it('lists the results oldest first, as the ticket carries them', async () => {
    const { buildTicketFlow } = await flowModel();
    const results = [1, 2, 3].map((seq) => ({ seq, at: seq, text: formatTicketText(`r${seq}`) }));

    const flow = buildTicketFlow(ticket([], { results }), plans(), [], false);

    const stage = flow.stages.find((entry) => entry.kind === 'results');
    expect(stage).toMatchObject({ kind: 'results' });
    expect((stage as unknown as { results: { seq: number }[] }).results.map((r) => r.seq)).toEqual([
      1, 2, 3,
    ]);
  });

  it('gives one Plans row per plan the ticket names, marks an unreadable one, and omits one that is gone or not read yet', async () => {
    const { buildTicketFlow } = await flowModel();
    const read = new Map<string, FlowPlanRead>([
      ['ok', plan('ok')],
      ['broken', 'unreadable'],
      ['gone', 'gone'],
    ]);

    const flow = buildTicketFlow(ticket(['ok', 'broken', 'gone', 'reading']), read, [], false);

    const stage = flow.stages.find((entry) => entry.kind === 'plans');
    const rows = (stage as unknown as { rows: { kind: string; planId: string }[] }).rows;
    expect(rows.map((row) => [row.kind, row.planId])).toEqual([
      ['plan', 'ok'],
      ['unreadable', 'broken'],
    ]);
  });

  it('marks the Plans stage empty when the ticket has no plan yet', async () => {
    const { buildTicketFlow } = await flowModel();

    const empty = buildTicketFlow(ticket([]), plans(), [], false).stages.find(
      (s) => s.kind === 'plans'
    );
    const filled = buildTicketFlow(ticket(['p1']), plans(plan('p1')), [], false).stages.find(
      (s) => s.kind === 'plans'
    );

    expect(empty).toMatchObject({ empty: true });
    expect(filled).toMatchObject({ empty: false });
  });

  it('counts tasks and the succeeded and failed reports of each plan', async () => {
    const { buildTicketFlow } = await flowModel();
    const detail = plan('p1', {
      tasks: [
        task('a', { report: report('succeeded') }),
        task('b', { report: report('succeeded') }),
        task('c', { report: report('failed') }),
        task('d'),
      ],
    });

    const flow = buildTicketFlow(ticket(['p1']), plans(detail), [], false);

    const stage = flow.stages.find((entry) => entry.kind === 'plans');
    const rows = (stage as unknown as { rows: { progress: unknown }[] }).rows;
    expect(rows[0]?.progress).toEqual({ tasks: 4, succeeded: 2, failed: 1 });
  });

  it('puts each task of a readable plan in Work and none from an unreadable plan', async () => {
    const { buildTicketFlow } = await flowModel();
    const read = new Map<string, PlanInfo | 'unreadable'>([
      ['p1', plan('p1', { tasks: [task('a'), task('b')] })],
      ['p2', 'unreadable'],
    ]);

    const flow = buildTicketFlow(ticket(['p1', 'p2']), read, [], false);

    const stage = flow.stages.find((entry) => entry.kind === 'work');
    const rows = (stage as unknown as { rows: { planId: string; taskId: string }[] }).rows;
    expect(rows.map((row) => `${row.planId}/${row.taskId}`)).toEqual(['p1/a', 'p1/b']);
    expect(flow.planReads).toBe('unreadable');
  });
});

describe('buildTicketFlow next for you', () => {
  it('names a plan waiting for approval before a window that needs the user', async () => {
    const { buildTicketFlow } = await flowModel();
    // The later pending plan goes into the map first: the ticket's order picks, not the map's.
    const read = plans(
      plan('later-pending-plan', { review: 'pending' }),
      plan('idle-plan', { owner_window: 'w-owner' }),
      plan('pending-plan', { review: 'pending' })
    );

    const flow = buildTicketFlow(
      ticket(['idle-plan', 'pending-plan', 'later-pending-plan']),
      read,
      [win('w-owner', APPROVAL)],
      false
    );

    expect(flow.nextForYou).toEqual({ kind: 'plan', planId: 'pending-plan' });
    expect(flow.noTurn).toBeNull();
  });

  it('names a task window that needs the user when no plan is pending', async () => {
    const { buildTicketFlow } = await flowModel();
    const read = plans(
      plan('p1', { owner_window: 'w-owner', tasks: [task('a', { window_id: 'w-task' })] })
    );

    const flow = buildTicketFlow(
      ticket(['p1']),
      read,
      [win('w-owner', APPROVAL), win('w-task', APPROVAL)],
      false
    );

    expect(flow.nextForYou).toEqual({ kind: 'window', windowId: 'w-task' });
  });

  it('names the owner window when it needs the user', async () => {
    const { buildTicketFlow } = await flowModel();
    const read = plans(
      plan('p1', { owner_window: 'w-owner', tasks: [task('a')] }),
      plan('p2', { tasks: [task('b', { window_id: 'w-later-task' })] })
    );

    const flow = buildTicketFlow(
      ticket(['p1', 'p2']),
      read,
      [win('w-later-task', APPROVAL), win('w-owner', APPROVAL)],
      false
    );

    expect(flow.nextForYou).toEqual({ kind: 'window', windowId: 'w-owner' });
  });

  it('is empty when nothing needs the user, including a window that is only running or gone', async () => {
    const { buildTicketFlow } = await flowModel();
    const read = plans(
      plan('p1', { owner_window: 'w-owner', tasks: [task('a', { window_id: 'w-gone' })] })
    );

    const flow = buildTicketFlow(ticket(['p1']), read, [win('w-owner', RUNNING)], false);

    expect(flow.nextForYou).toBeNull();
    expect(flow.unknownWindows).toEqual([]);
    expect(flow.noTurn).toBe('nothing');
  });

  it('does not count an unknown window as the user turn and lists it instead', async () => {
    const { buildTicketFlow } = await flowModel();
    const read = plans(
      plan('p1', { owner_window: 'w-owner', tasks: [task('a', { window_id: 'w-task' })] })
    );

    const flow = buildTicketFlow(
      ticket(['p1']),
      read,
      [win('w-owner', IDLE), win('w-task', UNKNOWN)],
      false
    );

    expect(flow.nextForYou).toBeNull();
    expect(flow.unknownWindows).toEqual(['w-task']);
    expect(flow.noTurn).toBeNull();
  });

  it('does not count a window waiting for input behind a standing task report', async () => {
    const { buildTicketFlow } = await flowModel();
    const read = plans(plan('p1', { owner_window: 'w-owner' }));

    const flow = buildTicketFlow(
      ticket(['p1']),
      read,
      [win('w-owner', INPUT, { seq: 1, state: 'standing' })],
      false
    );

    expect(flow.nextForYou).toBeNull();
  });

  // A plan not read yet may be pending, so only a fully read ticket may say nothing waits.
  it.each<[string, string[], [string, FlowPlanRead][], FixtureWindow[], string, string, string[]]>([
    ['its plan is not read yet', ['pending'], [], [], 'reading', 'reading', []],
    [
      'its plan could not be read',
      ['pending'],
      [['pending', 'unreadable']],
      [],
      'unreadable',
      'unreadable',
      [],
    ],
    ['its plan is gone', ['pending'], [['pending', 'gone']], [], 'nothing', 'read', []],
    [
      'one plan is not read yet and another could not be read',
      ['pending', 'p2'],
      [['p2', 'unreadable']],
      [],
      'reading',
      'reading',
      [],
    ],
    [
      'one plan is not read yet and a read plan has an unknown window',
      ['pending', 'p2'],
      [['p2', plan('p2', { owner_window: 'w-unknown' })]],
      [win('w-unknown', UNKNOWN)],
      'reading',
      'reading',
      ['w-unknown'],
    ],
  ])(
    'says nothing needs the user only once every plan is read: %s',
    async (_label, planIds, reads, windows, noTurn, planReads, unknownWindows) => {
      const { buildTicketFlow } = await flowModel();

      const flow = buildTicketFlow(ticket(planIds), new Map(reads), windows, false);

      expect(flow.nextForYou).toBeNull();
      expect(flow.noTurn).toBe(noTurn);
      expect(flow.planReads).toBe(planReads);
      expect(flow.unknownWindows).toEqual(unknownWindows);
    }
  );

  // Read again, the ticket may name plans the held copy does not, so it is read like a plan not read yet.
  it.each<[string, string[], [string, FlowPlanRead][], boolean, string, string, boolean]>([
    ['it names no plan and is not being read', [], [], false, 'nothing', 'read', true],
    ['it names no plan and is being read again', [], [], true, 'reading', 'reading', false],
    [
      'its only plan is read with nothing waiting and it is being read again',
      ['p1'],
      [['p1', plan('p1')]],
      true,
      'reading',
      'reading',
      false,
    ],
  ])(
    'says nothing needs the user only once the ticket itself is read: %s',
    async (_label, planIds, reads, ticketReading, noTurn, planReads, plansEmpty) => {
      const { buildTicketFlow } = await flowModel();

      const flow = buildTicketFlow(ticket(planIds), new Map(reads), [], ticketReading);

      expect(flow.nextForYou).toBeNull();
      expect(flow.noTurn).toBe(noTurn);
      expect(flow.planReads).toBe(planReads);
      expect(flow.stages.find((stage) => stage.kind === 'plans')).toMatchObject({
        empty: plansEmpty,
      });
    }
  );
});

describe('ticketNeedsYou', () => {
  const REF: TicketRef = { workspace_id: 1, number: 12 };

  it('is true for a pending plan of the ticket', async () => {
    const { ticketNeedsYou } = await flowModel();
    expect(ticketNeedsYou(REF, [summary('p', REF, { review: 'pending' })], [])).toBe(true);
  });

  it('is true when the owner window of a plan of the ticket needs the user', async () => {
    const { ticketNeedsYou } = await flowModel();
    expect(ticketNeedsYou(REF, [summary('p', REF, { owner: 'w' })], [win('w', APPROVAL)])).toBe(
      true
    );
  });

  it('is false when the ticket plans are neither pending nor owned by a window that needs the user', async () => {
    const { ticketNeedsYou } = await flowModel();
    expect(
      ticketNeedsYou(
        REF,
        [summary('p', REF, { owner: 'w', review: 'approved' })],
        [win('w', RUNNING)]
      )
    ).toBe(false);
  });

  it('ignores a plan of the same number in another workspace', async () => {
    const { ticketNeedsYou } = await flowModel();
    const other: TicketRef = { workspace_id: 2, number: 12 };
    expect(ticketNeedsYou(REF, [summary('p', other, { review: 'pending' })], [])).toBe(false);
    expect(ticketNeedsYou(REF, [summary('p', other, { owner: 'w' })], [win('w', APPROVAL)])).toBe(
      false
    );
  });

  it('ignores a plan of another ticket in the same workspace and a plan with no ticket', async () => {
    const { ticketNeedsYou } = await flowModel();
    const elsewhere: TicketRef = { workspace_id: 1, number: 13 };
    expect(
      ticketNeedsYou(
        REF,
        [summary('a', elsewhere, { review: 'pending' }), summary('b', null, { review: 'pending' })],
        []
      )
    ).toBe(false);
  });

  it('does not count a window waiting for input behind a standing task report', async () => {
    const { ticketNeedsYou } = await flowModel();
    expect(
      ticketNeedsYou(
        REF,
        [summary('p', REF, { owner: 'w' })],
        [win('w', INPUT, { seq: 3, state: 'standing' })]
      )
    ).toBe(false);
    expect(
      ticketNeedsYou(
        REF,
        [summary('p', REF, { owner: 'w' })],
        [win('w', INPUT, { seq: 3, state: 'no_reader' })]
      )
    ).toBe(true);
  });

  it('does not count an unknown owner window', async () => {
    const { ticketNeedsYou } = await flowModel();
    expect(ticketNeedsYou(REF, [summary('p', REF, { owner: 'w' })], [win('w', UNKNOWN)])).toBe(
      false
    );
  });
});

describe('ownerTicketChip', () => {
  const ws1 = (number: number): TicketRef => ({ workspace_id: 1, number });

  it('is absent when the window owns no plan made from a ticket', async () => {
    const { ownerTicketChip } = await flowModel();
    expect(
      ownerTicketChip('w', [
        summary('a', null, { owner: 'w' }),
        summary('b', ws1(3), { owner: 'other' }),
      ])
    ).toBeNull();
  });

  it('names the ticket of the only plan with no extra count', async () => {
    const { ownerTicketChip } = await flowModel();
    const chip = ownerTicketChip('w', [summary('a', ws1(3), { owner: 'w' })]);
    expect(chip).toMatchObject({ ref: ws1(3), planId: 'a', others: 0 });
  });

  it('prefers a pending plan over a ticket with a larger number', async () => {
    const { ownerTicketChip } = await flowModel();
    const chip = ownerTicketChip('w', [
      summary('big', ws1(9), { owner: 'w' }),
      summary('pending', ws1(2), { owner: 'w', review: 'pending' }),
    ]);
    expect(chip).toMatchObject({ ref: ws1(2), planId: 'pending', others: 1 });
  });

  it('takes the larger ticket number when none is pending', async () => {
    const { ownerTicketChip } = await flowModel();
    const chip = ownerTicketChip('w', [
      summary('small', ws1(2), { owner: 'w' }),
      summary('big', ws1(9), { owner: 'w' }),
    ]);
    expect(chip).toMatchObject({ ref: ws1(9), planId: 'big', others: 1 });
  });

  it('counts other tickets once each, in any workspace, and not the shown ticket again', async () => {
    const { ownerTicketChip } = await flowModel();
    const chip = ownerTicketChip('w', [
      summary('a', ws1(9), { owner: 'w' }),
      summary('a2', ws1(9), { owner: 'w' }),
      summary('b', ws1(4), { owner: 'w' }),
      summary('c', { workspace_id: 2, number: 4 }, { owner: 'w' }),
    ]);
    expect(chip).toMatchObject({ ref: ws1(9), others: 2 });
  });
});

describe('flowReloadFor', () => {
  const OPEN = { workspace_id: 1, number: 12 };
  const NOTHING = { readTicket: false, readPlans: [], dropPlans: [] };
  const gone = (ids: readonly string[]): ReadonlyMap<string, FlowPlanRead> =>
    new Map(ids.map((id): [string, FlowPlanRead] => [id, 'gone']));

  it('reads nothing when no flow is open, for every kind of event', async () => {
    const { flowReloadFor } = await flowModel();
    const held = gone(['p1']);
    expect(flowReloadFor({ kind: 'plan_changed', plan_id: 'p1' }, null, held)).toEqual(NOTHING);
    expect(flowReloadFor({ kind: 'ticket_changed', workspace_id: 1 }, null, held)).toEqual(NOTHING);
    expect(flowReloadFor({ kind: 'ticket_read', plans: ['p1', 'p2'] }, null, held)).toEqual(
      NOTHING
    );
  });

  it('reads nothing for a plan the flow does not hold', async () => {
    const { flowReloadFor } = await flowModel();
    expect(flowReloadFor({ kind: 'plan_changed', plan_id: 'other' }, OPEN, gone(['p1']))).toEqual(
      NOTHING
    );
  });

  it('reads only the plan that changed when the flow holds it, however many it holds', async () => {
    const { flowReloadFor } = await flowModel();
    const held = gone(Array.from({ length: 50 }, (_, index) => `p${index}`));
    expect(flowReloadFor({ kind: 'plan_changed', plan_id: 'p7' }, OPEN, held)).toEqual({
      readTicket: false,
      readPlans: ['p7'],
      dropPlans: [],
    });
  });

  it('reads the ticket, and no plan, when the open workspace changed', async () => {
    const { flowReloadFor } = await flowModel();
    expect(flowReloadFor({ kind: 'ticket_changed', workspace_id: 1 }, OPEN, gone(['p1']))).toEqual({
      readTicket: true,
      readPlans: [],
      dropPlans: [],
    });
  });

  it('reads nothing when another workspace changed', async () => {
    const { flowReloadFor } = await flowModel();
    expect(flowReloadFor({ kind: 'ticket_changed', workspace_id: 2 }, OPEN, gone(['p1']))).toEqual(
      NOTHING
    );
  });

  it('reads only the listed plans not held and drops the held plans no longer listed', async () => {
    const { flowReloadFor } = await flowModel();
    const held = new Map<string, FlowPlanRead>([
      ['keep', 'gone'],
      ['old', 'gone'],
      ['broken', 'unreadable'],
    ]);
    expect(
      flowReloadFor({ kind: 'ticket_read', plans: ['keep', 'new', 'broken'] }, OPEN, held)
    ).toEqual({ readTicket: false, readPlans: ['new', 'broken'], dropPlans: ['old'] });
  });

  it('reads no plan when every listed plan is held, however many there are', async () => {
    const { flowReloadFor } = await flowModel();
    const ids = Array.from({ length: 50 }, (_, index) => `p${index}`);
    expect(flowReloadFor({ kind: 'ticket_read', plans: ids }, OPEN, gone(ids))).toEqual(NOTHING);
  });
});

describe('planReadOutcome', () => {
  const rejected = (code: string): CommandFailureError =>
    new CommandFailureError({
      kind: 'rejected',
      code,
      message: '',
      rejectedArgument: null,
      text: `the daemon rejected the request: ${code}`,
    });

  it('keeps a plan that was read', async () => {
    const { planReadOutcome } = await flowModel();
    expect(planReadOutcome({ ok: true })).toBe('keep');
  });

  it('marks a plan the daemon no longer has as gone', async () => {
    const { planReadOutcome } = await flowModel();
    expect(planReadOutcome({ ok: false, error: rejected('plan_not_found') })).toBe('gone');
  });

  it.each<[string, unknown]>([
    ['another refusal', rejected('invalid_state')],
    [
      'a refusal the core raised on its own',
      new CommandFailureError({ kind: 'local', text: 'not connected to the yagura daemon' }),
    ],
    ['a malformed reply', new Error('plan: expected a record')],
    ['text that merely names the code', 'plan_not_found'],
  ])('marks a plan unreadable after %s', async (_label, error) => {
    const { planReadOutcome } = await flowModel();
    expect(planReadOutcome({ ok: false, error })).toBe('unreadable');
  });
});

describe('acceptsFlowRead', () => {
  const OPEN = { workspaceId: 1, number: 12, generation: 4 };

  it('accepts a read made for the flow that is still open', async () => {
    const { acceptsFlowRead } = await flowModel();
    expect(acceptsFlowRead(OPEN, { ...OPEN })).toBe(true);
  });

  it.each<[string, Partial<typeof OPEN>]>([
    ['another workspace', { workspaceId: 2 }],
    ['another ticket', { number: 13 }],
    ['an earlier generation of the same ticket', { generation: 3 }],
  ])('refuses a read made for %s', async (_label, read) => {
    const { acceptsFlowRead } = await flowModel();
    expect(acceptsFlowRead(OPEN, { ...OPEN, ...read })).toBe(false);
  });

  it('refuses every read once no flow is open', async () => {
    const { acceptsFlowRead } = await flowModel();
    expect(acceptsFlowRead(null, OPEN)).toBe(false);
  });
});

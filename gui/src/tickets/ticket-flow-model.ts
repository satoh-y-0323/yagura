/**
 * The ticket flow's display and reading rules as pure functions: how a
 * ticket, its plans and their windows lay out as stages, whose turn it is,
 * which badge a ticket card or an owner's window header carries, and which
 * reads a push or a finished read calls for. Whether a window needs the user
 * is decided by `needsYou` alone; nothing here calls the daemon.
 */
import type { DisplayBlock, DisplayLine } from '../display/untrusted-text';
import type { PlanInfo, PlanSummary, PlanTaskInfo, TicketRef } from '../ipc/plan-boundary';
import type { Ticket, TicketFieldValue, TicketResult } from '../ipc/ticket-boundary';
import { isPlanNotFound } from '../plans/plan-board-model';
import { needsYou, type NeedsYouInput } from '../status-tone';

/** What the flow reads from a window: its id and what deciding "needs you" reads. */
export interface FlowWindow extends NeedsYouInput {
  windowId: string;
}

/**
 * A plan as the flow holds it: read in full, a read that failed, or gone (the
 * daemon no longer has it). A plan the ticket names but the flow does not hold
 * is not read yet.
 */
export type FlowPlanRead = PlanInfo | 'unreadable' | 'gone';

/**
 * Whether every plan the ticket names is read: `'reading'` while one is not
 * read yet, else `'unreadable'` while one could not be read, else `'read'`.
 */
export type FlowPlanReads = 'read' | 'reading' | 'unreadable';

/**
 * What "Next for you" says when it names nothing: `'nothing'` only once the
 * ticket and every plan are read and no window's status is unknown; `null` when
 * it names something, or when the unknown windows speak instead.
 */
export type FlowNoTurn = 'nothing' | 'reading' | 'unreadable' | null;

/** How far a plan has come: its tasks and the outcomes they reported. */
export interface PlanProgress {
  tasks: number;
  succeeded: number;
  failed: number;
}

/** One row of the Plans stage, in the order the ticket names its plans. */
export type FlowPlanRow =
  | { kind: 'plan'; planId: string; plan: PlanInfo; progress: PlanProgress }
  | { kind: 'unreadable'; planId: string };

/** One row of the Work stage: a task of a readable plan. */
export interface FlowTaskRow {
  planId: string;
  taskId: string;
  task: PlanTaskInfo;
}

/** One stage of the flow; the stages come in the order Ticket, Plans, Work, Results. */
export type TicketFlowStage =
  | {
      kind: 'ticket';
      number: number;
      title: DisplayLine;
      /** The state as the settings name it, matched against the fields each state requires. */
      state: string;
      displayState: DisplayLine;
      milestone: string | null;
      displayMilestone: DisplayLine | null;
      body: DisplayBlock;
      fields: TicketFieldValue[];
    }
  /** `empty` while the ticket has no plan yet. */
  | { kind: 'plans'; empty: boolean; rows: FlowPlanRow[] }
  | { kind: 'work'; rows: FlowTaskRow[] }
  /** Oldest first, as the ticket carries them. */
  | { kind: 'results'; results: TicketResult[] };

/** The first thing on the ticket waiting for the user, `null` when nothing is. */
export type NextForYou = { kind: 'plan'; planId: string } | { kind: 'window'; windowId: string };

/** A ticket's flow as drawn. */
export interface TicketFlow {
  stages: TicketFlowStage[];
  nextForYou: NextForYou | null;
  /** Windows of the flow whose status is unknown: never counted as the user's turn, never hidden. */
  unknownWindows: string[];
  planReads: FlowPlanReads;
  noTurn: FlowNoTurn;
}

/**
 * Lays out a ticket's flow. A plan the ticket names but `plans` lacks is not
 * read yet, and one held as `'gone'` was deleted; neither has a row. One read
 * as `'unreadable'` keeps its row with no content. The user's turn is, in
 * stage order, the first pending plan, then the first window of a readable
 * plan that needs the user. Nothing is said to wait for the user unless the
 * ticket and every plan are read, since a plan not read, or one the ticket now
 * names, may be the one waiting.
 * @param ticket the ticket as read
 * @param plans the ticket's plans as read, keyed by plan id
 * @param windows every live window
 * @param ticketReading whether the ticket itself is being read again, so `ticket` may be stale
 */
export function buildTicketFlow(
  ticket: Ticket,
  plans: ReadonlyMap<string, FlowPlanRead>,
  windows: readonly FlowWindow[],
  ticketReading: boolean
): TicketFlow {
  const planRows: FlowPlanRow[] = [];
  let reading = false;
  let unreadable = false;
  for (const { planId } of ticket.plans) {
    const read = plans.get(planId);
    if (read === undefined) {
      reading = true;
    } else if (read === 'unreadable') {
      unreadable = true;
      planRows.push({ kind: 'unreadable', planId });
    } else if (read !== 'gone') {
      planRows.push({ kind: 'plan', planId, plan: read, progress: progressOf(read) });
    }
  }
  // While the ticket is read again its plan list may be stale, so the plans are not yet known to be read.
  const planReads: FlowPlanReads =
    reading || ticketReading ? 'reading' : unreadable ? 'unreadable' : 'read';
  const readable = planRows.flatMap((row) => (row.kind === 'plan' ? [row.plan] : []));
  const taskRows = readable.flatMap((plan) =>
    plan.tasks.map((task): FlowTaskRow => ({ planId: plan.plan_id, taskId: task.task_id, task }))
  );

  const byId = new Map(windows.map((entry) => [entry.windowId, entry]));
  // A plan's task windows come before its owner: the tasks are the rows of the Work stage.
  const flowWindows = uniqueLive(
    readable.flatMap((plan) => [...plan.tasks.map((task) => task.window_id), plan.owner_window]),
    byId
  );
  const pending = readable.find((plan) => plan.review === 'pending');
  const waiting = flowWindows.find(needsYou);
  const nextForYou: NextForYou | null =
    pending !== undefined
      ? { kind: 'plan', planId: pending.plan_id }
      : waiting !== undefined
        ? { kind: 'window', windowId: waiting.windowId }
        : null;
  const unknownWindows = flowWindows
    .filter((entry) => entry.detected.status === 'unknown')
    .map((entry) => entry.windowId);
  const noTurn: FlowNoTurn =
    nextForYou !== null
      ? null
      : ticketReading
        ? 'reading'
        : planReads !== 'read'
          ? planReads
          : unknownWindows.length === 0
            ? 'nothing'
            : null;

  return {
    stages: [
      {
        kind: 'ticket',
        number: ticket.number,
        title: ticket.title,
        state: ticket.state,
        displayState: ticket.displayState,
        milestone: ticket.milestone,
        displayMilestone: ticket.displayMilestone,
        body: ticket.body,
        fields: ticket.fields,
      },
      { kind: 'plans', empty: !ticketReading && ticket.plans.length === 0, rows: planRows },
      { kind: 'work', rows: taskRows },
      { kind: 'results', results: ticket.results },
    ],
    nextForYou,
    unknownWindows,
    planReads,
    noTurn,
  };
}

/**
 * Whether a ticket's card shows that it needs the user: a plan made from that
 * ticket (same workspace and number) is pending, or its owner window needs
 * the user. Task windows are not looked at, so no plan has to be read.
 * @param ref the ticket of the card
 * @param planList every plan as listed
 * @param windows every live window
 */
export function ticketNeedsYou(
  ref: TicketRef,
  planList: readonly PlanSummary[],
  windows: readonly FlowWindow[]
): boolean {
  const byId = new Map(windows.map((entry) => [entry.windowId, entry]));
  return planList.some((plan) => {
    if (plan.ticket_ref === null || !sameTicket(plan.ticket_ref, ref)) {
      return false;
    }
    if (plan.review === 'pending') {
      return true;
    }
    const owner = plan.owner_window === null ? undefined : byId.get(plan.owner_window);
    return owner !== undefined && needsYou(owner);
  });
}

/** The ticket badge in an owner window's header. */
export interface OwnerTicketChip {
  ref: TicketRef;
  planId: string;
  /** How many other tickets the window's plans were made from. */
  others: number;
}

/**
 * The badge an owner window's header carries: among the plans it owns that
 * were made from a ticket, a pending one first, else the one with the largest
 * ticket number (the newest ticket of its workspace). `null` when it owns none.
 * @param windowId the window whose header is drawn
 * @param planList every plan as listed
 */
export function ownerTicketChip(
  windowId: string,
  planList: readonly PlanSummary[]
): OwnerTicketChip | null {
  let chosen: { ref: TicketRef; planId: string; pending: boolean } | null = null;
  const tickets = new Set<string>();
  for (const plan of planList) {
    const ref = plan.ticket_ref;
    if (plan.owner_window !== windowId || ref === null) {
      continue;
    }
    tickets.add(ticketKey(ref));
    const pending = plan.review === 'pending';
    const better =
      chosen === null ||
      (pending && !chosen.pending) ||
      (pending === chosen.pending && ref.number > chosen.ref.number);
    if (better) {
      chosen = { ref, planId: plan.plan_id, pending };
    }
  }
  return chosen === null
    ? null
    : { ref: chosen.ref, planId: chosen.planId, others: tickets.size - 1 };
}

/** An owner window's ticket badge as its header draws it: the chosen plan's title beside the ticket. */
export interface WindowTicketChip extends OwnerTicketChip {
  planTitle: DisplayLine;
}

/** A push or a finished read that the open flow may have to answer with reads. */
export type FlowEvent =
  | { kind: 'plan_changed'; plan_id: string }
  | { kind: 'ticket_changed'; workspace_id: number }
  /** The open ticket was read; `plans` are the plan ids it names. */
  | { kind: 'ticket_read'; plans: readonly string[] };

/** The reads an event calls for, and the plans the flow stops holding. */
export interface FlowReload {
  readTicket: boolean;
  readPlans: string[];
  dropPlans: string[];
}

/**
 * Which reads an event calls for while a flow is open, so the reads follow
 * what changed rather than how many cards or plans there are. A read of the
 * ticket reads again each listed plan that is not held or could not be read.
 * @param event the push or finished read
 * @param open the ticket whose flow is open, `null` when none is
 * @param held the flow's plans as it holds them, keyed by plan id
 */
export function flowReloadFor(
  event: FlowEvent,
  open: TicketRef | null,
  held: ReadonlyMap<string, FlowPlanRead>
): FlowReload {
  const reload: FlowReload = { readTicket: false, readPlans: [], dropPlans: [] };
  if (open === null) {
    return reload;
  }
  switch (event.kind) {
    case 'plan_changed':
      if (held.has(event.plan_id)) {
        reload.readPlans.push(event.plan_id);
      }
      break;
    case 'ticket_changed':
      reload.readTicket = event.workspace_id === open.workspace_id;
      break;
    case 'ticket_read': {
      const listed = new Set(event.plans);
      reload.readPlans = [...listed].filter((planId) => {
        const read = held.get(planId);
        return read === undefined || read === 'unreadable';
      });
      reload.dropPlans = [...held.keys()].filter((planId) => !listed.has(planId));
      break;
    }
  }
  return reload;
}

/** What a finished plan read leaves the flow holding. */
export type PlanReadOutcome = 'keep' | 'gone' | 'unreadable';

/**
 * Settles a plan read: a plan the daemon no longer has (deleted while it was
 * read) is gone and has no row; any other failure keeps its row, marked
 * unreadable.
 * @param result the read's outcome, with what it rejected with on failure
 */
export function planReadOutcome(
  result: { ok: true } | { ok: false; error: unknown }
): PlanReadOutcome {
  if (result.ok) {
    return 'keep';
  }
  return isPlanNotFound(result.error) ? 'gone' : 'unreadable';
}

/** The flow a read was made for: its ticket, and the generation the flow was opened at. */
export interface FlowGeneration {
  workspaceId: number;
  number: number;
  generation: number;
}

/**
 * Whether a finished read still belongs to the open flow: same workspace,
 * ticket and generation. A read made before the flow was closed or reopened
 * is refused.
 * @param open the flow open now, `null` when none is
 * @param read the flow the read was made for
 */
export function acceptsFlowRead(open: FlowGeneration | null, read: FlowGeneration): boolean {
  return (
    open !== null &&
    open.workspaceId === read.workspaceId &&
    open.number === read.number &&
    open.generation === read.generation
  );
}

function progressOf(plan: PlanInfo): PlanProgress {
  let succeeded = 0;
  let failed = 0;
  for (const task of plan.tasks) {
    if (task.report?.outcome === 'succeeded') {
      succeeded += 1;
    } else if (task.report?.outcome === 'failed') {
      failed += 1;
    }
  }
  return { tasks: plan.tasks.length, succeeded, failed };
}

// Each live window once, in first-named order; a closed window is not looked at.
function uniqueLive(
  windowIds: readonly (string | null)[],
  byId: ReadonlyMap<string, FlowWindow>
): FlowWindow[] {
  const seen = new Set<string>();
  const live: FlowWindow[] = [];
  for (const windowId of windowIds) {
    const entry = windowId === null ? undefined : byId.get(windowId);
    if (entry !== undefined && !seen.has(entry.windowId)) {
      seen.add(entry.windowId);
      live.push(entry);
    }
  }
  return live;
}

function sameTicket(left: TicketRef, right: TicketRef): boolean {
  return left.workspace_id === right.workspace_id && left.number === right.number;
}

function ticketKey(ref: TicketRef): string {
  return `${String(ref.workspace_id)}:${String(ref.number)}`;
}

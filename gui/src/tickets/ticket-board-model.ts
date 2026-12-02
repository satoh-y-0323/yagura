/**
 * The ticket board's display logic as pure functions: which lists the board
 * reads, how the columns are laid out from the user's settings, the order
 * inside a column, what a ticket-changed push reads again, and when the Board
 * page counts as showing the plan board.
 */
import type { DisplayLine } from '../display/untrusted-text';
import type { TicketListQuery } from '../ipc/ticket-client';
import type {
  TicketChanged,
  TicketConfig,
  TicketList,
  TicketMilestone,
  TicketSummary,
} from '../ipc/ticket-boundary';

/** The tabs of the Board page, in the order they are shown; `board` is the Plans tab. */
export type PlansTab = 'tickets' | 'board';

/** Whether the Board page is shown, and which tab it shows. */
export interface BoardPageView {
  open: boolean;
  tab: PlansTab;
}

/** One column of the ticket board. */
export interface TicketColumn {
  state: string;
  displayState: DisplayLine;
  /** False for a state the settings do not name, kept so its tickets stay visible. */
  configured: boolean;
  tickets: TicketSummary[];
  /** Whether more tickets are in this column than the read returned. */
  truncated: boolean;
}

/** The board as drawn: columns, or the reason there are none. */
export type TicketBoard =
  | { kind: 'ready'; columns: TicketColumn[] }
  /** `reason` is `null` when the daemon gave none. */
  | { kind: 'unconfigured'; reason: DisplayLine | null };

/** What a ticket-changed push reads again. */
export interface TicketReload {
  workspaces: boolean;
  board: boolean;
}

/**
 * One list read per configured state, in the settings' order, so a full
 * column never pushes another column's tickets out of the board.
 * @param workspaceId the workspace shown
 * @param config the user's ticket settings
 * @param milestone the milestone filter, `null` for all milestones
 */
export function ticketColumnQueries(
  workspaceId: number,
  config: TicketConfig,
  milestone: string | null
): TicketListQuery[] {
  return config.states.map((state) => ({
    workspaceId,
    state: state.name,
    ...(milestone === null ? {} : { milestone }),
  }));
}

/**
 * Lays out the board from an unfiltered read (`overview`: settings,
 * milestones, and tickets in states the settings no longer name) and one
 * read per configured state (`columnLists`, keyed by state name).
 * @param overview the read not filtered by state
 * @param columnLists the per-state reads
 */
export function buildTicketBoard(
  overview: TicketList,
  columnLists: ReadonlyMap<string, TicketList>
): TicketBoard {
  const config = overview.config;
  if (config === null) {
    return { kind: 'unconfigured', reason: overview.config_error };
  }
  const order = milestoneOrder(overview.milestones);
  const configuredNames = new Set(config.states.map((state) => state.name));
  const configured = config.states.map((state): TicketColumn => {
    const read = columnLists.get(state.name);
    return {
      state: state.name,
      displayState: state.displayName,
      configured: true,
      tickets: sortColumn(read?.tickets ?? [], order),
      truncated: read?.truncated ?? false,
    };
  });
  const unnamed = new Map<string, { displayState: DisplayLine; tickets: TicketSummary[] }>();
  for (const ticket of overview.tickets) {
    if (!configuredNames.has(ticket.state)) {
      const column = unnamed.get(ticket.state);
      unnamed.set(ticket.state, {
        displayState: ticket.displayState,
        tickets: [...(column?.tickets ?? []), ticket],
      });
    }
  }
  const extra = [...unnamed.entries()]
    .sort(([left], [right]) => compareText(left, right))
    .map(([state, column]): TicketColumn => ({
      state,
      displayState: column.displayState,
      configured: false,
      tickets: sortColumn(column.tickets, order),
      truncated: overview.truncated,
    }));
  return { kind: 'ready', columns: [...configured, ...extra] };
}

/**
 * Which reads a ticket-changed push calls for: the workspace list when the
 * push names a workspace not listed yet, the board when it names the one shown.
 * @param push the push received
 * @param shownWorkspaceId the workspace the board shows, `null` for none
 * @param knownWorkspaceIds the workspaces already listed
 */
export function ticketReloadFor(
  push: TicketChanged,
  shownWorkspaceId: number | null,
  knownWorkspaceIds: readonly number[]
): TicketReload {
  const isKnown = knownWorkspaceIds.includes(push.workspace_id);
  return {
    workspaces: !isKnown,
    board: isKnown && push.workspace_id === shownWorkspaceId,
  };
}

/**
 * Whether the plan board has just come into view: the page went from not
 * showing the Plans tab to showing it, by opening with that tab selected or
 * by the tab being selected.
 * @param previous the page before the change
 * @param next the page after the change
 */
export function planBoardBecameVisible(previous: BoardPageView, next: BoardPageView): boolean {
  return !showsPlanBoard(previous) && showsPlanBoard(next);
}

function showsPlanBoard(view: BoardPageView): boolean {
  return view.open && view.tab === 'board';
}

interface MilestoneRank {
  position: number;
  name: string;
}

function milestoneOrder(
  milestones: readonly TicketMilestone[]
): ReadonlyMap<string, MilestoneRank> {
  return new Map(
    milestones.map((entry) => [entry.name, { position: entry.position, name: entry.name }])
  );
}

// A milestone the list does not carry sorts with the tickets that have none.
function sortColumn(
  tickets: readonly TicketSummary[],
  order: ReadonlyMap<string, MilestoneRank>
): TicketSummary[] {
  const rankOf = (ticket: TicketSummary): MilestoneRank | undefined =>
    ticket.milestone === null ? undefined : order.get(ticket.milestone);
  return [...tickets].sort((left, right) => {
    const leftRank = rankOf(left);
    const rightRank = rankOf(right);
    if (leftRank !== undefined && rightRank !== undefined) {
      const byMilestone =
        leftRank.position - rightRank.position || compareText(leftRank.name, rightRank.name);
      if (byMilestone !== 0) {
        return byMilestone;
      }
    } else if (leftRank !== undefined || rightRank !== undefined) {
      return leftRank === undefined ? 1 : -1;
    }
    return left.number - right.number;
  });
}

function compareText(left: string, right: string): number {
  if (left === right) {
    return 0;
  }
  return left < right ? -1 : 1;
}

/**
 * The focus scope of a ticket's card, keyed by its workspace and number so a
 * card moved within its column keeps it and a card of another workspace with
 * the same number never takes it.
 */
export function ticketCardScope(workspaceId: number, ticket: number): string {
  return `ticket:${String(workspaceId)}:${String(ticket)}`;
}

/**
 * The focus scope of a ticket's flow, so a request can name its heading;
 * keyed like its card, since a number is unique only within its workspace.
 */
export function ticketFlowScope(workspaceId: number, ticket: number): string {
  return `ticket-flow:${String(workspaceId)}:${String(ticket)}`;
}

/**
 * The focus scopes holding the Plans and the Work rows of a ticket's flow, so
 * a row that a push removes hands focus to a row of its own stage.
 */
export const FLOW_PLANS_SCOPE = 'flow-plans';
export const FLOW_WORK_SCOPE = 'flow-work';

/** The focus scope of one plan's row in a ticket's flow. */
export function flowPlanScope(planId: string): string {
  return `flow-plan:${planId}`;
}

/** The focus scope of one task's row in a ticket's flow; task ids are unique only within a plan. */
export function flowTaskScope(planId: string, taskId: string): string {
  return `flow-task:${planId}:${taskId}`;
}

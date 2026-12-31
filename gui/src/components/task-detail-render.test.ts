/** What the details of a task say of its instruction, as rendered HTML. */
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import { editorFieldsOf } from '../plans/plan-board-model';
import { TASK_STAGES, stageTasks } from '../plans/task-stages';
import { plan, task } from '../test-utils/plans';
import { buttons, plans } from '../ui-messages';

import TaskDetail from './TaskDetail.svelte';

const nothing = (): void => undefined;

function draw(isInstructionChanged: boolean): string {
  const stages = stageTasks(
    plan({ waves: [['alpha']], tasks: [task('alpha', 0, { has_instruction: true })] }),
    [],
    new Set()
  );
  const [entry] = TASK_STAGES.flatMap((stage) => stages[stage]);
  if (entry === undefined) {
    throw new Error('the plan should have a task');
  }
  return render(TaskDetail, {
    props: {
      entry,
      dependencies: [],
      headingId: 'pane-heading',
      returnedFrom: null,
      fields: editorFieldsOf(entry.task.resolved.assignment),
      isUnapplied: false,
      isInstructionChanged,
      profileOptions: [],
      onEdit: nothing,
      onApply: nothing,
      onReset: nothing,
      onDiscard: nothing,
      onGoToWindow: nothing,
      onReadText: nothing,
      onClose: nothing,
    },
  }).body;
}

describe('TaskDetail', () => {
  it('says beside the instruction that it changed, and with its button', () => {
    const html = draw(true);
    const id = /data-focus-part="instruction"[^>]*aria-describedby="([^"]*)"/.exec(html)?.[1];

    expect(id).toBeDefined();
    expect(html).toContain(`<p id="${id ?? ''}"`);
    expect(html).toContain(plans.instructionChangedNote);
    expect(draw(false)).not.toContain(plans.instructionChangedNote);
  });

  it('closes with a button that is not called like the one of the page', () => {
    expect(draw(false)).toContain(`aria-label="${plans.closeDetails}"`);
    expect(plans.closeDetails).not.toBe(buttons.close);
  });
});

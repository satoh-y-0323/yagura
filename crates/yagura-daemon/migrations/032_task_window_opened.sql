-- Whether a window was ever opened for the task. The task's window id is
-- cleared once its window is gone at a daemon start, which must not make the
-- task look as if it had never started.
ALTER TABLE plan_task ADD COLUMN window_opened INTEGER NOT NULL DEFAULT 0 CHECK (window_opened IN (0, 1));
-- A report and an instruction notice are written for an opened window only.
UPDATE plan_task SET window_opened = 1
    WHERE window_id IS NOT NULL
       OR report_outcome IS NOT NULL
       OR instruction_notice_state IS NOT NULL;

-- The role a window was opened with (a window opened without one, and a
-- task's window, keep none: a task's role is read from the task).
ALTER TABLE windows ADD COLUMN role TEXT;

-- A long text a window left with the daemon, and the windows that may read
-- it. An attachment lives while one of those windows has a row, or while a
-- plan task points to it.
CREATE TABLE attachment (
    attachment_id TEXT PRIMARY KEY,
    writer_window TEXT NOT NULL,
    body BLOB NOT NULL,
    bytes INTEGER NOT NULL CHECK (bytes > 0),
    -- Set once an exchange or a plan task points at the text: from then on
    -- nothing is appended, so what a reader was handed does not change.
    sealed INTEGER NOT NULL DEFAULT 0 CHECK (sealed IN (0, 1))
);
CREATE INDEX attachment_by_writer ON attachment (writer_window);
CREATE TABLE attachment_reader (
    attachment_id TEXT NOT NULL,
    window_id TEXT NOT NULL,
    PRIMARY KEY (attachment_id, window_id)
);
CREATE INDEX attachment_reader_by_window ON attachment_reader (window_id);

-- A report's file path is not carried over: the daemon never opened it.
ALTER TABLE plan_task DROP COLUMN report_path;
ALTER TABLE plan_task ADD COLUMN report_attachment_id TEXT;
ALTER TABLE plan_task ADD COLUMN instruction_attachment_id TEXT;

-- The rule for removing a text is written once, in these views: it goes when
-- no window may read it and no plan task points to it. They and the triggers
-- follow the column changes, since SQLite checks every view's and trigger's
-- columns at each ALTER TABLE.
CREATE VIEW attachment_in_plan AS
    SELECT instruction_attachment_id AS attachment_id FROM plan_task
    UNION ALL
    SELECT report_attachment_id FROM plan_task;
CREATE VIEW unheld_attachment AS
    SELECT attachment_id FROM attachment a
    WHERE NOT EXISTS (SELECT 1 FROM attachment_reader r
                      WHERE r.attachment_id = a.attachment_id)
      AND NOT EXISTS (SELECT 1 FROM attachment_in_plan p
                      WHERE p.attachment_id = a.attachment_id);
-- Taking a reader row away applies the rule, whoever takes it. A pointer
-- leaving `plan_task` is swept by attachment_store.rs instead: a plan's tasks
-- are deleted and inserted again, so a trigger there would remove a text
-- half-way through.
CREATE TRIGGER attachment_readers_take_their_attachment AFTER DELETE ON attachment_reader
BEGIN
    DELETE FROM attachment WHERE attachment_id = OLD.attachment_id AND EXISTS
        (SELECT 1 FROM unheld_attachment u WHERE u.attachment_id = OLD.attachment_id);
END;
CREATE TRIGGER windows_take_their_attachments AFTER DELETE ON windows
BEGIN
    DELETE FROM attachment_reader WHERE window_id = OLD.window_id;
END;

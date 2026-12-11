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

-- Follows the column changes: SQLite checks every trigger's columns at each
-- ALTER TABLE. The same rule is `UNHELD` in attachment_store.rs.
CREATE TRIGGER windows_take_their_attachments AFTER DELETE ON windows
BEGIN
    DELETE FROM attachment WHERE attachment_id IN
        (SELECT attachment_id FROM attachment_reader WHERE window_id = OLD.window_id)
      AND NOT EXISTS (SELECT 1 FROM attachment_reader o
                      WHERE o.attachment_id = attachment.attachment_id
                        AND o.window_id <> OLD.window_id)
      AND NOT EXISTS (SELECT 1 FROM plan_task p
                      WHERE p.instruction_attachment_id = attachment.attachment_id
                         OR p.report_attachment_id = attachment.attachment_id);
    DELETE FROM attachment_reader WHERE window_id = OLD.window_id;
END;

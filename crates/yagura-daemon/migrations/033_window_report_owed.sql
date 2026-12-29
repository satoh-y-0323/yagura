-- Whether the window still owes the window it reports to a report: it has not
-- sent one since it opened, or since an instruction last reached it. A row
-- without one was written before the fact was kept.
ALTER TABLE windows ADD COLUMN report_owed INTEGER CHECK (report_owed IN (0, 1));

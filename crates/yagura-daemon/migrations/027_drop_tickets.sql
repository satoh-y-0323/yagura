-- A plan's ticket reference is one opaque string kept for the user's own
-- tracker. The board (tickets, results, milestones) and a plan's link to it
-- are gone, and nothing is carried over from them.
ALTER TABLE plan ADD COLUMN ticket_ref TEXT;
ALTER TABLE plan DROP COLUMN ticket_workspace_id;
ALTER TABLE plan DROP COLUMN ticket_number;
DROP TABLE ticket_milestone;
DROP TABLE ticket_result;
DROP TABLE ticket_field;
DROP TABLE ticket;
DROP TABLE ticket_workspace;

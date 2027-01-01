-- What a window that goes on with another's work is handed needs two facts of
-- a window: the environment its CLI was launched in, as its name there and its
-- home folder (`{"name", "home"}`; a row without one is of a CLI on the
-- daemon's own host, or was written before it was kept), and the window whose
-- work it was opened to go on with (`{"window_id", "name", "started"}`).
ALTER TABLE windows ADD COLUMN environment TEXT;
ALTER TABLE windows ADD COLUMN continues TEXT;

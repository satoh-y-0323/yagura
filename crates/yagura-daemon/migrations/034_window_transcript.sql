-- Where the window's CLI said the transcript of its conversation is: an
-- absolute path as the CLI wrote it, which its first characters tell to be a
-- Windows or a POSIX one. A row without one is of a window whose CLI has not
-- said so, or was written before the path was kept.
ALTER TABLE windows ADD COLUMN transcript_path TEXT;

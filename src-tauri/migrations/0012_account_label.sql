-- Version 12: an account may carry a label (Personal, University, ...) that the sidebar
-- shows in place of its address. Empty means no label.
ALTER TABLE accounts ADD COLUMN label TEXT NOT NULL DEFAULT '';

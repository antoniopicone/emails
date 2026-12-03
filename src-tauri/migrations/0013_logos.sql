-- Logos of senders' domains, as downloaded. A row without an image records that there is none.
CREATE TABLE logos (
    domain TEXT PRIMARY KEY,
    mime TEXT,
    image BLOB,
    expires_at INTEGER NOT NULL
);

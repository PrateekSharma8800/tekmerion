-- A link to read one report without an account. The key is kept as it is, so
-- the user can copy the link again. Whoever has this file has the report too.
CREATE TABLE shares (
    report_id TEXT PRIMARY KEY REFERENCES reports (id),
    key       TEXT NOT NULL UNIQUE,
    made_at   TEXT NOT NULL
) STRICT;

-- Written by someone with the link. Not part of the record or its log.
CREATE TABLE comments (
    n         INTEGER PRIMARY KEY AUTOINCREMENT,
    report_id TEXT NOT NULL REFERENCES reports (id),
    line_id   TEXT NOT NULL,
    name      TEXT NOT NULL,               -- what they typed, nobody checks it
    text      TEXT NOT NULL,
    at        TEXT NOT NULL,
    FOREIGN KEY (report_id, line_id) REFERENCES lines (report_id, id)
) STRICT;
CREATE INDEX comments_by_report ON comments (report_id, n);
-- They count towards the space of the report's owner.
CREATE TRIGGER comments_add_size AFTER INSERT ON comments
    BEGIN UPDATE reports SET size = size + octet_length(NEW.name) + octet_length(NEW.text) + 250
        WHERE id = NEW.report_id; END;
CREATE TRIGGER comments_take_size AFTER DELETE ON comments
    BEGIN UPDATE reports SET size = size - octet_length(OLD.name) - octet_length(OLD.text) - 250
        WHERE id = OLD.report_id; END;

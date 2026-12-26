-- About how many bytes a report takes. Everything in it is in the log once and
-- in its own table once, and each row costs some more. It goes with its report.
ALTER TABLE reports ADD COLUMN size INTEGER NOT NULL DEFAULT 0;
UPDATE reports SET size = (
    SELECT coalesce(sum(2 * octet_length(detail) + 250), 0) FROM log WHERE report_id = reports.id
);
CREATE TRIGGER log_adds_size AFTER INSERT ON log
    BEGIN UPDATE reports SET size = size + 2 * octet_length(NEW.detail) + 250 WHERE id = NEW.report_id; END;

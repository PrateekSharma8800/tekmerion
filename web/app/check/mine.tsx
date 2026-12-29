"use client";

import { useEffect, useState } from "react";
import { deleteReport, listReports, type Overview } from "../../lib/check";

// The user's reports, newest first. Deleting takes a second tap, because it is for good.
export default function Mine() {
  const [reports, setReports] = useState<Overview[] | null>(null);
  const [asked, setAsked] = useState("");
  const [why, setWhy] = useState("");
  const [deleting, setDeleting] = useState(false);

  useEffect(() => {
    void listReports().then((got) => (got.ok ? setReports(got.data) : setWhy(got.why)));
  }, []);

  async function remove(id: string) {
    setDeleting(true);
    const got = await deleteReport(id);
    setDeleting(false);
    setAsked("");
    if (!got.ok) return setWhy(got.why);
    setWhy("");
    setReports((now) => now?.filter((r) => r.id !== id) ?? null);
  }

  return (
    <section className="check-result">
      <h2>My reports</h2>
      {why && <p className="check-why" role="alert">{why}</p>}
      {!reports && !why && <p role="status">Getting your reports…</p>}
      {reports?.length === 0 && <p>You have no reports yet.</p>}
      <ul>
        {reports?.map((r) => (
          <li key={r.id} className="check-card">
            <a className="check-open" href={`#report=${encodeURIComponent(r.id)}`}>{r.title}</a>
            <small>
              {r.created_at.slice(0, 10)}
              {r.before && " · new version"} · {r.attention} {r.attention === 1 ? "needs" : "need"} attention · {r.lines.not_checked} not checked
            </small>
            <div className="check-actions">
              <a href={`/tower#report=${encodeURIComponent(r.id)}`}>Open as a tower</a>
              {r.kind === "draft" && <a href={`#new=${encodeURIComponent(r.id)}`}>Add a new version</a>}
              {asked === r.id ? (
                <>
                  <button type="button" className="check-back check-delete" disabled={deleting} onClick={() => void remove(r.id)}>Delete for good</button>
                  <button type="button" className="check-back" onClick={() => setAsked("")}>Keep it</button>
                </>
              ) : (
                <button type="button" className="check-back" aria-label={`Delete ${r.title}`} onClick={() => setAsked(r.id)}>Delete</button>
              )}
            </div>
            {asked === r.id && <small>It stays in the backups for up to 7 days.</small>}
          </li>
        ))}
      </ul>
    </section>
  );
}

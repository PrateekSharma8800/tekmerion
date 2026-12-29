"use client";

import { useCallback, useEffect, useState } from "react";
import type { Record_ } from "../../lib/record";
import { deleteComment, getComments, getShare, linkFor, startSharing, stopSharing, type Comment, type Share } from "../../lib/share";

// The owner's side of the supervisor view: the link, and what was written on it.
export default function SharePanel({ report }: { report: Record_ }) {
  const [share, setShare] = useState<Share | null>();
  const [comments, setComments] = useState<Comment[]>([]);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState("");
  const [asked, setAsked] = useState(0);
  const number = (line: string) => report.lines.findIndex((l) => l.id === line) + 1;

  const read = useCallback(async () => {
    const [link, written] = await Promise.all([getShare(report.id), getComments(report.id)]);
    if (link.ok) setShare(link.data);
    if (written.ok) setComments(written.data);
    setSaid(!link.ok ? link.why : !written.ok ? written.why : "");
  }, [report.id]);

  useEffect(() => void Promise.resolve().then(read), [read]);

  async function act(what: () => Promise<{ ok: boolean; why?: string }>) {
    setBusy(true);
    const done = await what();
    await read();
    if (!done.ok) setSaid(done.why ?? "That didn’t work.");
    setBusy(false);
  }

  const link = share ? linkFor(location.origin, share.key) : "";

  return (
    <section className="check-card share">
      <h3>Share with your supervisor</h3>
      {share ? (
        <>
          <p>Anyone with this link can read the whole report and comment on its lines. They can’t change it.</p>
          <label>Link<input readOnly value={link} onFocus={(e) => e.currentTarget.select()} /></label>
          <div className="check-actions">
            <button type="button" className="check-back" onClick={() => void navigator.clipboard.writeText(link).then(
              () => setSaid("Link copied."),
              () => setSaid("Couldn’t copy. Select the link above."),
            )}>Copy link</button>
            <button type="button" className="check-back check-delete" disabled={busy} onClick={() => void act(() => stopSharing(report.id))}>Stop sharing</button>
          </div>
        </>
      ) : (
        <>
          <p>Make a link your supervisor can open without an account. You can stop it at any time.</p>
          <button type="button" className="check-back" disabled={busy || share === undefined} onClick={() => void act(() => startSharing(report.id))}>Make a link</button>
        </>
      )}
      {said && <p role="status">{said}</p>}
      {comments.length > 0 && (
        <>
          <h4>Comments ({comments.length})</h4>
          <ul>
            {comments.map((c) => (
              <li key={c.n} className="share-comment">
                <small>Line {number(c.line)}. Name as typed: {c.name}. {c.at.slice(0, 10)}</small>
                <p>{c.text}</p>
                <button type="button" className="check-back" disabled={busy} onClick={() => (asked === c.n ? void act(() => deleteComment(report.id, c.n)) : setAsked(c.n))}>
                  {asked === c.n ? "Delete for good" : "Delete"}
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

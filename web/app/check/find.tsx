"use client";

import { useState } from "react";
import { NOTICE } from "../../lib/decide";
import { findPaper, setDoi, type Match } from "../../lib/record";

type Change = (what: () => Promise<{ ok: boolean; why?: string }>) => Promise<boolean>;

// "Find this paper" for a source without a DOI. Nothing changes until the user says it is the same one.
export default function FindPaper({ report, source, busy, change, after }: { report: string; source: string; busy: boolean; change: Change; after: () => Promise<void> }) {
  const [looking, setLooking] = useState(false);
  const [got, setGot] = useState<{ found: Match[]; why: string | null } | null>(null);

  async function look() {
    setLooking(true);
    const answer = await findPaper(report, source);
    setGot(answer.ok ? answer.data : { found: [], why: answer.why });
    setLooking(false);
  }

  return (
    <div>
      <button type="button" className="check-back" disabled={looking} onClick={() => void look()}>{looking ? "Looking…" : "Find this paper"}</button>
      {got?.why && <p role="alert">{got.why}</p>}
      {got && !got.why && got.found.length === 0 && (
        <p role="status">No paper matched. That doesn’t make the reference wrong: many books, theses and reports are not in Crossref.</p>
      )}
      {got?.found.map((m) => (
        <div key={m.doi} className="check-source">
          <span>{m.title}</span>
          <small>{[m.authors.join(", "), m.year, m.journal].filter(Boolean).join(" · ")}</small>
          <small data-notice={m.notice}>{NOTICE[m.notice]}</small>
          <a href={`https://doi.org/${m.doi}`} target="_blank" rel="noreferrer">{m.doi}</a>
          <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => setDoi(report, source, m.doi)).then((ok) => { if (ok) void after(); })}>Yes, it is this one</button>
        </div>
      ))}
    </div>
  );
}

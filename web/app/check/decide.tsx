"use client";

import { useState } from "react";
import { dropLine, exportText, markUnverified, sharing, sides, unsettled, type Reviewed } from "../../lib/decide";
import { numbers, type Judged, type Record_ } from "../../lib/record";

type Change = (what: () => Promise<{ ok: boolean; why?: string }>) => Promise<boolean>;

// Lines the agents could not settle, with both sides. The user drops them or marks them unverified.
export function Unsettled({ report, busy, change }: { report: Record_; busy: boolean; change: Change }) {
  const lines = unsettled(report), number = numbers(report);
  if (!lines.length) return null;
  const quotes = (claims: Reviewed[]) => claims.map((c) => (
    <blockquote key={c.id}>
      {c.quote ? `“${c.quote}”` : "No quote saved."} ({report.sources.findIndex((s) => s.id === c.source_id) + 1})
      {(c.review?.verdict === "unclear" || c.review?.verdict === "could_not_open") && (
        <small>{c.review.verdict === "unclear" ? "Unclear if it says this" : "The paper could not be opened"}</small>
      )}
    </blockquote>
  ));
  return (
    <>
      <h3>For you to decide ({lines.length})</h3>
      <ul>
        {lines.map((line) => {
          const { own, against } = sides(report, line), shared = sharing(report, line);
          const marked = own.every((c) => c.review?.verdict === "unclear");
          return (
            <li key={line.id} className="check-card">
              <small>Line {number.get(line.id)}</small>
              <p>{line.text}</p>
              <div className="check-source"><b>For</b>{quotes(own)}</div>
              <div className="check-source"><b>Against</b>{against.length ? quotes(against) : <small>No source says the opposite.</small>}</div>
              {shared.length > 0 && !marked && <small>Marking it also changes line {shared.map((l) => number.get(l.id)).join(", ")}, which rests on the same quote.</small>}
              <div className="check-actions">
                <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => dropLine(report.id, line.id, true))}>Drop this line</button>
                {marked
                  ? <small>Marked unverified</small>
                  : <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => markUnverified(report, line))}>Mark unverified</button>}
              </div>
            </li>
          );
        })}
      </ul>
    </>
  );
}

export function Dropped({ report, busy, change }: { report: Record_; busy: boolean; change: Change }) {
  const number = numbers(report), lines = report.lines.filter((l) => l.dropped);
  if (!lines.length) return null;
  return (
    <details className="check-card">
      <summary>Dropped lines ({lines.length})</summary>
      <ul>
        {lines.map((line) => (
          <li key={line.id}>
            <p>Line {number.get(line.id)}: {line.text}</p>
            <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => dropLine(report.id, line.id, false))}>Put it back</button>
          </li>
        ))}
      </ul>
    </details>
  );
}

// Nothing is downloaded until the user has approved what is in it. The caller gives this a new key
// when the text changes, so an approval never covers something the user hasn't seen.
export function Export({ report, standing }: { report: Record_; standing: Judged[] }) {
  const [approved, setApproved] = useState(false);
  const text = exportText(report, standing);
  const open = unsettled(report).length;

  function save() {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([text], { type: "text/plain;charset=utf-8" }));
    link.download = `${report.title.replace(/[^\p{L}\p{N}]+/gu, "-").slice(0, 60) || "report"}.txt`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }

  return (
    <div className="check-card">
      <h3>Export</h3>
      {open > 0 && <p>{open} {open === 1 ? "line is" : "lines are"} still unsettled. The file says so.</p>}
      <details>
        <summary>Read what will be in the file</summary>
        <pre className="check-preview">{text}</pre>
      </details>
      <label className="check-pick">
        <input type="checkbox" checked={approved} onChange={(e) => setApproved(e.target.checked)} />
        <span>I have read this report and approve it</span>
      </label>
      <button type="button" className="check-go" disabled={!approved} onClick={save}>Download</button>
    </div>
  );
}

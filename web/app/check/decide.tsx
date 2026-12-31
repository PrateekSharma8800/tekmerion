"use client";

import { useState } from "react";
import { canMark, dropLine, exportJson, exportMarkdown, exportText, marked, markUnverified, sharing, sides, unsettled, type Entry, type Reviewed } from "../../lib/decide";
import { numbers, type Judged, type Record_ } from "../../lib/record";

type Change = (what: () => Promise<{ ok: boolean; why?: string }>) => Promise<boolean>;

const SAYS: Partial<Record<NonNullable<Reviewed["review"]>["verdict"], string>> = {
  not_supported: "The paper doesn’t say this", unclear: "Unclear if it says this", could_not_open: "The paper could not be opened",
};

// Lines the agents could not settle, with both sides. The user drops them or marks them unverified,
// and a marked one moves out of the list.
export function Unsettled({ report, log, busy, change }: { report: Record_; log: Entry[]; busy: boolean; change: Change }) {
  const number = numbers(report);
  const all = unsettled(report);
  const open = all.filter((l) => !marked(report, l, log)), done = all.filter((l) => marked(report, l, log));
  const quotes = (claims: Reviewed[]) => claims.map((c) => (
    <blockquote key={c.id}>
      {c.quote ? `“${c.quote}”` : "No quote saved."} ({report.sources.findIndex((s) => s.id === c.source_id) + 1})
      {c.review && SAYS[c.review.verdict] && <small>{SAYS[c.review.verdict]}</small>}
    </blockquote>
  ));
  const card = (line: (typeof all)[number], isDone: boolean) => {
    const { own, against } = sides(report, line), shared = sharing(report, line);
    return (
      <li key={line.id} className="check-card">
        <small>Line {number.get(line.id)}{isDone && ": marked unverified"}</small>
        <p>{line.text}</p>
        <div className="check-source"><b>For</b>{quotes(own)}</div>
        <div className="check-source"><b>Against</b>{against.length ? quotes(against) : <small>No source says the opposite.</small>}</div>
        {!isDone && shared.length > 0 && canMark(report, line) && <small>Marking it also changes line {shared.map((l) => number.get(l.id)).join(", ")}, which rests on the same quote.</small>}
        <div className="check-actions">
          <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => dropLine(report.id, line.id, true))}>Drop this line</button>
          {!isDone && canMark(report, line) && <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => markUnverified(report, line))}>Mark unverified</button>}
        </div>
      </li>
    );
  };
  return (
    <>
      {open.length > 0 && (
        <>
          <h3>For you to decide ({open.length})</h3>
          <ul>{open.map((l) => card(l, false))}</ul>
        </>
      )}
      {done.length > 0 && (
        <details className="check-card">
          <summary>Marked unverified ({done.length})</summary>
          <ul>{done.map((l) => card(l, true))}</ul>
        </details>
      )}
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
export function Export({ report, standing, log }: { report: Record_; standing: Judged[]; log: Entry[] }) {
  const [approved, setApproved] = useState(false);
  const text = exportText(report, standing, log);
  const open = unsettled(report).filter((line) => !marked(report, line, log)).length;

  function save(ext: "txt" | "md" | "json") {
    const content = ext === "md" ? exportMarkdown(report, standing, log) : ext === "json" ? exportJson(report, standing, log) : text;
    const mime = ext === "md" ? "text/markdown" : ext === "json" ? "application/json" : "text/plain";
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([content], { type: `${mime};charset=utf-8` }));
    link.download = `${report.title.replace(/[^\p{L}\p{N}]+/gu, "-").slice(0, 60) || "report"}.${ext}`;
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
      <div className="check-actions">
        <button type="button" className="check-go" disabled={!approved} onClick={() => save("txt")}>Download .txt</button>
        <button type="button" className="check-back" disabled={!approved} onClick={() => save("md")}>Markdown</button>
        <button type="button" className="check-back" disabled={!approved} onClick={() => save("json")}>JSON</button>
      </div>
    </div>
  );
}

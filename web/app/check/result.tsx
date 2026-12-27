"use client";

import { useEffect, useState } from "react";
import { getReport, getStanding, looking, summarize, type Notice, type Report, type Row, type Standing, type State } from "../../lib/check";

const STATE: Record<State, string> = {
  stands: "Stands", not_checked: "Not checked", falls: "Falls", check_again: "Look again", no_source: "No source", dropped: "Dropped",
};
const NOTICE: Record<Notice, string> = {
  not_checked: "Not checked", not_found: "DOI not found in Crossref", none_found: "No notice found", corrected: "Corrected",
  concern: "Expression of concern", retracted: "Retracted",
};

export default function Result({ id }: { id: string }) {
  const [got, setGot] = useState<{ report: Report; standing: Standing[] } | null>(null);
  const [why, setWhy] = useState("");
  const [all, setAll] = useState(false);

  // The papers are looked up after the draft is saved: ask again every 2 seconds, for a minute.
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let gone = false;
    const end = Date.now() + 60_000;
    async function look() {
      const [report, standing] = await Promise.all([getReport(id), getStanding(id)]);
      if (gone) return;
      if (!report.ok) return setWhy(report.why);
      if (!standing.ok) return setWhy(standing.why);
      setGot({ report: report.data, standing: standing.data });
      if (looking(report.data) && Date.now() < end) timer = setTimeout(look, 2000);
    }
    void look();
    return () => { gone = true; clearTimeout(timer); };
  }, [id]);

  if (why) return <p className="check-why" role="alert">{why}</p>;
  if (!got) return <p role="status">Reading the report…</p>;

  const { attention, rest, total, unchecked } = summarize(got.report, got.standing);

  return (
    <article className="check-result">
      <h2>{got.report.title}</h2>
      <p className="check-card" role="status">
        <b>{attention.length ? `${attention.length} of ${total} lines need attention.` : "No problem found so far."}</b>{" "}
        {unchecked} of {total} lines were not checked.
      </p>
      <ul>{attention.map((row) => <LineRow key={row.line.id} row={row} report={got.report} />)}</ul>
      {rest.length > 0 && (
        <button type="button" className="check-back" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? "Hide" : "Show"} the other {rest.length} lines
        </button>
      )}
      {all && <ul>{rest.map((row) => <LineRow key={row.line.id} row={row} report={got.report} />)}</ul>}
    </article>
  );
}

// One line, with its quotes and papers one tap away.
function LineRow({ row, report }: { row: Row; report: Report }) {
  return (
    <li className="check-card" data-bad={row.bad}>
      <details>
        <summary>
          <small>Line {row.number}: {STATE[row.state]}</small>
          <span>{row.line.text}</span>
        </summary>
        {row.sources.length === 0 && <p>No paper is cited for this line.</p>}
        {row.sources.map((s) => (
          <div key={s.id} className="check-source">
            {s.url ? <a href={s.url} target="_blank" rel="noreferrer">{s.title}</a> : <span>{s.title}</span>}
            <small data-notice={s.notice}>{NOTICE[s.notice]}</small>
            {report.claims.filter((c) => c.source_id === s.id && c.quote && row.line.claims.includes(c.id)).map((c) => (
              <blockquote key={c.id}>“{c.quote}”</blockquote>
            ))}
          </div>
        ))}
      </details>
    </li>
  );
}

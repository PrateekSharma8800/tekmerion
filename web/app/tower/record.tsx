"use client";

import Link from "next/link";
import { useCallback, useEffect, useState } from "react";
import { looking, type Notice, type State } from "@/lib/check";
import type { Found } from "@/lib/draft";
import { asTower, crossOut, numbers, places, readLeaning, readRecord, readStanding, type Judged, type Leaning, type Record_ } from "@/lib/record";
import { Stage } from "./tower";

const STATE: Record<State, string> = {
  stands: "Stands", not_checked: "Not checked", falls: "Falls", check_again: "Look again", no_source: "No source", dropped: "Dropped",
};
const NOTICE: Record<Notice, [Found["status"], string]> = {
  retracted: ["retracted", "Retracted"], concern: ["concern", "Expression of concern"], corrected: ["corrected", "Corrected, not retracted"],
  none_found: ["none", "No retraction found"], not_found: ["unknown", "DOI not found in Crossref"], not_checked: ["unknown", "Not checked"],
};

type Got = { report: Record_; standing: Judged[]; leaning: Leaning[] };

// The tower of a saved report. Pulling a paper out crosses it out in the record.
export default function RecordTower({ id }: { id: string }) {
  const [got, setGot] = useState<Got | null>(null);
  const [why, setWhy] = useState("");
  const [busy, setBusy] = useState(false);

  const read = useCallback(async () => {
    const [report, standing, leaning] = await Promise.all([readRecord(id), readStanding(id), readLeaning(id)]);
    if (!report.ok) return setWhy(report.why);
    if (!standing.ok) return setWhy(standing.why);
    if (!leaning.ok) return setWhy(leaning.why);
    setWhy("");
    setGot({ report: report.data, standing: standing.data, leaning: leaning.data });
  }, [id]);

  useEffect(() => {
    void Promise.resolve().then(read);
  }, [read]);

  // A draft that was just saved is still being looked up: ask again, for a minute at most.
  const waiting = got !== null && looking(got.report);
  useEffect(() => {
    if (!waiting) return;
    const every = setInterval(() => void read(), 2000);
    const end = setTimeout(() => clearInterval(every), 60_000);
    return () => { clearInterval(every); clearTimeout(end); };
  }, [waiting, read]);

  async function cross(sources: string[], off: boolean) {
    setBusy(true);
    for (const source of sources) {
      const done = await crossOut(id, source, off);
      if (!done.ok) {
        setWhy(done.why);
        break;
      }
    }
    await read();
    setBusy(false);
  }

  if (!got) {
    return why
      ? <p className="tower-say" role="alert">{why} <Link href="/sign-in">Sign in</Link></p>
      : <p role="status">Building your tower…</p>;
  }

  const { report, standing, leaning } = got;
  const tower = asTower(report), number = numbers(report);
  const source = (n: number) => report.sources[n - 1];
  const named = (sourceId: string) => {
    const i = report.sources.findIndex((s) => s.id === sourceId);
    return `(${i + 1}) ${tower.papers.find((p) => p.id === i + 1)?.name ?? report.sources[i]?.title}`;
  };
  const out = new Set(tower.papers.filter((p) => source(p.id).crossed_out).map((p) => p.id));
  const most = leaning[0] && leaning[0].falls.length + leaning[0].check.length ? leaning[0] : null;
  const toggle = (n: number) => { if (!busy) void cross([source(n).id], !source(n).crossed_out); };

  return (
    <section className="tower-result" aria-labelledby="stands-on">
      <h2 id="stands-on">
        {most ? <>{report.title}: it leans most on <em>{named(most.source)}</em>.</> : <>{report.title}: no single paper changes a line.</>}
      </h2>
      {most && <p className="tower-why">Without it, {most.falls.length} would fall and {most.check.length} would need a look.</p>}
      {report.saved_run && <p className="tower-why">A saved run from {report.saved_run.slice(0, 10)}. It is not live.</p>}
      {why && <p className="tower-say" role="alert">{why}</p>}

      {tower.planks.length ? (
        <Stage tower={tower} places={places(report, tower, standing)} out={out} weak={most ? [report.sources.findIndex((s) => s.id === most.source) + 1] : []}
          status={tower.papers.map((p) => ({ status: NOTICE[source(p.id).notice][0] }))} onToggle={toggle} />
      ) : <p className="tower-why">No line here cites a paper, so there is nothing to build.</p>}

      <div className="tower-now">
        <p role="status">{out.size ? <b>{out.size} {out.size === 1 ? "paper" : "papers"} crossed out in your report.</b> : "Tap a paper to cross it out in your report."}</p>
        {out.size > 0 && <button type="button" disabled={busy} onClick={() => void cross([...out].map((n) => source(n).id), false)}>Put everything back</button>}
      </div>

      <div className="tower-lists">
        <div>
          <h3>Your lines</h3>
          <ol>
            {report.lines.filter((l) => !l.dropped).map((line) => {
              const judged = standing.find((s) => s.line === line.id);
              const state = judged?.state ?? "not_checked";
              const claims = report.claims.filter((c) => line.claims.includes(c.id));
              return (
                <li key={line.id} data-state={state}>
                  <b>L{number.get(line.id)}</b>
                  <details>
                    <summary>
                      {line.text}
                      <small>{STATE[state]}{line.rests_on.length > 0 && `. Rests on ${line.rests_on.map((r) => `L${number.get(r)}`).join(", ")}`}</small>
                    </summary>
                    {claims.length === 0 && <p>It cites no paper.</p>}
                    {claims.map((c) => (
                      <p key={c.id}>{c.quote ? <q>{c.quote}</q> : "No quote saved yet."}<small>{named(c.source_id)}</small></p>
                    ))}
                  </details>
                </li>
              );
            })}
          </ol>
        </div>
        <div>
          <h3>Your papers</h3>
          <ul>
            {tower.papers.map((p) => (
              <li key={p.id} data-out={out.has(p.id)} data-status={NOTICE[source(p.id).notice][0]}>
                <b>({p.id})</b>
                <span>{p.text.slice(0, 220)}
                  <small>
                    {NOTICE[source(p.id).notice][1]}
                    {source(p.id).includes.length > 0 && `. Already counts ${source(p.id).includes.map(named).join(", ")}`}
                  </small>
                </span>
              </li>
            ))}
          </ul>
        </div>
      </div>
    </section>
  );
}

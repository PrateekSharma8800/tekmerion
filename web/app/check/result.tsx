"use client";

import { useCallback, useEffect, useState } from "react";
import { count, getChanges, getProof, getRun, getSavedRun, headline, linkOf, looking, summarize, type Changes, type Proof, type Row, type State } from "../../lib/check";
import {
  crossOut, dropSuggestion, papersOf, readIncluded, readRecord, readStanding, repair, setIncludes, setPapers,
  type Included, type Judged, type Record_, type RecordLine,
} from "../../lib/record";
import { exportText, NOTICE, readReviews, type Entry } from "../../lib/decide";
import AddPdf from "./add-pdf";
import { Dropped, Export, Unsettled } from "./decide";
import FindPaper from "./find";
import SharePanel from "./share";

const STATE: Record<State, string> = {
  stands: "Stands", not_checked: "Not checked", falls: "Falls", check_again: "Look again", no_source: "No source", dropped: "Dropped",
};

// Changes one thing in the record, then reads the report again.
type Change = (what: () => Promise<{ ok: boolean; why?: string }>) => Promise<boolean>;

export default function Result({ id }: { id: string }) {
  const [got, setGot] = useState<{ report: Record_; standing: Judged[]; log: Entry[] } | null>(null);
  const [why, setWhy] = useState("");
  const [busy, setBusy] = useState(false);
  const [all, setAll] = useState(false);
  const [changes, setChanges] = useState<Changes | null>(null);
  const [included, setIncluded] = useState<Included | null>(null);
  const [finding, setFinding] = useState("");
  const [searching, setSearching] = useState(false);
  const [waited, setWaited] = useState(false);
  const [proof, setProof] = useState<Proof | null>(null);
  const [proofMsg, setProofMsg] = useState("");

  const read = useCallback(async () => {
    const [report, standing, log] = await Promise.all([readRecord(id), readStanding(id), readReviews(id)]);
    if (!report.ok) return setWhy(report.why);
    if (!standing.ok) return setWhy(standing.why);
    if (!log.ok) return setWhy(log.why);
    setGot({ report: report.data, standing: standing.data, log: log.data });
  }, [id]);

  const askIncluded = useCallback(() => readIncluded(id).then((found) => { if (found.ok) setIncluded(found.data); }), [id]);

  useEffect(() => {
    void Promise.resolve().then(read);
    // These two are slower, and the report doesn't wait for them.
    void getChanges(id).then((since) => since.ok && setChanges(since.data));
    void askIncluded();
  }, [id, read, askIncluded]);

  // The papers are looked up after a draft is saved: ask again every 2 seconds, for a minute.
  const waiting = got !== null && looking(got.report);
  useEffect(() => {
    if (!waiting) return;
    const every = setInterval(() => void read(), 2000);
    const end = setTimeout(() => { clearInterval(every); setWaited(true); }, 60_000);
    return () => { clearInterval(every); clearTimeout(end); };
  }, [waiting, read]);

  const change: Change = async (what) => {
    setBusy(true);
    setWhy("");
    const done = await what();
    if (!done.ok) setWhy(done.why ?? "That didn’t work.");
    await read();
    setBusy(false);
    return done.ok;
  };

  // The agents look for new proof. What they find is saved as a suggestion.
  async function findProof() {
    setSearching(true);
    setFinding("The agents are looking. This can take a few minutes.");
    let job = await repair(id);
    while (job.ok && (job.data.state === "queued" || job.data.state === "working")) {
      await new Promise((r) => setTimeout(r, 3000));
      job = await getRun(job.data.id);
    }
    setFinding(job.ok ? job.data.message ?? "Done." : job.why);
    setSearching(false);
    await read();
  }

  async function downloadSavedRun() {
    const got = await getSavedRun(id);
    if (!got.ok) return setWhy(got.why);
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([JSON.stringify(got.data, null, 2)], { type: "application/json;charset=utf-8" }));
    const name = report.title.replace(/[^\p{L}\p{N}]+/gu, "-").slice(0, 60) || "report";
    link.download = `${name}.saved-run.json`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }

  async function checkProof() {
    setProofMsg("Computing hash chain…");
    const got = await getProof(id);
    if (!got.ok) {
      setProof(null);
      setProofMsg(got.why);
      return;
    }
    setProof(got.data);
    setProofMsg("");
  }

  if (!got) return why ? <p className="check-why" role="alert">{why}</p> : <p role="status">Reading the report…</p>;

  const { report, standing } = got;
  const { attention, rest, total, unchecked } = summarize(report, standing);
  const top = headline(report, attention.length, total, waited);
  const rows = all ? [...attention, ...rest].sort((a, b) => a.number - b.number) : attention;
  const named = (source: string) => `(${report.sources.findIndex((s) => s.id === source) + 1})`;
  const includesOf = (source: string) => report.sources.find((s) => s.id === source)?.includes ?? [];
  const may = included?.suggestions.filter((g) => !includesOf(g.source).includes(g.includes)) ?? [];

  return (
    <article className="check-result">
      <h2>{report.title}</h2>
      {report.saved_run && <p className="check-card">A saved run from {report.saved_run.slice(0, 10)}. It is not live.</p>}
      <a href={`/tower#report=${encodeURIComponent(id)}`}>Open as a tower</a>
      <a href={`#steps=${encodeURIComponent(id)}`}>Watch how it was made</a>
      <div className="check-actions">
        <button type="button" className="check-back" onClick={() => void downloadSavedRun()}>Download saved run</button>
        <button type="button" className="check-back" onClick={() => void checkProof()}>Verify log hash</button>
      </div>
      {proofMsg && <p role="status">{proofMsg}</p>}
      {proof && (
        <p className="check-card" role="status">
          <small>{proof.algorithm} · {proof.rows} rows</small><br />
          <code>{proof.root}</code>
        </p>
      )}
      <p className="check-card" role="status">
        <b>{top.first}</b>{" "}
        {unchecked} of {count(total, "line")} {unchecked === 1 ? "was" : "were"} not checked. {top.more.join(" ")}
      </p>
      {why && <p className="check-why" role="alert">{why}</p>}
      {changes && <Since changes={changes} report={report} />}

      <Unsettled report={report} log={got.log} busy={busy} change={change} />

      <div className="check-tabs" role="group" aria-label="Which lines">
        {[false, true].map((whole) => (
          <button key={String(whole)} type="button" aria-pressed={all === whole} onClick={() => setAll(whole)}>
            {whole ? `Whole report (${total})` : `Needs attention (${attention.length})`}
          </button>
        ))}
      </div>
      {rows.length === 0 && <p>Nothing here. Open the whole report to read every line.</p>}
      <ul>{rows.map((row) => <LineRow key={row.line.id} row={row} report={report} named={named} busy={busy} change={change} read={read} />)}</ul>

      {attention.some((r) => r.state === "falls") && (
        <div className="check-card">
          <button type="button" className="check-back" disabled={searching} onClick={() => void findProof()}>Find new proof for fallen lines</button>
          {finding && <p role="status">{finding}</p>}
        </div>
      )}

      <Dropped report={report} busy={busy} change={change} />

      <h3>Sources</h3>
      <ul>
        {report.sources.map((s) => (
          <li key={s.id} className="check-card">
            <div className="check-source-name" data-off={s.crossed_out}>
              <b>{named(s.id)}</b> {linkOf(s) ? <a href={linkOf(s)!} target="_blank" rel="noreferrer">{s.title}</a> : <span>{s.title}</span>}
              <small data-notice={s.notice}>{NOTICE[s.notice]}{s.includes.length > 0 && `. Already counts ${s.includes.map(named).join(" ")}`}</small>
            </div>
            <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => crossOut(id, s.id, !s.crossed_out))}>
              {s.crossed_out ? "Bring back" : "Cross out"}
            </button>
            {!s.doi && <FindPaper report={id} source={s.id} busy={busy} change={change} after={askIncluded} />}
          </li>
        ))}
      </ul>

      {included && (may.length > 0 || included.unchecked.length > 0) && (
        <div className="check-card">
          {may.map((g) => (
            <p key={g.source + g.includes}>
              {named(g.source)} may already count {named(g.includes)}. Did it?{" "}
              <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => setIncludes(id, g.source, [...includesOf(g.source), g.includes]))}>Yes, it did</button>
            </p>
          ))}
          {included.unchecked.map((u) => <small key={u.source}>{named(u.source)} could not be checked for this: {u.why}</small>)}
        </div>
      )}

      <SharePanel report={report} />

      <Export key={exportText(report, standing, got.log)} report={report} standing={standing} log={got.log} />
    </article>
  );
}

// What this version changed, compared with the one before it.
function Since({ changes, report }: { changes: Changes; report: Record_ }) {
  const number = (id: string) => report.lines.findIndex((l) => l.id === id) + 1;
  const all = changes.lines.length + changes.lines_gone.length + changes.sources_new.length + changes.sources_gone.length;
  return (
    <details className="check-card">
      <summary>{all ? `${count(all, "change")} since the last version` : "No changes since the last version"}</summary>
      <ul>
        {changes.lines.map((c) => (
          <li key={c.line}>
            Line {number(c.line)}: {c.words === "new" ? "new" : c.words === "changed" ? "new words" : c.moved ? "moved" : "same words"}{c.words === "changed" && c.moved && ", moved"}
            {c.state_before && c.state_before !== c.state ? `, was “${STATE[c.state_before]}”, now “${STATE[c.state]}”` : `, ${STATE[c.state]}`}
          </li>
        ))}
        {changes.lines_gone.map((l) => <li key={l.id}>Removed line: {l.text}</li>)}
        {changes.sources_new.map((id) => <li key={id}>New paper: {report.sources.find((s) => s.id === id)?.title}</li>)}
        {changes.sources_gone.map((s) => <li key={s.id}>Removed paper: {s.text}</li>)}
      </ul>
    </details>
  );
}

// One line: what it says, what it rests on with the exact quotes, and the new wording if there is one.
function LineRow({ row, report, named, busy, change, read }: {
  row: Row;
  report: Record_;
  named: (source: string) => string;
  busy: boolean;
  change: Change;
  read: () => Promise<void>;
}) {
  const [editing, setEditing] = useState(false);
  const [copied, setCopied] = useState("");
  const line = row.line as RecordLine;
  const has = papersOf(report, line);
  const number = (id: string) => report.lines.findIndex((l) => l.id === id) + 1;
  const suggestion = line.suggestion;

  const copy = (text: string) => navigator.clipboard.writeText(text).then(
    () => setCopied("Copied. Paste it into your draft."),
    () => setCopied("Couldn’t copy. Select the words above."),
  );

  return (
    <li className="check-card" data-bad={row.bad}>
      <small>Line {row.number}: {STATE[row.state]}</small>
      <p>{line.text} {has.map(named).join(" ")}</p>
      {/* What was found is said here, before anything is opened. */}
      {report.sources.filter((s) => has.includes(s.id) && (s.notice === "retracted" || s.notice === "concern")).map((s) => (
        <p key={s.id} className="check-flag" data-off={s.crossed_out}>
          {s.notice === "retracted" ? "Retracted paper" : "Paper with an expression of concern"}: {named(s.id)}{s.crossed_out && ", which you crossed out"}
        </p>
      ))}
      {has.length === 0 && <small>No paper is cited for this line.</small>}
      {line.rests_on.length > 0 && <small>Rests on line {line.rests_on.map(number).join(", ")}</small>}

      {row.state === "not_checked" && !report.saved_run && report.sources.filter((s) => has.includes(s.id) && !s.crossed_out).map((s) => (
        <AddPdf key={s.id} report={report.id} source={s.id} name={named(s.id)} read={read} />
      ))}

      <details>
        <summary>{has.length ? "Sources and quotes" : "Choose its sources"}</summary>
        {report.sources.filter((s) => has.includes(s.id)).map((s) => {
          const quotes = report.claims.filter((c) => c.source_id === s.id && c.quote && line.claims.includes(c.id));
          return (
            <div key={s.id} className="check-source" data-off={s.crossed_out}>
              <span>{named(s.id)} {linkOf(s) ? <a href={linkOf(s)!} target="_blank" rel="noreferrer">{s.title}</a> : s.title}</span>
              <small data-notice={s.notice}>{NOTICE[s.notice]}{s.crossed_out && ", crossed out"}</small>
              {quotes.length ? quotes.map((c) => <blockquote key={c.id}>“{c.quote}”</blockquote>) : <small>No quote saved yet.</small>}
            </div>
          );
        })}
        {editing ? (
          <form onSubmit={(e) => {
            e.preventDefault();
            const picked = new FormData(e.currentTarget).getAll("paper").map(String);
            void change(() => setPapers(report, line, picked)).then((ok) => ok && setEditing(false));
          }}>
            <fieldset>
              <legend>Which papers does this line rest on?</legend>
              {report.sources.map((s) => (
                <label key={s.id} className="check-pick">
                  <input type="checkbox" name="paper" value={s.id} defaultChecked={has.includes(s.id)} />
                  <span>{named(s.id)} {s.title}</span>
                </label>
              ))}
            </fieldset>
            <div className="check-actions">
              <button type="submit" className="check-back" disabled={busy}>Save</button>
              <button type="button" className="check-back" onClick={() => setEditing(false)}>Cancel</button>
            </div>
          </form>
        ) : (
          report.sources.length > 0 && <button type="button" className="check-back" onClick={() => setEditing(true)}>Change its sources</button>
        )}
      </details>

      {suggestion && (
        <div className="check-source">
          <b>Suggested new line</b>
          <p>{suggestion.text}</p>
          {report.claims.filter((c) => suggestion.claims.includes(c.id)).map((c) => (
            <blockquote key={c.id}>“{c.quote}” {named(c.source_id)}</blockquote>
          ))}
          <div className="check-actions">
            <button type="button" className="check-back" onClick={() => void copy(suggestion.text)}>Copy new line</button>
            <button type="button" className="check-back" disabled={busy} onClick={() => void change(() => dropSuggestion(report.id, line.id))}>Keep my line</button>
          </div>
          {copied && <small role="status">{copied}</small>}
        </div>
      )}
    </li>
  );
}

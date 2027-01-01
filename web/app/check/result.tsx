"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { count, getChanges, getProof, getRun, getSavedRun, headline, linkOf, listRuns, looking, resume, summarize, type Changes, type Job, type Proof, type Row, type SecondFound, type SecondLine, type State } from "../../lib/check";
import {
  addClaimLink, checkDraft, crossOut, dropSuggestion, findSecond, hasCheckAttempt, isSinglePaper, mergeSecond,
  papersOf, readIncluded, readRecord, readStanding, repair, setIncludes, setPapers,
  type Included, type Judged, type Record_, type RecordLine,
} from "../../lib/record";
import { exportText, NOTICE, readReviews, type Entry } from "../../lib/decide";
import { sentence } from "../../lib/pdf";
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
  const [checkJob, setCheckJob] = useState<Job | null>(null);
  const [checking, setChecking] = useState(false);
  const [checkMsg, setCheckMsg] = useState("");
  const [checkErr, setCheckErr] = useState("");
  const [secondJob, setSecondJob] = useState<Job | null>(null);
  const [secondFound, setSecondFound] = useState<SecondFound | null>(null);
  const [seconding, setSeconding] = useState(false);
  const [secondMsg, setSecondMsg] = useState("");
  const [secondErr, setSecondErr] = useState("");
  const [checkAttempted, setCheckAttempted] = useState(false);
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  const read = useCallback(async () => {
    const [report, standing, log, runs] = await Promise.all([readRecord(id), readStanding(id), readReviews(id), listRuns()]);
    if (!alive.current) return;
    if (!report.ok) return setWhy(report.why);
    if (!standing.ok) return setWhy(standing.why);
    if (!log.ok) return setWhy(log.why);
    setGot({ report: report.data, standing: standing.data, log: log.data });
    if (runs.ok) {
      setCheckAttempted(hasCheckAttempt(runs.data, id, report.data));
      const latestCheck = runs.data.find((j) => j.report === id && j.kind === "check") ?? null;
      const latestSecond = runs.data.find((j) => j.report === id && j.kind === "second") ?? null;
      setCheckJob(latestCheck);
      setSecondJob(latestSecond);
      setSecondFound(mergeSecond(runs.data, id));
    } else {
      setCheckAttempted((prev) => prev || hasCheckAttempt([], id, report.data));
    }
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

  async function pollJob(start: Job, onTick: (j: Job) => void): Promise<{ ok: true; job: Job } | { ok: false; why: string }> {
    let job = start;
    onTick(job);
    while (alive.current && (job.state === "queued" || job.state === "working")) {
      await new Promise((r) => setTimeout(r, 3000));
      if (!alive.current) return { ok: true, job };
      const next = await getRun(job.id);
      if (!next.ok) return { ok: false, why: next.why };
      job = next.data;
      onTick(job);
    }
    return { ok: true, job };
  }

  async function runCheck(resumeId?: string) {
    setChecking(true);
    setCheckErr("");
    setCheckMsg("Checking your draft against its papers. This can take a few minutes.");
    const started = resumeId ? await resume(resumeId) : await checkDraft(id);
    if (!alive.current) return;
    if (!started.ok) {
      setCheckErr(sentence(started.why));
      setCheckMsg("");
      setChecking(false);
      return;
    }
    setCheckAttempted(true);
    const done = await pollJob(started.data, (j) => {
      if (!alive.current) return;
      setCheckJob(j);
      if (j.message) setCheckMsg(sentence(j.message));
    });
    if (!alive.current) return;
    if (!done.ok) {
      setCheckErr(sentence(done.why));
      setCheckMsg("");
    } else if (done.job.state === "done") {
      setCheckMsg(done.job.message ? sentence(done.job.message) : "Draft check finished.");
    } else {
      setCheckErr(done.job.message ? sentence(done.job.message) : "The draft check stopped.");
      setCheckMsg("");
    }
    setChecking(false);
    await read();
  }

  async function runSecond() {
    setSeconding(true);
    setSecondErr("");
    setSecondMsg("Looking for a second paper. This can take a few minutes.");
    const started = await findSecond(id);
    if (!alive.current) return;
    if (!started.ok) {
      setSecondErr(sentence(started.why));
      setSecondMsg("");
      setSeconding(false);
      return;
    }
    const done = await pollJob(started.data, (j) => {
      if (!alive.current) return;
      setSecondJob(j);
      if (j.message) setSecondMsg(sentence(j.message));
    });
    if (!alive.current) return;
    if (!done.ok) {
      setSecondErr(sentence(done.why));
      setSecondMsg("");
    } else if (done.job.state === "done") {
      setSecondMsg(done.job.message ? sentence(done.job.message) : "Second-paper search finished.");
    } else {
      setSecondErr(done.job.message ? sentence(done.job.message) : "The second-paper search stopped.");
      setSecondMsg("");
    }
    setSeconding(false);
    await read();
  }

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
  const standingByLine = new Map(standing.map((s) => [s.line, s]));
  const secondByLine = new Map((secondFound?.lines ?? []).map((s) => [s.line, s]));
  const secondLeft = secondFound?.left ?? [];
  const canCheckDraft = report.kind === "draft" && !report.saved_run;
  const checkStopped = Boolean(checkJob && ["paused", "failed", "needs_user"].includes(checkJob.state));
  const showCheckCard = canCheckDraft && (unchecked > 0 || checking || Boolean(checkMsg) || Boolean(checkErr) || Boolean(checkJob));
  const hasSinglePaperStanding = !report.saved_run && [...attention, ...rest].some((r) => r.state === "stands" && isSinglePaper(report, standingByLine.get(r.line.id)));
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
      {showCheckCard && (
        <div className="check-card">
          <div className="check-actions">
            <button type="button" className="check-back" disabled={checking || seconding || searching} onClick={() => void runCheck()}>
              {checking ? "Checking draft…" : "Check draft against papers"}
            </button>
            {checkStopped && !checking && checkJob && (
              <button type="button" className="check-back" disabled={seconding || searching} onClick={() => void runCheck(checkJob.id)}>
                Carry on
              </button>
            )}
          </div>
          {checkMsg && <p role="status">{checkMsg}</p>}
          {checkErr && <p className="check-why" role="alert">{checkErr}</p>}
          {!checkMsg && !checkErr && checkJob?.message && <p role="status">{sentence(checkJob.message)}</p>}
        </div>
      )}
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
      <ul>{rows.map((row) => (
        <LineRow
          key={row.line.id}
          row={row}
          report={report}
          judged={standingByLine.get(row.line.id)}
          named={named}
          busy={busy}
          change={change}
          read={read}
          checkAttempted={checkAttempted}
          secondEntry={secondByLine.get(row.line.id)}
          secondLeft={secondLeft}
          seconding={seconding}
          secondDisabled={seconding || checking || searching}
          onFindSecond={() => void runSecond()}
        />
      ))}</ul>

      {(hasSinglePaperStanding || secondMsg || secondErr || secondLeft.length > 0 || Boolean(secondJob?.message)) && !report.saved_run && (
        <div className="check-card">
          <div className="check-actions">
            {hasSinglePaperStanding && (
              <button type="button" className="check-back" disabled={seconding || checking || searching} onClick={() => void runSecond()}>
                {seconding ? "Searching…" : secondLeft.length > 0 ? "Search remaining single-paper lines" : "Find a second paper"}
              </button>
            )}
            {secondLeft.length > 0 && <small>{count(secondLeft.length, "more single-paper line")} left to search.</small>}
          </div>
          {secondMsg && <p role="status">{secondMsg}</p>}
          {secondErr && <p className="check-why" role="alert">{secondErr}</p>}
          {!secondMsg && !secondErr && secondJob?.message && <p role="status">{sentence(secondJob.message)}</p>}
        </div>
      )}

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
function LineRow({ row, report, judged, named, busy, change, read, checkAttempted, secondEntry, secondLeft, seconding, secondDisabled, onFindSecond }: {
  row: Row;
  report: Record_;
  judged: Judged | undefined;
  named: (source: string) => string;
  busy: boolean;
  change: Change;
  read: () => Promise<void>;
  checkAttempted: boolean;
  secondEntry: SecondLine | undefined;
  secondLeft: string[];
  seconding: boolean;
  secondDisabled: boolean;
  onFindSecond: () => void;
}) {
  const [editing, setEditing] = useState(false);
  const [copied, setCopied] = useState("");
  const line = row.line as RecordLine;
  const has = papersOf(report, line);
  const number = (id: string) => report.lines.findIndex((l) => l.id === id) + 1;
  const suggestion = line.suggestion;
  const singleStanding = !report.saved_run && row.state === "stands" && isSinglePaper(report, judged);

  const copy = (text: string) => navigator.clipboard.writeText(text).then(
    () => setCopied("Copied. Paste it into your draft."),
    () => setCopied("Couldn’t copy. Select the words above."),
  );

  const renderSecondClaims = (ids: string[], label: string, against: boolean) => ids.map((claimId) => {
    const claim = report.claims.find((c) => c.id === claimId);
    const source = claim ? report.sources.find((s) => s.id === claim.source_id) : undefined;
    const already = line.claims.includes(claimId);
    return (
      <div key={claimId} className="check-source">
        <small className={against ? "check-flag" : undefined}>{label}: {source ? `${named(source.id)} ` : ""}{source && linkOf(source) ? <a href={linkOf(source)!} target="_blank" rel="noreferrer">{source.title}</a> : source?.title ?? claimId}</small>
        {claim?.quote && <blockquote>“{claim.quote}”</blockquote>}
        <div className="check-actions">
          <button type="button" className="check-back" disabled={busy || already} onClick={() => void change(() => addClaimLink(report, line, claimId))}>
            {already ? "Added to this line" : "Add to this line"}
          </button>
        </div>
      </div>
    );
  });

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

      {checkAttempted && row.state === "not_checked" && !report.saved_run && report.sources.filter((s) => has.includes(s.id) && !s.crossed_out).map((s) => (
        <AddPdf key={s.id} report={report.id} source={s.id} name={named(s.id)} read={read} />
      ))}

      {singleStanding && (
        <div className="check-actions">
          <button type="button" className="check-back" disabled={secondDisabled} onClick={onFindSecond}>
            {seconding ? "Searching…" : "Find a second paper"}
          </button>
          {secondLeft.length > 0 && <small>{secondLeft.length} left</small>}
        </div>
      )}

      {secondEntry && (
        <div className="check-source">
          {secondEntry.backs.length === 0 && secondEntry.against.length === 0 && (
            <small>No second paper found yet for this line.</small>
          )}
          {renderSecondClaims(secondEntry.backs, "Backs this line", false)}
          {renderSecondClaims(secondEntry.against, "Disagrees with this line", true)}
        </div>
      )}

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

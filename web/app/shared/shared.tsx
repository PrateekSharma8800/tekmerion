"use client";

import Link from "next/link";
import { useCallback, useEffect, useState, type FormEvent } from "react";
import { linkOf, summarize, type Row, type State } from "../../lib/check";
import { NOTICE } from "../../lib/decide";
import { papersOf, type RecordLine } from "../../lib/record";
import { addComment, MAX_COMMENT, MAX_NAME, openShared, type Comment, type Shared as Got } from "../../lib/share";
import { ThemeButton } from "../sentry/ui";

const STATE: Record<State, string> = {
  stands: "Stands", not_checked: "Not checked", falls: "Falls", check_again: "Look again", no_source: "No source", dropped: "Dropped",
};

// The supervisor's page. It reads and comments, and has no button that changes the report.
export default function Shared() {
  const [key, setKey] = useState<string | null>(null);

  useEffect(() => {
    const read = () => setKey(location.hash.slice(1));
    read();
    addEventListener("hashchange", read);
    return () => removeEventListener("hashchange", read);
  }, []);

  return (
    <div className="sx check">
      <header>
        <h1><Link href="/">Tekmerion</Link></h1>
        <ThemeButton />
      </header>
      <main>
        {key === "" && <p className="check-card">This page opens a report from a link. Ask the student to send it again.</p>}
        {key === null ? <p role="status">Opening…</p> : key && <Report key={key} shareKey={key} />}
      </main>
    </div>
  );
}

function Report({ shareKey }: { shareKey: string }) {
  const [got, setGot] = useState<Got | null>(null);
  const [why, setWhy] = useState("");
  const [name, setName] = useState("");

  const read = useCallback(async () => {
    const answer = await openShared(shareKey);
    if (answer.ok) setGot(answer.data);
    // A link that was stopped must not keep showing the report.
    else setGot(null);
    setWhy(answer.ok ? "" : answer.why);
  }, [shareKey]);

  useEffect(() => void Promise.resolve().then(read), [read]);

  if (!got) {
    return why ? (
      <div className="check-card">
        <p className="check-why" role="alert">This report couldn’t be opened. The link may have been stopped. ({why})</p>
        <button type="button" className="check-back" onClick={() => { setWhy(""); void read(); }}>Try again</button>
      </div>
    ) : <p role="status">Reading the report…</p>;
  }

  const { report, standing, comments } = got;
  const { attention, rest, total, unchecked } = summarize(report, standing);
  const dropped: Row[] = report.lines.flatMap((line, i) =>
    standing.some((s) => s.line === line.id && s.state === "dropped") ? [{ line, number: i + 1, state: "dropped" as const, sources: [], flagged: [], bad: false }] : []);
  const rows = [...attention, ...rest, ...dropped].sort((a, b) => a.number - b.number);
  const named = (source: string) => `(${report.sources.findIndex((s) => s.id === source) + 1})`;

  return (
    <article className="check-result">
      <h2>{report.title}</h2>
      {report.saved_run && <p className="check-card">A saved run from {report.saved_run.slice(0, 10)}. It is not live.</p>}
      <p className="check-card">
        <b>{attention.length ? `${attention.length} of ${total} lines need attention.` : "No problem found so far."}</b>{" "}
        {unchecked} of {total} lines were not checked. You can read and comment, but not change anything.
      </p>
      <ul>
        {rows.map((row) => {
          const line = row.line as RecordLine;
          const has = papersOf(report, line);
          return (
            <li key={line.id} className="check-card" data-bad={row.bad}>
              <small>Line {row.number}: {STATE[row.state]}</small>
              <p>{line.text} {has.map(named).join(" ")}</p>
              <details>
                <summary>{has.length ? "Sources and quotes" : "No paper is cited"}</summary>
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
              </details>
              <Comments shareKey={shareKey} line={line.id} number={row.number} written={comments.filter((c) => c.line === line.id)} name={name} onName={setName} read={read} />
            </li>
          );
        })}
      </ul>
    </article>
  );
}

function Comments({ shareKey, line, number, written, name, onName, read }: {
  shareKey: string;
  line: string;
  number: number;
  written: Comment[];
  name: string;
  onName: (name: string) => void;
  read: () => Promise<void>;
}) {
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [why, setWhy] = useState("");

  async function send(event: FormEvent) {
    event.preventDefault();
    if (!name.trim() || !text.trim()) return setWhy("Write your name and a comment.");
    setSending(true);
    setWhy("");
    const done = await addComment(shareKey, line, name, text);
    if (done.ok) {
      setText("");
      await read();
    } else setWhy(done.why);
    setSending(false);
  }

  return (
    <>
      {written.map((c) => (
        <div key={c.n} className="check-source">
          <small>Name as typed: {c.name}. {c.at.slice(0, 10)}</small>
          <span>{c.text}</span>
        </div>
      ))}
      <details>
        <summary>Comment on line {number}</summary>
        <form onSubmit={send}>
          <label>Your name<input value={name} maxLength={MAX_NAME} onChange={(e) => onName(e.target.value)} /></label>
          <label>Comment<textarea rows={3} value={text} maxLength={MAX_COMMENT} onChange={(e) => setText(e.target.value)} /></label>
          {why && <p className="check-why" role="alert">{why}</p>}
          <button type="submit" className="check-back" disabled={sending}>{sending ? "Sending…" : "Send"}</button>
        </form>
      </details>
    </>
  );
}

"use client";

import Link from "next/link";
import { useEffect, useState, type FormEvent } from "react";
import { getSession, type Session } from "../../lib/account";
import { approve, ask, getRun, NO_ANSWER, resume, saveFile, saveText, type Job } from "../../lib/check";
import { ThemeButton } from "../sentry/ui";
import Mine from "./mine";
import Result from "./result";

// Two ways in, a draft or a question. Both end at the same report. The address keeps what is open
// after the #, so a reload doesn't lose it.
type Open = { report: string } | { run: string } | { newer: string } | null;

const fromHash = (): Open => {
  const [key, id] = location.hash.slice(1).split("=");
  if (!id) return null;
  return key === "report" ? { report: id } : key === "run" ? { run: id } : key === "new" ? { newer: id } : null;
};

export default function Check() {
  const [session, setSession] = useState<Session | null>(null);
  const [open, setOpen] = useState<Open>(null);

  useEffect(() => {
    const read = () => setOpen(fromHash());
    void getSession().then((s) => { setSession(s); read(); });
    addEventListener("hashchange", read);
    return () => removeEventListener("hashchange", read);
  }, []);

  const go = (hash: string) => { location.hash = hash; };

  return (
    <div className="sx check">
      <header>
        <h1><Link href="/">Tekmerion</Link></h1>
        <ThemeButton />
      </header>
      <main>
        {!session && <p role="status">Checking…</p>}
        {session?.state === "unavailable" && <p role="alert">{NO_ANSWER}</p>}
        {session?.state === "out" && (
          <p className="check-card">Sign in to check a draft, so only you can see it. <Link href="/sign-in">Sign in</Link></p>
        )}
        {session?.state === "in" && (
          <>
            {open && <button type="button" className="check-back" onClick={() => go("")}>← Check something else</button>}
            {!open && <><Start go={go} /><Mine /></>}
            {open && "newer" in open && <Start key={open.newer} go={go} replaces={open.newer} />}
            {open && "report" in open && <Result key={open.report} id={open.report} />}
            {open && "run" in open && <Run key={open.run} id={open.run} go={go} />}
          </>
        )}
      </main>
    </div>
  );
}

function Start({ go, replaces }: { go: (hash: string) => void; replaces?: string }) {
  const [asking, setAsking] = useState(false);
  const [sending, setSending] = useState(false);
  const [why, setWhy] = useState("");

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const word = (name: string) => String(form.get(name) ?? "").trim();
    const file = form.get("file");
    const chosen = file instanceof File && file.size ? file : null;
    if (!asking && !chosen && !word("text")) return setWhy("Paste your draft, or choose a file.");
    if (asking && !word("question")) return setWhy("Type your question.");
    setSending(true);
    setWhy("");
    const got = asking ? await ask(word("question"))
      : chosen ? await saveFile(chosen, replaces)
      : await saveText(word("title") || "My draft", word("text"), replaces);
    setSending(false);
    if (!got.ok) return setWhy(got.why);
    go(`${asking ? "run" : "report"}=${got.data.id}`);
  }

  return (
    <>
      {replaces ? <h2>Add a new version</h2> : <div className="check-tabs" role="group" aria-label="What to check">
        {[false, true].map((question) => (
          <button key={String(question)} type="button" aria-pressed={asking === question} onClick={() => { setAsking(question); setWhy(""); }}>
            {question ? "Ask a question" : "Check a draft"}
          </button>
        ))}
      </div>}
      <form className="check-card" onSubmit={submit}>
        {asking ? (
          <label>Your question<textarea name="question" rows={3} placeholder="Does using AI help students learn?" /></label>
        ) : (
          <>
            <label>Title, if you like<input name="title" /></label>
            <label>Your draft, with its list of references<textarea name="text" rows={10} maxLength={500000} /></label>
            <label>Or a Word or PDF file, up to 10 MB<input name="file" type="file" accept=".docx,.pdf" /></label>
          </>
        )}
        {why && <p className="check-why" role="alert">{why}</p>}
        <button type="submit" className="check-go" disabled={sending}>{sending ? "One moment…" : asking ? "Make a plan" : "Check it"}</button>
      </form>
    </>
  );
}

// The agents at work on a question, until there is a report.
function Run({ id, go }: { id: string; go: (hash: string) => void }) {
  const [job, setJob] = useState<Job | null>(null);
  const [why, setWhy] = useState("");
  const [round, setRound] = useState(0);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let gone = false;
    async function look() {
      const got = await getRun(id);
      if (gone) return;
      if (!got.ok) return setWhy(got.why);
      setWhy("");
      setJob(got.data);
      if (got.data.state === "done" && got.data.report) go(`report=${got.data.report}`);
      else if (got.data.state === "queued" || got.data.state === "working") timer = setTimeout(look, 3000);
    }
    void look();
    return () => { gone = true; clearTimeout(timer); };
  }, [id, go, round]);

  async function act(what: Promise<{ ok: boolean; why?: string }>) {
    const got = await what;
    if (got.ok) setRound((n) => n + 1);
    else setWhy(got.why ?? NO_ANSWER);
  }

  const plan = job?.state === "needs_user" && job.run?.state === "awaiting_approval" ? job.run.plan : null;
  const stopped = job && !plan && ["needs_user", "paused", "failed"].includes(job.state);

  return (
    <div className="check-card">
      {why && <p className="check-why" role="alert">{why}</p>}
      {(!job || job.state === "queued" || job.state === "working") && !why && <p role="status">The agents are working. This can take a few minutes.</p>}
      {plan && (
        <form onSubmit={(e) => {
          e.preventDefault();
          const lines = String(new FormData(e.currentTarget).get("plan")).split("\n").map((l) => l.trim()).filter(Boolean);
          void act(approve(id, lines));
        }}>
          <label>The plan, one search on each line. Change it if you like.<textarea name="plan" rows={6} defaultValue={plan.join("\n")} /></label>
          <button type="submit" className="check-go">Start searching</button>
        </form>
      )}
      {stopped && (
        <>
          <p role="alert">{job.message ?? "The run stopped."}</p>
          <button type="button" className="check-go" onClick={() => void act(resume(id))}>Try again</button>
        </>
      )}
    </div>
  );
}

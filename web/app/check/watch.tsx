"use client";

import { useEffect, useState } from "react";
import { getReport } from "../../lib/check";
import { fromLog, readLog, type Step } from "../../lib/watch";

// Who is working and on what, step by step. A live run follows the newest step until the user picks one.
// `live` is for a run on screen now, and `working` only while its job is queued or working.
export function Steps({ steps, live, working }: { steps: Step[]; live?: boolean; working?: boolean }) {
  const [picked, setPicked] = useState<number | null>(null);
  const [playing, setPlaying] = useState(false);
  const last = steps.length - 1;
  const at = Math.min(picked ?? (live ? last : 0), last);

  useEffect(() => {
    if (!playing || at >= last) return;
    const timer = setTimeout(() => {
      setPicked(at + 1);
      if (at + 1 >= last) setPlaying(false);
    }, 1900);
    return () => clearTimeout(timer);
  }, [playing, at, last]);

  if (!steps.length) return null;
  const now = steps[at];
  const agents = [...new Set(steps.flatMap((s) => s.who))];
  // Only the newest step of a running job is happening now. Anything else is over, or waiting.
  const doing = !live || at < last ? "Did this step" : working ? "Working" : "Waiting";

  return (
    <section className="watch" aria-label="What the agents did">
      <div className="check-card" data-alarm={now.alarm} role="status">
        <b>{now.who.join(" + ") || "Run finished"}</b>
        <p>{now.headline}</p>
        {now.items.length > 0 && <ul>{now.items.map((item) => <li key={item}>{item}</li>)}</ul>}
      </div>
      <ul className="watch-agents" aria-label="Agents">
        {agents.map((a) => <li key={a} data-on={now.who.includes(a)}>{a}<small>{now.who.includes(a) ? doing : "Idle"}</small></li>)}
      </ul>
      {last > 0 && (
        <div className="watch-play">
          <button type="button" className="check-back" onClick={() => { if (!playing && at >= last) setPicked(0); setPlaying(!playing); }}>
            {playing && at < last ? "Pause" : "Play"}
          </button>
          <input type="range" min={0} max={last} value={at} aria-label="Move through the steps" onChange={(e) => { setPlaying(false); setPicked(Number(e.target.value)); }} />
          <small>Step {at + 1} of {steps.length}</small>
        </div>
      )}
    </section>
  );
}

// How a saved report was made, played from its log.
export default function Watch({ id }: { id: string }) {
  const [got, setGot] = useState<{ steps: Step[]; title: string; saved: string | null } | null>(null);
  const [why, setWhy] = useState("");

  useEffect(() => {
    void Promise.all([readLog(id), getReport(id)]).then(([log, report]) => {
      if (!log.ok) return setWhy(log.why);
      if (!report.ok) return setWhy(report.why);
      setGot({ steps: fromLog(log.data), title: report.data.title, saved: (report.data as { saved_run?: string | null }).saved_run ?? null });
    });
  }, [id]);

  if (why) return <p className="check-why" role="alert">{why}</p>;
  if (!got) return <p role="status">Reading what happened…</p>;
  return (
    <div className="check-result">
      <h2>{got.title}</h2>
      {got.saved && <p className="check-card">A saved run from {got.saved.slice(0, 10)}. It is not live.</p>}
      <Steps steps={got.steps} />
      <a href={`#report=${encodeURIComponent(id)}`}>See the report</a>
    </div>
  );
}

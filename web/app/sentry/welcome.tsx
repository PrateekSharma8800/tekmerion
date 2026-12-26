"use client";

import Link from "next/link";
import type { CSSProperties } from "react";
import { toggleSource } from "@/lib/crossed";
import { GLOWS, Lamp } from "./control";
import { lineNumber, sourceById, STATE_ICON } from "./model";
import { Icon } from "./ui";
import type { Sentry } from "./use-sentry";

// Where everything in the sample report sits, in % of the tower's width: [left, width].
// A line lies on the papers it quotes, and line c lies on line b. A new sample needs a new drawing.
const PAPERS: Record<string, [number, number]> = { "2": [0, 15], "1": [15, 37], "3": [52, 33], "4": [85, 15] };
const LINES: Record<string, [number, number]> = { a: [0, 27], b: [27, 25], c: [27, 25], e: [52, 22], d: [74, 26] };
const LEAN: Record<string, number> = { a: 1.6, b: -7, c: 5, e: 6, d: -2.4 }; // degrees, once it has lost something

const at = ([left, width]: [number, number]) => ({ left: `${left}%`, width: `calc(${width}% - var(--gap))` });
const SAYS = { stands: "still stands", check: "needs a check", falls: "falls" } as const;

// Where a visitor lands: the question, and a small tower to pull a paper out of.
export default function Welcome({ app, onStart, onAgents }: { app: Sentry; onStart: () => void; onAgents: () => void }) {
  const { report, crossed, verdicts, onCrossed } = app;
  const fell = (id: string) => verdicts[id].state === "falls";
  const hurt = (id: string) => verdicts[id].state !== "stands";
  const touched = report.lines.filter((l) => verdicts[l.id].changed);
  const retracted = report.sources.find((s) => s.retracted)!;
  const pull = (id: string) => onCrossed(toggleSource(crossed, id));

  const down = report.lines.every((l) => hurt(l.id));
  const tilt = [["a", -1], ["b", -1], ["e", 1], ["d", 1]].reduce((sum, [id, side]) => sum + (hurt(id as string) ? (side as number) : 0), 0);

  return (
    <div className="welcome">
      <div className="welcome-text">
        <h1>Which one paper is your thesis standing on?</h1>
        <p>Tekmerion remembers which source each line of your draft rests on. Pull a paper out and see what falls.</p>
      </div>

      <div className="welcome-tower">
        <div className="jenga" role="group" aria-label="A sample draft as a tower. Papers are at the bottom, lines on top." data-hurt={touched.length > 0}>
          <svg className="dial jenga-lamp" viewBox="66 36 108 112" data-state={crossed.size ? "check" : "stands"} style={{ "--glow": GLOWS[0] } as CSSProperties} aria-hidden="true">
            <Lamp />
          </svg>
          <div className="jenga-stack">
            <p className="slab roof" style={{ transform: `translateY(${down ? "var(--drop)" : "0px"}) rotate(${tilt * 0.55}deg)` }}>Your thesis</p>
            {report.lines.map((l) => {
              const { state, changed } = verdicts[l.id];
              // A line goes down with the line it rests on.
              const drops = fell(l.id) || (l.restsOn ?? []).some(fell);
              return (
                <p key={l.id} className={`slab slab-${l.id}`} data-state={state}
                  style={{ ...at(LINES[l.id]), transform: `translateY(${drops ? "var(--drop)" : "0px"}) rotate(${changed && (state !== "stands" || crossed.size > 0) ? LEAN[l.id] * (state === "stands" ? 0.5 : 1) : 0}deg)` }}>
                  <b>{lineNumber(report, l.id)}{state !== "stands" && <i>{state === "falls" ? "Falls" : "Check"}</i>}</b>
                  <span>{l.text}</span>
                </p>
              );
            })}
            {report.sources.map((s) => {
              const off = crossed.has(s.id);
              return (
                <button key={s.id} type="button" className="leg" aria-pressed={off} data-retracted={!!s.retracted} style={at(PAPERS[s.id])}
                  onClick={() => pull(s.id)} aria-label={`${off ? "Put back" : "Pull out"} (${s.id}) ${s.name}${s.retracted ? `, retracted ${s.retracted}` : ""}`}>
                  <b>({s.id}) <span>{s.short}</span></b>
                  <small>{off ? "Put back" : s.retracted ? "Retracted" : "Pull out"}</small>
                </button>
              );
            })}
          </div>
        </div>

        <div className="welcome-now">
          <div role="status">
            {crossed.size === 0 ? <p>Four real papers hold up this sample. Tap one to pull it out.</p> : (
              <>
                <p><b>{[...crossed.keys()].map((id) => `(${id}) ${sourceById(report, id).name}`).join(", ")} {crossed.size === 1 ? "is" : "are"} out.</b></p>
                <ul>
                  {touched.map((l) => (
                    <li key={l.id} data-state={verdicts[l.id].state}>
                      <Icon name={STATE_ICON[verdicts[l.id].state]} size={15} />
                      <span><b>Line {lineNumber(report, l.id)} {SAYS[verdicts[l.id].state]}.</b> {verdicts[l.id].why}.</span>
                    </li>
                  ))}
                </ul>
              </>
            )}
          </div>
          {crossed.size === 0
            ? <button type="button" className="pull" onClick={() => pull(retracted.id)}>Pull out ({retracted.id}), the retracted one</button>
            : <button type="button" className="back" onClick={() => onCrossed(new Map())}>Put {crossed.size === 1 ? "it" : "them"} back</button>}
        </div>
      </div>

      <div className="welcome-do">
        <Link href="/tower" className="primary">Check your own draft</Link>
        <div>
          <button type="button" onClick={onStart}>See the sample report</button>
          <button type="button" onClick={onAgents}>See the agents work</button>
        </div>
        <small>“Check your own draft” works on your own text. The rest is a sample written by hand from real papers, the agents’ screen included.</small>
      </div>
    </div>
  );
}

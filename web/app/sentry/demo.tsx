"use client";

import { toggleSource, type Crossed } from "@/lib/crossed";
import { judge } from "@/lib/judge";
import type { Line, Report, Verdict } from "@/lib/types";
import { lineNumber, sourceById, STATE_ICON, STATE_LABEL } from "./model";
import { Icon } from "./ui";

// Why a line is in its state. Lines that nothing happened to need words too.
const reason = (line: Line, v: Verdict) =>
  v.why || (line.claimIds.length ? "Its sources are all counted" : "The line it rests on stands");

const fell = (n: number) => `${n} ${n === 1 ? "line" : "lines"}`;

// The whole idea on one screen: pick a source, cross it out, see what falls.
export default function Demo({ report, crossed, source, onSource, onChange, onLine }: {
  report: Report;
  crossed: Crossed;
  source: string;
  onSource: (id: string) => void;
  onChange: (next: Crossed) => void;
  onLine: (id: string) => void;
}) {
  const verdicts = judge(report, crossed);
  const count = (state: Verdict["state"]) => report.lines.filter((l) => verdicts[l.id].state === state).length;
  const picked = sourceById(report, source);
  const off = crossed.has(source);
  const touched = crossed.size > 0;

  return (
    <div className="demo">
      <section aria-labelledby="demo-pick">
        <h4 id="demo-pick"><b>1</b>Pick a source</h4>
        <div className="demo-sources">
          {report.sources.map((s) => (
            <button key={s.id} type="button" className="demo-source" aria-pressed={s.id === source} data-off={crossed.has(s.id)} onClick={() => onSource(s.id)}>
              <strong>({s.id}) {s.name}</strong>
              <small>{s.about}</small>
              {s.retracted && <em><Icon name="warn" size={12} />Retracted {s.retracted}</em>}
              {crossed.has(s.id) && <em><Icon name="cross" size={12} />Crossed out</em>}
            </button>
          ))}
        </div>
      </section>

      <section aria-labelledby="demo-cross">
        <h4 id="demo-cross"><b>2</b>Cross it out</h4>
        <div className="demo-act">
          <button type="button" className="demo-cross" data-off={off} onClick={() => onChange(toggleSource(crossed, source))}>
            <Icon name={off ? "check" : "cross"} />
            {off ? `Bring back ${picked.name}` : `Cross out ${picked.name}`}
          </button>
          <button type="button" className="demo-reset" disabled={!touched} onClick={() => onChange(new Map())}>Reset</button>
        </div>
      </section>

      <section aria-labelledby="demo-see">
        <h4 id="demo-see"><b>3</b>See what falls</h4>
        <p className="demo-sum" role="status" data-touched={touched}>
          {touched
            ? `${fell(count("falls"))} fell, ${count("check")} to check, ${count("stands")} still standing.`
            : `All ${fell(report.lines.length)} stand. Cross out a source to test them.`}
        </p>
        <ol className="demo-lines">
          {report.lines.map((line) => {
            const v = verdicts[line.id];
            return (
              <li key={line.id}>
                <button type="button" data-state={v.state} data-changed={v.changed} onClick={() => onLine(line.id)}>
                  <span className="status" key={v.state}><Icon name={STATE_ICON[v.state]} size={12} />{STATE_LABEL[v.state]}</span>
                  <span className="demo-text">Line {lineNumber(report, line.id)}. <span>{line.text}</span></span>
                  <small>{reason(line, v)}</small>
                </button>
              </li>
            );
          })}
        </ol>
        <p className="note">Tap a line to read its proof. Green stands, amber needs a check, red with a line through it fell.</p>
      </section>
    </div>
  );
}

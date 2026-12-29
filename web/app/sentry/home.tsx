"use client";

import type { Crossed } from "@/lib/crossed";
import { judge, sourcesOf } from "@/lib/judge";
import type { Report } from "@/lib/types";
import { lineNumber, sourceById, STATE_ICON, STATE_LABEL } from "./model";
import { Icon } from "./ui";

export function Paper({ report, sourceId, crossed }: { report: Report; sourceId: string; crossed: boolean }) {
  const source = sourceById(report, sourceId);
  const quote = report.claims.find((c) => c.sourceId === sourceId)!.quote;
  return (
    <div className="paper" data-off={crossed}>
      <div className="paper-sheet">
        <strong>{source.name}</strong>
        <small>{source.about}</small>
        <i /><i /><i />
        <mark>“{quote}”</mark>
        <i /><i />
      </div>
      <span className="scan" />
      <span className="stamp">{crossed ? "Crossed out" : source.retracted ? "Retracted" : ""}</span>
    </div>
  );
}

export function LineCards({ report, crossed, onLine, current }: {
  report: Report;
  crossed: Crossed;
  onLine: (id: string) => void;
  current?: string;
}) {
  const verdicts = judge(report, crossed);
  return (
    <div className="cards">
      {report.lines.map((line, i) => {
        const v = verdicts[line.id];
        const all = sourcesOf(report, line.claimIds);
        const left = all.filter((id) => !crossed.has(id)).length;
        const share = all.length ? left / all.length : v.state === "stands" ? 1 : v.state === "check" ? 0.5 : 0;
        return (
          <button key={line.id} type="button" className="card line-card" data-state={v.state} aria-current={current === line.id || undefined} style={{ animationDelay: `${i * 60}ms` }} onClick={() => onLine(line.id)}>
            <span className="card-title">Line {lineNumber(report, line.id)}</span>
            <span className="status" key={v.state}><Icon name={STATE_ICON[v.state]} size={12} />{STATE_LABEL[v.state]}</span>
            <span className="card-text">{line.text}</span>
            <svg className="arc" viewBox="0 0 100 56" aria-hidden="true">
              <path d="M8 52a42 42 0 0 1 84 0" pathLength="100" className="arc-rail" />
              <path d="M8 52a42 42 0 0 1 84 0" pathLength="100" className="arc-value" strokeDasharray="100" strokeDashoffset={100 - share * 100} />
            </svg>
            <span className="card-foot">{all.length ? `Sources ${all.map((id) => `(${id})`).join(" ")}: ${left} of ${all.length} counted` : "Rests on another line"}</span>
          </button>
        );
      })}
    </div>
  );
}

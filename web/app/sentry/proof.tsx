"use client";

import type { Crossed } from "@/lib/crossed";
import { judge, repairFor } from "@/lib/judge";
import type { Report } from "@/lib/types";
import { NO_REPAIR, STATE_ICON, STATE_LABEL } from "./model";
import { Quotes } from "./report";
import { Icon } from "./ui";

// One line and the exact words it rests on.
export default function Proof({ report, crossed, line }: { report: Report; crossed: Crossed; line: string }) {
  const current = report.lines.find((l) => l.id === line)!;
  const v = judge(report, crossed)[line];
  const repair = v.state === "falls" ? repairFor(report, current, crossed) : null;

  return (
    <div className="proof-card" data-state={v.state}>
      <span className="status" key={v.state}><Icon name={STATE_ICON[v.state]} size={12} />{STATE_LABEL[v.state]}</span>
      <p className="proof-line">{current.text}</p>
      {v.why && <small>{v.why}</small>}
      {current.claimIds.length
        ? <Quotes report={report} crossed={crossed} claimIds={current.claimIds} />
        : <small>This line quotes no paper. It rests on the line before it.</small>}
      {repair && <p className="proof-new"><b>Suggested new line:</b> {repair.text}<small>Written by hand for this sample.</small></p>}
      {v.state === "falls" && !repair && <small className="next-step">{NO_REPAIR}</small>}
    </div>
  );
}

// A saved report as a tower. What stands and what falls is the backend's answer, never worked out here.
import { call, type Claim, type Line, type Source, type State } from "./check.ts";
import { shortName, type Paper, type Tower } from "./tower.ts";

export type RecordSource = Source & { authors: string[]; year: number | null; includes: string[]; crossed_out: boolean };
export type RecordLine = Line & { rests_on: string[] };
export type Record_ = { id: string; title: string; sources: RecordSource[]; claims: Claim[]; lines: RecordLine[] };
export type Judged = { line: string; state: State; left: string[]; gone: string[]; because: string[] };
export type Leaning = { source: string; falls: string[]; check: string[] };
export type Place = { state: "stands" | "falls" | "check"; on: number; at: number };

const path = (id: string) => `/api/reports/${encodeURIComponent(id)}`;
export const readRecord = (id: string) => call<Record_>(path(id));
export const readStanding = (id: string) => call<Judged[]>(`${path(id)}/standing`);
export const readLeaning = (id: string) => call<Leaning[]>(`${path(id)}/leaning`);
export const crossOut = (id: string, source: string, crossed_out: boolean) =>
  call<unknown>(`${path(id)}/sources/${encodeURIComponent(source)}/crossed-out`, {
    method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ crossed_out }),
  });

/** Line ids in reading order, numbered from 1. */
export const numbers = (report: Record_) => new Map(report.lines.map((l, i) => [l.id, i + 1]));

// The papers a line cites, as their places in the report, from 1.
function cited(report: Record_, line: RecordLine) {
  const ids = line.claims.map((c) => report.claims.find((x) => x.id === c)?.source_id);
  return report.sources.flatMap((s, i) => (ids.includes(s.id) ? [i + 1] : []));
}

const name = (s: RecordSource) => (s.authors.length && s.year ? `${s.authors[0]}${s.authors.length > 1 ? " et al." : ""} ${s.year}` : shortName(s.title));

export function asTower(report: Record_): Tower {
  const planks = report.lines.flatMap((line, i) => {
    const papers = cited(report, line);
    return papers.length && !line.dropped ? [{ id: i + 1, text: line.text, papers }] : [];
  });
  const papers: Paper[] = report.sources
    .map((s, i) => ({ id: i + 1, ns: [i + 1], name: name(s), text: s.title, listed: true }))
    .filter((p) => planks.some((l) => l.papers.includes(p.id)));
  return { papers, planks, bare: report.lines.filter((l) => !l.dropped && !cited(report, l).length).map((l) => l.text) };
}

// Where each line lies: on the first paper that still backs it. A line that needs a look stays up, marked.
export function places(report: Record_, tower: Tower, standing: Judged[]): Map<number, Place> {
  const height = new Map<number, number>();
  return new Map(tower.planks.map((plank) => {
    const judged = standing.find((s) => s.line === report.lines[plank.id - 1].id);
    const state = judged?.state === "falls" ? "falls" : judged?.state === "check_again" ? "check" : "stands";
    const left = plank.papers.find((id) => judged?.left.includes(report.sources[id - 1].id));
    const on = left ?? plank.papers[0], key = state === "falls" ? -on : on;
    const at = height.get(key) ?? 0;
    height.set(key, at + 1);
    return [plank.id, { state, on, at }];
  }));
}

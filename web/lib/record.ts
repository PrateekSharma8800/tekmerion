// A saved report as a tower. What stands and what falls is the backend's answer, never worked out here.
import { call, type Claim, type Job, type Line, type Notice, type Source, type State } from "./check.ts";
import { shortName, type Paper, type Tower } from "./tower.ts";

export type RecordSource = Source & { authors: string[]; year: number | null; includes: string[]; crossed_out: boolean };
export type Suggestion = { text: string; claims: string[] };
export type RecordLine = Line & { rests_on: string[]; suggestion?: Suggestion | null };
export type Record_ = { id: string; title: string; saved_run?: string | null; sources: RecordSource[]; claims: Claim[]; lines: RecordLine[] };
export type Judged = { line: string; state: State; left: string[]; gone: string[]; because: string[] };
export type Leaning = { source: string; falls: string[]; check: string[] };
export type Place = { state: "stands" | "falls" | "check" | "not_checked"; on: number; at: number };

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

/** The papers that change the most lines, and are still in. More than one when they are equal. */
export function leansOn(report: Record_, leaning: Leaning[]): Leaning[] {
  const live = leaning.filter((l) => l.falls.length + l.check.length > 0 && !report.sources.find((s) => s.id === l.source)?.crossed_out);
  return live.filter((l) => l.falls.length === live[0].falls.length && l.check.length === live[0].check.length);
}

// Where each line lies: on the first paper that still backs it. A line that needs a look stays up, marked.
export function places(report: Record_, tower: Tower, standing: Judged[]): Map<number, Place> {
  const height = new Map<number, number>();
  return new Map(tower.planks.map((plank) => {
    const judged = standing.find((s) => s.line === report.lines[plank.id - 1].id);
    const state = judged?.state === "falls" ? "falls" : judged?.state === "check_again" ? "check" : judged?.state === "stands" ? "stands" : "not_checked";
    const left = plank.papers.find((id) => judged?.left.includes(report.sources[id - 1].id));
    const on = left ?? plank.papers[0], key = state === "falls" ? -on : on;
    const at = height.get(key) ?? 0;
    height.set(key, at + 1);
    return [plank.id, { state, on, at }];
  }));
}

const send = (method: string, body: object): RequestInit => ({ method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });

/** The ids of the papers a line rests on now. */
export const papersOf = (report: Record_, line: RecordLine) =>
  [...new Set(line.claims.flatMap((c) => report.claims.find((x) => x.id === c)?.source_id ?? []))];

// The user says which papers a line rests on. Claims it has from those papers stay. A paper new to
// the line gets a claim with the line's own words and no quote, so it counts as not checked. Another
// line's claim is never borrowed: it was checked for other words.
export async function setPapers(report: Record_, line: RecordLine, sources: string[]) {
  const claims: string[] = [];
  for (const source of sources) {
    const has = line.claims.filter((c) => report.claims.find((x) => x.id === c)?.source_id === source);
    if (has.length) {
      claims.push(...has);
      continue;
    }
    const made = await call<Claim>(`${path(report.id)}/claims`, send("POST", { source_id: source, text: line.text, quote: "" }));
    if (!made.ok) return made;
    claims.push(made.data.id);
  }
  return call<unknown>(`${path(report.id)}/lines/${encodeURIComponent(line.id)}/links`, send("PUT", { claims, rests_on: line.rests_on }));
}

export const dropSuggestion = (id: string, line: string) =>
  call<unknown>(`${path(id)}/lines/${encodeURIComponent(line)}/suggestion`, send("PUT", { suggestion: null }));
/** Asks the agents to find new proof for the fallen lines. */
export const repair = (id: string) => call<Job>(`${path(id)}/repairs`, { method: "POST" });

// Two citations that may really be one: a review can already count a study.
export type Included = { suggestions: { source: string; includes: string }[]; unchecked: { source: string; why: string }[] };
export const readIncluded = (id: string) => call<Included>(`${path(id)}/included`);
export const setIncludes = (id: string, source: string, includes: string[]) =>
  call<unknown>(`${path(id)}/sources/${encodeURIComponent(source)}/includes`, send("PUT", { includes }));

// A reference without a DOI can't be checked for a retraction. Crossref is asked for the paper,
// and the user says if it is the same one (crates/app/README.md).
export type Match = { doi: string; title: string; authors: string[]; year: number | null; journal: string | null; notice: Notice };
export const findPaper = (id: string, source: string) =>
  call<{ found: Match[]; why: string | null }>(`${path(id)}/sources/${encodeURIComponent(source)}/lookup`);
export const setDoi = (id: string, source: string, doi: string) =>
  call<unknown>(`${path(id)}/sources/${encodeURIComponent(source)}/doi`, send("PUT", { doi }));

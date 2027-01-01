// The start screen's calls to the backend (crates/app/README.md), and what to show first.
import type { Run } from "./run";

export type Notice = "not_checked" | "not_found" | "none_found" | "corrected" | "concern" | "retracted";
export type Source = { id: string; title: string; doi: string | null; url: string | null; notice: Notice; crossed_out?: boolean };
export type Claim = { id: string; source_id: string; quote: string };
export type Line = { id: string; text: string; claims: string[]; dropped?: boolean };
export type Report = { id: string; title: string; saved_run?: string | null; sources: Source[]; claims: Claim[]; lines: Line[] };
export type State = "stands" | "not_checked" | "falls" | "check_again" | "no_source" | "dropped";
export type Standing = { line: string; state: State };
export type JobKind = "report" | "repair" | "check" | "second" | "pdf";
export type SecondLine = { line: string; backs: string[]; against: string[] };
export type SecondFound = { lines: SecondLine[]; left: string[] };
export type Job = {
  id: string;
  kind?: JobKind;
  state: "queued" | "working" | "needs_user" | "paused" | "failed" | "done";
  message: string | null;
  report: string | null;
  found?: SecondFound | null;
  run?: Run | null;
};
export type Got<T> = { ok: true; data: T } | { ok: false; why: string; status?: number };

export const NO_ANSWER = "We couldn’t reach the server. Try again in a moment.";

export async function call<T>(path: string, init: RequestInit = {}): Promise<Got<T>> {
  try {
    const res = await fetch(path, { cache: "no-store", ...init });
    // 204 has no body, and "null" is an answer too: undefined means it couldn't be read.
    const said = (res.status === 204 ? null : await res.json().catch(() => undefined)) as (T & { error?: string }) | undefined;
    if (res.ok && said !== undefined) return { ok: true, data: said as T };
    return { ok: false, why: said?.error ?? NO_ANSWER, status: res.status };
  } catch {
    return { ok: false, why: NO_ANSWER };
  }
}

const json = (method: string, body: object): RequestInit => ({ method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
const at = encodeURIComponent;

// `replaces` is the id of the earlier version of the same draft.
export const saveText = (title: string, text: string, replaces?: string) => call<Report>("/api/drafts/text", json("POST", { title, text, replaces }));
export function saveFile(file: File, title: string, replaces?: string) {
  const form = new FormData();
  form.append("file", file);
  if (title) form.append("title", title);
  if (replaces) form.append("replaces", replaces);
  return call<Report>("/api/drafts/file", { method: "POST", body: form });
}
/** Why a file can't be sent, or null. Too big a file would get no answer at all. */
export const cantSend = (file: { size: number }) =>
  !file.size ? "This file is empty. Choose another one." : file.size > 10_000_000 ? "This file is larger than 10 MB. Paste the text of your draft instead." : null;
export const ask = (question: string) => call<Job>("/api/runs", json("POST", { question }));
export const listRuns = () => call<Job[]>("/api/runs");
export const getRun = (id: string) => call<Job>(`/api/runs/${at(id)}`);
export const approve = (id: string, plan: string[]) => call<Job>(`/api/runs/${at(id)}/plan`, json("PUT", { plan }));
export const resume = (id: string) => call<Job>(`/api/runs/${at(id)}/resume`, { method: "POST" });
export const searchAgain = (id: string) => call<Job>(`/api/runs/${at(id)}/search-again`, { method: "POST" });
export const getReport = (id: string) => call<Report>(`/api/reports/${at(id)}`);
export const getStanding = (id: string) => call<Standing[]>(`/api/reports/${at(id)}/standing`);
export type Proof = { algorithm: string; rows: number; root: string };
export const getProof = (id: string) => call<Proof>(`/api/reports/${at(id)}/proof`);
export const getSavedRun = (id: string) => call<unknown>(`/api/reports/${at(id)}/saved-run`);
export type NewsItem = { report: string; source: string; title: string; lines: string[]; found_at: string };
export const getNews = () => call<NewsItem[]>("/api/news");
export const getMail = () => call<{ on: boolean }>("/api/mail");
export const setMail = (on: boolean) => call<{ on: boolean }>("/api/mail", json("PUT", { on }));

export const count = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** True while a paper with a DOI is still being looked up. */
export const looking = (report: Report) => report.sources.some((s) => s.doi && s.notice === "not_checked");

/** What to say above the lines. It never sounds clean when the papers were not looked up. */
export function headline(report: Report, attention: number, total: number, waited: boolean) {
  const left = report.sources.filter((s) => !s.crossed_out && s.notice === "not_checked");
  const open = left.filter((s) => s.doi).length;
  const noDoi = left.length - open;
  const more: string[] = [];
  if (open && waited) more.push(`${count(open, "paper")} couldn’t be checked for a retraction, because Crossref didn’t answer. We will try again later.`);
  if (noDoi) more.push(`${count(noDoi, "paper")} without a DOI ${noDoi === 1 ? "was" : "were"} not checked for a retraction.`);
  const first = attention ? `${attention} of ${count(total, "line")} ${attention === 1 ? "needs" : "need"} attention.`
    : open && !waited ? "Looking up your papers…"
    : report.sources.some((s) => s.notice !== "not_checked") ? "No problem found so far."
    : "Nothing was checked yet.";
  return { first, more };
}

export type Row = { line: Line; number: number; state: State; sources: Source[]; flagged: Source[]; bad: boolean };

export function summarize(report: Report, standing: Standing[]) {
  const states = new Map(standing.map((s) => [s.line, s.state]));
  const rows: Row[] = report.lines.map((line, i) => {
    const ids = new Set(line.claims.map((c) => report.claims.find((x) => x.id === c)?.source_id));
    const sources = report.sources.filter((s) => ids.has(s.id));
    const state: State = states.get(line.id) ?? "not_checked";
    // One that is crossed out was seen already. The backend counts it the same way.
    const flagged = sources.filter((s) => !s.crossed_out && (s.notice === "retracted" || s.notice === "concern"));
    return { line, number: i + 1, state, sources, flagged, bad: state !== "dropped" && (flagged.length > 0 || state === "falls" || state === "check_again" || state === "no_source") };
  });
  const kept = rows.filter((r) => r.state !== "dropped");
  return {
    attention: kept.filter((r) => r.bad),
    rest: kept.filter((r) => !r.bad),
    total: kept.length,
    unchecked: kept.filter((r) => r.state === "not_checked").length,
  };
}

// My reports: the list, what a new version changed, and deleting one.
export type Counts = Record<State, number>;
export type Overview = { id: string; kind: "draft" | "question"; title: string; created_at: string; before: string | null; lines: Counts; attention: number };
export type Changes = {
  lines: { line: string; words: "new" | "changed" | "same"; moved?: boolean; state_before: State | null; state: State }[];
  lines_gone: { id: string; text: string }[];
  sources_new: string[];
  sources_gone: { id: string; text: string }[];
};

export const listReports = () => call<Overview[]>("/api/reports");
export const deleteReport = (id: string) => call<null>(`/api/reports/${at(id)}`, { method: "DELETE" });
export const getChanges = (id: string) => call<Changes | null>(`/api/reports/${at(id)}/changes`);

/** Where a paper can be read. A pasted draft often gives only its DOI. */
export const linkOf = (s: Pick<Source, "url" | "doi">) => s.url ?? (s.doi ? `https://doi.org/${encodeURIComponent(s.doi).replaceAll("%2F", "/")}` : null);

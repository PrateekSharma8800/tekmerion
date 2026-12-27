// The start screen's calls to the backend (crates/app/README.md), and what to show first.
export type Notice = "not_checked" | "not_found" | "none_found" | "corrected" | "concern" | "retracted";
export type Source = { id: string; title: string; doi: string | null; url: string | null; notice: Notice };
export type Claim = { id: string; source_id: string; quote: string };
export type Line = { id: string; text: string; claims: string[]; dropped?: boolean };
export type Report = { id: string; title: string; sources: Source[]; claims: Claim[]; lines: Line[] };
export type State = "stands" | "not_checked" | "falls" | "check_again" | "no_source" | "dropped";
export type Standing = { line: string; state: State };
export type Job = {
  id: string;
  state: "queued" | "working" | "needs_user" | "paused" | "failed" | "done";
  message: string | null;
  report: string | null;
  run?: { state: unknown; plan: string[] } | null;
};
export type Got<T> = { ok: true; data: T } | { ok: false; why: string };

export const NO_ANSWER = "We couldn’t reach the server. Try again in a moment.";

async function call<T>(path: string, init: RequestInit = {}): Promise<Got<T>> {
  try {
    const res = await fetch(path, { cache: "no-store", ...init });
    const said = (await res.json().catch(() => null)) as (T & { error?: string }) | null;
    if (res.ok && said) return { ok: true, data: said };
    return { ok: false, why: said?.error ?? NO_ANSWER };
  } catch {
    return { ok: false, why: NO_ANSWER };
  }
}

const json = (method: string, body: object): RequestInit => ({ method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
const at = encodeURIComponent;

export const saveText = (title: string, text: string) => call<Report>("/api/drafts/text", json("POST", { title, text }));
export function saveFile(file: File) {
  const form = new FormData();
  form.append("file", file);
  return call<Report>("/api/drafts/file", { method: "POST", body: form });
}
export const ask = (question: string) => call<Job>("/api/runs", json("POST", { question }));
export const getRun = (id: string) => call<Job>(`/api/runs/${at(id)}`);
export const approve = (id: string, plan: string[]) => call<Job>(`/api/runs/${at(id)}/plan`, json("PUT", { plan }));
export const resume = (id: string) => call<Job>(`/api/runs/${at(id)}/resume`, { method: "POST" });
export const getReport = (id: string) => call<Report>(`/api/reports/${at(id)}`);
export const getStanding = (id: string) => call<Standing[]>(`/api/reports/${at(id)}/standing`);

/** True while a paper with a DOI is still being looked up. */
export const looking = (report: Report) => report.sources.some((s) => s.doi && s.notice === "not_checked");

export type Row = { line: Line; number: number; state: State; sources: Source[]; bad: boolean };

export function summarize(report: Report, standing: Standing[]) {
  const states = new Map(standing.map((s) => [s.line, s.state]));
  const rows: Row[] = report.lines.map((line, i) => {
    const ids = new Set(line.claims.map((c) => report.claims.find((x) => x.id === c)?.source_id));
    const sources = report.sources.filter((s) => ids.has(s.id));
    const state: State = states.get(line.id) ?? "not_checked";
    const flagged = sources.some((s) => s.notice === "retracted" || s.notice === "concern");
    return { line, number: i + 1, state, sources, bad: state !== "dropped" && (flagged || state === "falls" || state === "check_again" || state === "no_source") };
  });
  const kept = rows.filter((r) => r.state !== "dropped");
  return {
    attention: kept.filter((r) => r.bad),
    rest: kept.filter((r) => !r.bad),
    total: kept.length,
    unchecked: kept.filter((r) => r.state === "not_checked").length,
  };
}

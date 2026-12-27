// What only the user can decide: lines the agents could not settle, and whether the report may leave.
import { call, type Claim, type State } from "./check.ts";
import { numbers, papersOf, type Judged, type Record_, type RecordLine } from "./record.ts";

export type Review = { verdict: "supported" | "not_supported" | "unclear" | "could_not_open"; origin: string | null; disputed_by: string[] };
export type Reviewed = Claim & { review?: Review | null };

const claimsOf = (report: Record_) => report.claims as Reviewed[];

// Both sides of a line. "Against" are the claims that say the opposite of one it rests on.
export function sides(report: Record_, line: RecordLine) {
  const all = claimsOf(report);
  const own = all.filter((c) => line.claims.includes(c.id));
  const against = all.filter((c) => !line.claims.includes(c.id)
    && own.some((o) => o.review?.disputed_by.includes(c.id) || c.review?.disputed_by.includes(o.id)));
  return { own, against };
}

// A line is unsettled when sources disagree, or a check came out unclear or couldn't open the paper.
// A claim nobody has checked yet is only "not checked": there is nothing to decide between.
export function unsettled(report: Record_) {
  return report.lines.filter((line) => {
    if (line.dropped) return false;
    const { own, against } = sides(report, line);
    return against.length > 0 || own.some((c) => c.review?.verdict === "unclear" || c.review?.verdict === "could_not_open");
  });
}

/** The other lines that rest on the same quotes, so marking these changes them too. */
export const sharing = (report: Record_, line: RecordLine) =>
  report.lines.filter((l) => l.id !== line.id && !l.dropped && l.claims.some((c) => line.claims.includes(c)));

const path = (id: string) => `/api/reports/${encodeURIComponent(id)}`;
const put = (body: object): RequestInit => ({ method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });

export const dropLine = (id: string, line: string, dropped: boolean) =>
  call<unknown>(`${path(id)}/lines/${encodeURIComponent(line)}/dropped`, put({ dropped }));

// Unverified means no quote of this line counts as checked. What disagrees with it is kept.
export async function markUnverified(report: Record_, line: RecordLine) {
  for (const claim of sides(report, line).own) {
    const done = await call<unknown>(`${path(report.id)}/claims/${encodeURIComponent(claim.id)}/review`,
      put({ verdict: "unclear", origin: claim.review?.origin ?? null, disputed_by: claim.review?.disputed_by ?? [] }));
    if (!done.ok) return done;
  }
  return { ok: true as const, data: null };
}

const SAID: Record<State, string> = {
  stands: "Stands", not_checked: "Not checked", falls: "Falls", check_again: "Look again", no_source: "No source", dropped: "Dropped",
};

// The report as a text file. Lines keep the user's own words: a suggestion is listed beside its line.
export function exportText(report: Record_, standing: Judged[]) {
  const number = numbers(report);
  const state = (id: string): State => standing.find((s) => s.line === id)?.state ?? "not_checked";
  const source = (id: string) => `(${report.sources.findIndex((s) => s.id === id) + 1})`;
  const kept = report.lines.filter((l) => !l.dropped);
  const open = new Set(unsettled(report).map((l) => l.id));
  const out = [report.title, "", `${kept.filter((l) => state(l.id) === "not_checked").length} of ${kept.length} lines were not checked.`, ""];
  for (const line of kept) {
    out.push(`${number.get(line.id)}. ${line.text} ${papersOf(report, line).map(source).join(" ")}`.trim());
    out.push(`   ${SAID[state(line.id)]}${open.has(line.id) ? ", unsettled" : ""}`);
    if (line.suggestion) out.push(`   Suggested, not applied: ${line.suggestion.text}`);
  }
  const gone = report.lines.filter((l) => l.dropped);
  if (gone.length) out.push("", `Left out by you: line ${gone.map((l) => number.get(l.id)).join(", ")}.`);
  out.push("", "Sources");
  report.sources.forEach((s, i) => out.push(`(${i + 1}) ${s.title}${s.doi ? ` https://doi.org/${s.doi}` : ""}${s.notice === "retracted" ? " [Retracted]" : ""}${s.crossed_out ? " [Crossed out]" : ""}`));
  return out.join("\n") + "\n";
}

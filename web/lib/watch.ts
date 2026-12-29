// One list of steps for the agents view, from a live run or from a report's log. A saved run is a
// report with its log, so both play the same way.
import { call, type Report } from "./check.ts";
import { describe } from "./run-view.ts";
import type { Run } from "./run.ts";

// `alarm` marks the moments where something fell or the plan changed.
export type Step = { who: string[]; headline: string; items: string[]; alarm: boolean };
export type Entry = { n: number; at: string; who: string; action: string; target: string; detail: unknown };
type Detail = { title?: string; text?: string; quote?: string; notice?: string };

const path = (id: string) => `/api/reports/${encodeURIComponent(id)}`;
export const readLog = (id: string) => call<Entry[]>(`${path(id)}/log`);
export const openSavedRun = (file: string) =>
  call<Report>("/api/saved-runs", { method: "POST", headers: { "Content-Type": "application/json" }, body: file });

const n = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;

const SAYS: Record<string, (count: number) => string> = {
  report_created: () => "Started the report",
  source_added: (c) => `Found ${n(c, "paper")}`,
  source_checked: (c) => `Looked up ${n(c, "paper")} for a retraction`,
  doi_set: (c) => `Added ${n(c, "DOI")}`,
  includes_set: () => "Noted that one paper counts another",
  claim_added: (c) => `Took ${n(c, "claim")} from the papers`,
  quote_added: (c) => `Saved ${n(c, "quote")}`,
  claim_checked: (c) => `Checked ${n(c, "claim")} against the sources`,
  line_added: (c) => `Wrote ${n(c, "line")}`,
  links_set: (c) => `Mapped what ${n(c, "line")} rest${c === 1 ? "s" : ""} on`,
  suggestion_set: (c) => `Suggested new words for ${n(c, "line")}`,
  crossed_out: () => "A paper was crossed out",
  put_back: () => "A paper was brought back",
  line_dropped: (c) => `Dropped ${n(c, "line")}`,
  line_put_back: (c) => `Put back ${n(c, "line")}`,
  saved_run_opened: () => "Opened the saved run",
};

/** Rows next to each other by the same agent doing the same thing are one step. */
export function fromLog(log: Entry[]): Step[] {
  const groups: Entry[][] = [];
  for (const e of log) {
    const last = groups[groups.length - 1]?.[0];
    if (last && last.who === e.who && last.action === e.action) groups[groups.length - 1].push(e);
    else groups.push([e]);
  }
  return groups.map((group) => {
    const { who, action } = group[0];
    const details = group.map((e) => (typeof e.detail === "string" ? { text: e.detail } : (e.detail ?? {}) as Detail));
    const retracted = action === "source_checked" ? details.filter((d) => d.notice === "retracted") : [];
    const items = (retracted.length ? retracted : details).flatMap((d) => d.quote || d.text || d.title || []);
    // A "step" row is a note. Only Discovery's say what it searched for.
    const note = who === "Discovery" ? "Searched" : who === "Extractor" ? `Couldn’t use ${n(group.length, "paper")}` : "Left a note";
    return {
      who: [who === "user" ? "You" : who],
      headline: retracted.length ? `Found ${n(retracted.length, "retracted paper")}` : (action === "step" ? note : (SAYS[action]?.(group.length) ?? action.replaceAll("_", " "))),
      items: action === "report_created" ? [] : [...new Set(items)],
      alarm: retracted.length > 0 || action === "crossed_out" || action === "suggestion_set",
    };
  });
}

/** The steps seen while a run was going. */
export function fromRuns(runs: Run[]): Step[] {
  return runs.map((run, i) => {
    const moment = describe(run);
    const fell = i > 0 ? run.crossed_out.filter((id) => !runs[i - 1].crossed_out.includes(id)) : [];
    return { who: moment.active, headline: moment.headline, items: moment.items, alarm: fell.length > 0 || run.repair.length > 0 };
  });
}

/** Adds what was just read, unless nothing changed since the last look. */
export const addRun = (seen: Run[], run: Run) => (JSON.stringify(seen.at(-1)) === JSON.stringify(run) ? seen : [...seen, run]);

import { test } from "node:test";
import assert from "node:assert/strict";
import { exportJson, exportMarkdown, exportText, marked, markUnverified, sharing, sides, unsettled, type Reviewed } from "./decide.ts";
import type { Record_ } from "./record.ts";

const claim = (id: string, source_id: string, verdict?: "supported" | "unclear", disputed_by: string[] = []): Reviewed =>
  ({ id, source_id, quote: `quote ${id}`, review: verdict ? { verdict, origin: null, disputed_by } : null });
const source = (id: string, notice: "none_found" | "retracted") =>
  ({ id, title: `Paper ${id}`, authors: [], year: null, doi: null, url: null, notice, includes: [], crossed_out: false });

const report: Record_ = {
  id: "r", title: "T",
  sources: [source("s1", "retracted"), source("s2", "none_found")],
  claims: [claim("c1", "s1", "supported", ["c2"]), claim("c2", "s2", "supported"), claim("c3", "s2", "unclear"), claim("c4", "s2")],
  lines: [
    { id: "l1", text: "Disputed.", claims: ["c1"], rests_on: [] },
    { id: "l2", text: "Unclear.", claims: ["c3"], rests_on: [] },
    { id: "l3", text: "Never checked.", claims: ["c4"], rests_on: [] },
    { id: "l4", text: "Dropped.", claims: ["c3"], rests_on: [], dropped: true },
    { id: "l5", text: "Shares.", claims: ["c1"], rests_on: [], suggestion: { text: "New words.", claims: ["c2"] } },
  ],
};

test("only a dispute or an unclear check is unsettled, and both sides are found from either end", () => {
  assert.deepEqual(unsettled(report).map((l) => l.id), ["l1", "l2", "l5"]);
  assert.deepEqual(sides(report, report.lines[0]).against.map((c) => c.id), ["c2"]);
  assert.deepEqual(sides(report, { ...report.lines[0], claims: ["c2"] }).against.map((c) => c.id), ["c1"]);
  assert.deepEqual(sharing(report, report.lines[0]).map((l) => l.id), ["l5"]);
});

test("unverified makes each quote of the line unclear and keeps what disputes it", async () => {
  const real = globalThis.fetch;
  const asked: unknown[] = [];
  globalThis.fetch = (async (path: string, init: RequestInit) => {
    asked.push({ path, body: JSON.parse(init.body as string) });
    return new Response("{}", { status: 200 });
  }) as typeof fetch;
  await markUnverified(report, report.lines[0]);
  globalThis.fetch = real;
  assert.deepEqual(asked, [{ path: "/api/reports/r/claims/c1/review", body: { verdict: "unclear", origin: null, disputed_by: ["c2"] } }]);
});

test("the export keeps the user's words, leaves out dropped lines and says what wasn't checked", () => {
  const text = exportText(report, [{ line: "l3", state: "not_checked", left: [], gone: [], because: [] }]);
  assert.match(text, /4 of 4 lines were not checked/);
  assert.match(text, /5\. Shares\. \(1\)\n {3}Not checked, unsettled\n {3}Suggested, not applied: New words\./);
  assert.match(text, /Left out by you: line 4\./);
  assert.match(text, /\(1\) Paper s1 \[Retracted\]/);
  assert.match(text, /\(2\) Paper s2 \[No notice found\]/);
  assert.doesNotMatch(text, /Dropped\./);
});

test("the export says which lines the user marked, and a DOI only once", () => {
  const log = [{ who: "user", action: "claim_checked", target: "c3" }];
  assert.match(exportText(report, [], log), /2\. Unclear\. \(2\)\n {3}Not checked, marked unverified by you/);
  const one = { ...report, sources: [{ ...report.sources[0], doi: "10.1/ab", title: "A. https://doi.org/10.1/AB" }, { ...report.sources[1], doi: "10.1/cd" }] };
  assert.match(exportText(one, []), /\(1\) A\. https:\/\/doi\.org\/10\.1\/AB \[Retracted\]\n\(2\) Paper s2 https:\/\/doi\.org\/10\.1\/cd \[/);
});

test("unverified never touches a quote the paper doesn't say, or a paper nobody could open", async () => {
  const bad = (id: string, verdict: "not_supported" | "could_not_open"): Reviewed => ({ id, source_id: "s2", quote: "", review: { verdict, origin: null, disputed_by: [] } });
  const mixed: Record_ = { ...report, claims: [bad("c1", "not_supported"), bad("c2", "could_not_open"), claim("c3", "s2")] };
  const real = globalThis.fetch;
  const asked: string[] = [];
  globalThis.fetch = (async (path: string) => {
    asked.push(path);
    return new Response("{}", { status: 200 });
  }) as typeof fetch;
  await markUnverified(mixed, { id: "l1", text: "x", claims: ["c1", "c2", "c3"], rests_on: [] });
  globalThis.fetch = real;
  assert.deepEqual(asked, ["/api/reports/r/claims/c3/review"]);
});

test("the export writes every notice in the screen's words", () => {
  for (const [notice, words] of [["concern", "Expression of concern"], ["not_found", "DOI not found in Crossref"], ["not_checked", "Not checked"]] as const) {
    const one = { ...report, sources: [{ ...report.sources[0], notice }] };
    assert.ok(exportText(one, []).includes(`(1) Paper s1 [${words}]`));
  }
});

test("markdown and json exports keep lines, states and sources", () => {
  const md = exportMarkdown(report, []);
  assert.ok(md.startsWith(`# ${report.title}`));
  assert.ok(md.includes("## Sources"));
  const parsed = JSON.parse(exportJson(report, [])) as { title: string; lines: { id: string }[]; dropped_lines: number[]; sources: { id: string }[] };
  assert.equal(parsed.title, report.title);
  assert.equal(parsed.lines.length + parsed.dropped_lines.length, report.lines.length);
  assert.equal(parsed.sources.length, report.sources.length);
});

test("a line is marked only when the user, not an agent, last reviewed its quotes as unclear", () => {
  const line = report.lines[1];
  const by = (...who: string[]) => who.map((w) => ({ who: w, action: "claim_checked", target: "c3" }));
  assert.equal(marked(report, line, by("Skeptic")), false);
  assert.equal(marked(report, line, by("Skeptic", "user")), true);
  assert.equal(marked(report, line, by("user", "Skeptic")), false);
  assert.equal(marked(report, line, []), false);
});

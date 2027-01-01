import { test } from "node:test";
import assert from "node:assert/strict";
import {
  addClaimLink, asTower, checkDraft, findSecond, hasCheckAttempt, isSinglePaper, leansOn, mergeSecond, papersOf, places, setPapers,
  type Judged, type Record_, type RecordSource,
} from "./record.ts";
import type { Job } from "./check.ts";

const source = (id: string, authors: string[]): RecordSource => ({ id, authors, year: 2025, title: "A title", doi: null, url: null, notice: "none_found", includes: [], crossed_out: false });
const report: Record_ = {
  id: "r", title: "t",
  sources: [source("s1", ["Wang", "Fan"]), source("s2", ["Kestin"]), source("s3", [])],
  claims: [{ id: "c1", source_id: "s1", quote: "" }, { id: "c2", source_id: "s2", quote: "" }],
  lines: [
    { id: "l1", text: "a", claims: ["c1"], rests_on: [] },
    { id: "l2", text: "b", claims: ["c1", "c2"], rests_on: [] },
    { id: "l3", text: "c", claims: [], rests_on: ["l1"] },
    { id: "l4", text: "d", claims: ["c2"], rests_on: [], dropped: true },
  ],
};

test("only lines that cite a paper are in the tower, and only the papers they cite", () => {
  const t = asTower(report);
  assert.deepEqual(t.planks.map((p) => [p.id, p.papers]), [[1, [1]], [2, [1, 2]]]);
  assert.deepEqual(t.papers.map((p) => p.name), ["Wang et al. 2025", "Kestin 2025"]);
  assert.deepEqual(t.bare, ["c"]);
});

test("the backend says what falls, and a line moves to the paper it has left", () => {
  const t = asTower(report);
  const standing: Judged[] = [
    { line: "l1", state: "falls", left: [], gone: ["s1"], because: [] },
    { line: "l2", state: "check_again", left: ["s2"], gone: ["s1"], because: [] },
  ];
  assert.deepEqual([...places(report, t, standing).values()], [{ state: "falls", on: 1, at: 0 }, { state: "check", on: 2, at: 0 }]);
});

test("an unchecked line never looks like one that stands", () => {
  const standing: Judged[] = [{ line: "l1", state: "stands", left: ["s1"], gone: [], because: [] }, { line: "l2", state: "not_checked", left: [], gone: [], because: [] }];
  assert.deepEqual([...places(report, asTower(report), standing).values()].map((p) => p.state), ["stands", "not_checked"]);
});

test("the report leans on papers that are still in, and equal ones are all named", () => {
  const leaning = [{ source: "s1", falls: ["l1"], check: [] }, { source: "s2", falls: ["l2"], check: [] }, { source: "s3", falls: [], check: ["l3"] }];
  const without = (id: string) => ({ ...report, sources: report.sources.map((s) => ({ ...s, crossed_out: s.id === id })) });
  assert.deepEqual(leansOn(report, leaning).map((l) => l.source), ["s1", "s2"]);
  assert.deepEqual(leansOn(without("s1"), leaning).map((l) => l.source), ["s2"]);
  assert.deepEqual(leansOn(report, [{ source: "s1", falls: [], check: [] }]), []);
});

test("a paper new to a line gets its own unchecked claim, and claims it has are kept", async () => {
  const real = globalThis.fetch;
  const asked: { path: string; body: unknown }[] = [];
  globalThis.fetch = (async (path: string, init: RequestInit) => {
    asked.push({ path, body: JSON.parse(init.body as string) });
    return new Response(JSON.stringify({ id: "c9" }), { status: 200 });
  }) as typeof fetch;
  await setPapers(report, report.lines[0], ["s1", "s2"]);
  globalThis.fetch = real;
  assert.deepEqual(asked, [
    { path: "/api/reports/r/claims", body: { source_id: "s2", text: "a", quote: "" } },
    { path: "/api/reports/r/lines/l1/links", body: { claims: ["c1", "c9"], rests_on: [] } },
  ]);
  assert.deepEqual(papersOf(report, report.lines[1]), ["s1", "s2"]);
});

test("draft check attempt is false until a check/pdf job or saved quote exists", () => {
  const draft: Record_ = { ...report, kind: "draft" };
  assert.equal(hasCheckAttempt([], "r", draft), false);
  const question: Record_ = { ...report, kind: "question" };
  assert.equal(hasCheckAttempt([], "r", question), true);
  const withQuote: Record_ = { ...draft, claims: [{ id: "c1", source_id: "s1", quote: "Exact words." }, report.claims[1]] };
  assert.equal(hasCheckAttempt([], "r", withQuote), true);
  const checkJob: Job = { id: "j1", kind: "check", state: "done", message: null, report: "r" };
  assert.equal(hasCheckAttempt([checkJob], "r", draft), true);
  const otherReport: Job = { id: "j2", kind: "check", state: "done", message: null, report: "other" };
  assert.equal(hasCheckAttempt([otherReport], "r", draft), false);
  const secondJob: Job = { id: "j3", kind: "second", state: "done", message: null, report: "r" };
  assert.equal(hasCheckAttempt([secondJob], "r", draft), false);
});

test("single-paper check collapses sources linked by includes", () => {
  const one: Judged = { line: "l1", state: "stands", left: ["s1"], gone: [], because: [] };
  const two: Judged = { line: "l2", state: "stands", left: ["s1", "s2"], gone: [], because: [] };
  const empty: Judged = { line: "l3", state: "stands", left: [], gone: [], because: [] };
  assert.equal(isSinglePaper(report, one), true);
  assert.equal(isSinglePaper(report, two), false);
  assert.equal(isSinglePaper(report, empty), false);
  assert.equal(isSinglePaper(report, undefined), false);
  const review: Record_ = { ...report, sources: [{ ...report.sources[0], includes: ["s2"] }, report.sources[1], report.sources[2]] };
  assert.equal(isSinglePaper(review, two), true);
});

test("merging second-paper runs keeps newest result per line and latest left list", () => {
  const older: Job = {
    id: "j1", kind: "second", state: "done", message: null, report: "r",
    found: { lines: [{ line: "l1", backs: ["c2"], against: [] }, { line: "l2", backs: [], against: [] }], left: ["l3", "l4"] },
  };
  const newer: Job = {
    id: "j2", kind: "second", state: "done", message: null, report: "r",
    found: { lines: [{ line: "l2", backs: ["c3"], against: ["c4"] }], left: ["l4"] },
  };
  const other: Job = {
    id: "j3", kind: "second", state: "done", message: null, report: "other",
    found: { lines: [{ line: "l9", backs: ["c9"], against: [] }], left: [] },
  };
  // Jobs arrive newest first.
  assert.deepEqual(mergeSecond([other, newer, older], "r"), {
    lines: [
      { line: "l1", backs: ["c2"], against: [] },
      { line: "l2", backs: ["c3"], against: ["c4"] },
    ],
    left: ["l4"],
  });
  assert.equal(mergeSecond([other], "r"), null);
});

test("checkDraft, findSecond, and addClaimLink hit the expected backend routes", async () => {
  const real = globalThis.fetch;
  const asked: { path: string; method: string; body: unknown }[] = [];
  globalThis.fetch = (async (path: string, init: RequestInit) => {
    asked.push({ path, method: init.method ?? "GET", body: init.body ? JSON.parse(init.body as string) : null });
    return new Response(JSON.stringify({ id: "j1", state: "queued", message: null, report: "r" }), { status: 202 });
  }) as typeof fetch;
  await checkDraft("r");
  await findSecond("r");
  await addClaimLink(report, report.lines[0], "c2");
  globalThis.fetch = real;
  assert.deepEqual(asked, [
    { path: "/api/reports/r/check", method: "POST", body: null },
    { path: "/api/reports/r/second", method: "POST", body: null },
    { path: "/api/reports/r/lines/l1/links", method: "PUT", body: { claims: ["c1", "c2"], rests_on: [] } },
  ]);
});

import { test } from "node:test";
import assert from "node:assert/strict";
import { deleteReport, getChanges, cantSend, headline, linkOf, looking, summarize, type Report, type Standing } from "./check.ts";

const report: Report = {
  id: "r", title: "t",
  sources: [
    { id: "s1", title: "Gone", doi: "10.1/a", url: null, notice: "retracted" },
    { id: "s2", title: "Fine", doi: "10.1/b", url: null, notice: "none_found" },
  ],
  claims: [{ id: "c1", source_id: "s1", quote: "" }, { id: "c2", source_id: "s2", quote: "" }],
  lines: [
    { id: "l1", text: "a", claims: ["c1"] },
    { id: "l2", text: "b", claims: ["c2"] },
    { id: "l3", text: "c", claims: [] },
    { id: "l4", text: "d", claims: ["c1"] },
  ],
};
const standing: Standing[] = [
  { line: "l1", state: "not_checked" },
  { line: "l2", state: "not_checked" },
  { line: "l3", state: "no_source" },
  { line: "l4", state: "dropped" },
];

test("lines on a retracted paper or with no source come first, and dropped ones don't count", () => {
  const s = summarize(report, standing);
  assert.deepEqual(s.attention.map((r) => r.number), [1, 3]);
  assert.deepEqual(s.rest.map((r) => r.number), [2]);
  assert.equal(s.total, 3);
  assert.equal(s.unchecked, 2);
});

test("a line with no standing is not checked", () => {
  assert.equal(summarize(report, []).unchecked, 4);
});

test("looking stops once every DOI has an answer", () => {
  assert.equal(looking(report), false);
  assert.equal(looking({ ...report, sources: [{ ...report.sources[0], notice: "not_checked" }] }), true);
});

test("a 204 and a null answer both count as answers, and a page of HTML doesn't", async () => {
  const real = globalThis.fetch;
  const answer = (status: number, body: string | null) => {
    globalThis.fetch = (async () => new Response(body, { status })) as typeof fetch;
  };
  answer(204, null);
  assert.deepEqual(await deleteReport("r"), { ok: true, data: null });
  answer(200, "null");
  assert.deepEqual(await getChanges("r"), { ok: true, data: null });
  answer(200, "<html>");
  assert.equal((await getChanges("r")).ok, false);
  globalThis.fetch = real;
});

test("a retracted paper is named on its line, until the user crosses it out", () => {
  assert.deepEqual(summarize(report, standing).attention[0].flagged.map((s) => s.id), ["s1"]);
  const seen = { ...report, sources: report.sources.map((s) => ({ ...s, crossed_out: s.id === "s1" })) };
  assert.deepEqual(summarize(seen, standing).attention.map((r) => r.number), [3]);
});

test("a report whose papers were not looked up never sounds clean", () => {
  const open = { ...report, sources: report.sources.map((s) => ({ ...s, notice: "not_checked" as const })) };
  assert.deepEqual(headline(open, 0, 3, false), { first: "Looking up your papers…", more: [] });
  assert.equal(headline(open, 0, 3, true).first, "Nothing was checked yet.");
  assert.match(headline(open, 0, 3, true).more[0], /^2 papers couldn’t be checked for a retraction/);
  const book = { ...open, sources: [{ ...open.sources[0], doi: null }, report.sources[1]] };
  assert.deepEqual(headline(book, 0, 3, false), { first: "No problem found so far.", more: ["1 paper without a DOI was not checked for a retraction."] });
  assert.equal(headline(report, 1, 3, false).first, "1 of 3 lines needs attention.");
});

test("an empty file and one over 10 MB are not sent", () => {
  assert.match(cantSend({ size: 0 })!, /empty/);
  assert.match(cantSend({ size: 10_000_001 })!, /10 MB/);
  assert.equal(cantSend({ size: 10_000_000 }), null);
});

test("a paper with only a DOI has a link too", () => {
  assert.equal(linkOf({ url: null, doi: "10.1/a b" }), "https://doi.org/10.1/a%20b");
  assert.equal(linkOf({ url: "https://x.org", doi: "10.1/a" }), "https://x.org");
  assert.equal(linkOf({ url: null, doi: null }), null);
});

test("a retracted paper the user crossed out no longer asks for attention", () => {
  const crossed = { ...report, sources: [{ ...report.sources[0], crossed_out: true }, report.sources[1]] };
  assert.deepEqual(summarize(crossed, standing).attention.map((r) => r.number), [3]);
});

test("a paper with only a DOI still has a link", () => {
  assert.equal(linkOf(report.sources[0]), "https://doi.org/10.1/a");
  assert.equal(linkOf({ ...report.sources[0], doi: "10.1/a#b" }), "https://doi.org/10.1/a%23b");
  assert.equal(linkOf({ ...report.sources[0], url: "https://x.test" }), "https://x.test");
  assert.equal(linkOf({ ...report.sources[0], doi: null }), null);
});

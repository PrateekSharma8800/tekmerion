import { test } from "node:test";
import assert from "node:assert/strict";
import { deleteReport, getChanges, linkOf, looking, summarize, type Report, type Standing } from "./check.ts";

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

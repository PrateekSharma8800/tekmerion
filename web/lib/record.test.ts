import { test } from "node:test";
import assert from "node:assert/strict";
import { asTower, places, type Judged, type Record_, type RecordSource } from "./record.ts";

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

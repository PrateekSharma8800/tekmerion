import assert from "node:assert/strict";
import test from "node:test";
import { parseDraft } from "./draft.ts";
import { build, fallen, SAMPLE, shortName, stack, stand, weakest } from "./tower.ts";

const make = (text: string) => { const d = parseDraft(text); return build(d.lines, d.refs); };
const REFS = "\n\nReferences\n[1] Ay (2001). First. https://doi.org/10.1000/a\n[2] Bee (2002). Second. https://doi.org/10.1000/b\n[3] Ay (2001). First, again. https://doi.org/10.1000/A";

test("the sample stands on its first paper", () => {
  const t = make(SAMPLE);
  assert.deepEqual(weakest(t), { ids: [1], falls: 3 });
  assert.deepEqual([t.planks.length, t.bare.length, t.papers.length], [6, 1, 4]);
  assert.equal(t.papers[0].name, "Wang and Fan 2025");
});
test("a line falls only when all its papers are out", () => {
  const t = make("One helps [1]. Both help [1, 2]. None said." + REFS);
  assert.deepEqual(fallen(t, new Set([1])).map((l) => l.id), [1]);
  assert.deepEqual(fallen(t, new Set([1, 2])).map((l) => l.id), [1, 2]);
  assert.deepEqual(stand(t.planks[1], new Set([1])), { state: "stands", left: [2], gone: [1] });
  assert.deepEqual(t.bare, ["None said."]);
});
test("the same paper listed twice is one paper", () => {
  const t = make("It helps [1, 3]. Another [2]." + REFS);
  assert.deepEqual(t.planks[0].papers, [1]);
  assert.deepEqual(t.papers.map((p) => p.ns), [[1, 3], [2]]);
  assert.equal(fallen(t, new Set([1])).length, 1);
});
test("level papers are all named, and none when every line has a second one", () => {
  assert.deepEqual(weakest(make("It helps [1]. Another [2]." + REFS)), { ids: [1, 2], falls: 1 });
  assert.deepEqual(weakest(make("It helps [1, 2]. Another [1, 2]." + REFS)), { ids: [], falls: 0 });
});
test("a number that is not in the list is shown, not dropped", () => {
  const t = make("It helps [9]." + REFS);
  assert.deepEqual(t.papers.map((p) => [p.id, p.listed]), [[9, false]]);
});
test("a line moves to its other paper, and stacks don't overlap", () => {
  const t = make("One [1]. Two [1, 2]. Three [2]." + REFS);
  const place = (out: number[]) => [...stack(t, new Set(out)).values()].map((p) => [p.on, p.at, p.state]);
  assert.deepEqual(place([]), [[1, 0, "stands"], [1, 1, "stands"], [2, 0, "stands"]]);
  assert.deepEqual(place([1]), [[1, 0, "falls"], [2, 0, "stands"], [2, 1, "stands"]]);
});
test("names come from the reference, and are never made up", () => {
  assert.equal(shortName("Kestin et al. (2025). AI tutoring outperforms."), "Kestin et al. 2025");
  assert.equal(shortName("Smith, J., & Rao, K. 2019. A title."), "Smith, J., & Rao, K. 2019");
  assert.equal(shortName("A book with no year https://x.test/1"), "A book with no year");
  assert.ok(shortName("x".repeat(90)).length <= 42);
});

import { test } from "node:test";
import assert from "node:assert/strict";
import { addRun, fromLog, fromRuns, type Entry } from "./watch.ts";
import type { Run } from "./run.ts";

const row = (who: string, action: string, detail: unknown): Entry => ({ n: 1, at: "", who, action, target: "", detail });

test("rows by one agent doing one thing are one step", () => {
  const steps = fromLog([
    row("Discovery", "source_added", { title: "A" }),
    row("Discovery", "source_added", { title: "B" }),
    row("Discovery", "step", "Searched arXiv: 0 papers"),
    row("user", "crossed_out", { title: "A" }),
  ]);
  assert.deepEqual(steps.map((s) => [s.who[0], s.headline, s.items, s.alarm]), [
    ["Discovery", "Found 2 papers", ["A", "B"], false],
    ["Discovery", "Searched", ["Searched arXiv: 0 papers"], false],
    ["You", "A paper was crossed out", ["A"], true],
  ]);
});

test("a retraction found by the lookup is said out loud", () => {
  const [step] = fromLog([
    row("Retraction check", "source_checked", { title: "A", notice: "retracted" }),
    row("Retraction check", "source_checked", { title: "B", notice: "none_found" }),
  ]);
  assert.deepEqual([step.headline, step.items, step.alarm], ["Found 1 retracted paper", ["A"], true]);
});

test("a run is added only when it changed, and a repair stands out", () => {
  const run: Run = { id: "r", question: "q", plan: ["p"], state: "awaiting_approval", targets: [], repair: [], crossed_out: [], tries: 0, sources: [], claims: [], lines: [] };
  const seen = addRun([], run);
  assert.equal(addRun(seen, { ...run }), seen);
  const both = addRun(seen, { ...run, state: { working: "search" }, targets: ["p"], repair: ["l1"] });
  assert.deepEqual(fromRuns(both).map((s) => [s.who, s.alarm]), [[["Planner"], false], [["Discovery", "Extractor"], true]]);
});

test("only Discovery's notes are called a search", () => {
  const steps = fromLog([row("Discovery", "step", "Searched arXiv: 0 papers"), row("Extractor", "step", "s3 was found but not used: it would not open")]);
  assert.deepEqual(steps.map((s) => s.headline), ["Searched", "Couldn’t use 1 paper"]);
});

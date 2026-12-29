import assert from "node:assert/strict";
import { test } from "node:test";
import { addPdf, MAX_PDF } from "./pdf.ts";

const pdf = (size = 10) => new File([new Uint8Array(size)], "paper.pdf", { type: "application/pdf" });

test("an empty or too big file is not sent", async (t) => {
  const asked = t.mock.method(globalThis, "fetch", async () => Response.json({}));
  for (const file of [pdf(0), pdf(MAX_PDF + 1)]) assert.equal((await addPdf("r", "s", file)).ok, false);
  assert.equal(asked.mock.callCount(), 0);
});

test("409 asks the user, and sure is sent only after they say so", async (t) => {
  const sent: FormData[] = [];
  t.mock.method(globalThis, "fetch", async (_: string, init: RequestInit) => {
    sent.push(init.body as FormData);
    return sent.length === 1
      ? Response.json({ error: "this file doesn't look like the paper" }, { status: 409 })
      : Response.json({ id: "run 1", state: "queued" }, { status: 202 });
  });
  const first = await addPdf("r", "s", pdf());
  assert.ok(!first.ok && first.unsure);
  const second = await addPdf("r", "s", pdf(), true);
  assert.ok(second.ok && second.job.id === "run 1");
  assert.deepEqual(sent.map((f) => f.get("sure")), [null, "true"]);
});

import assert from "node:assert/strict";
import { test } from "node:test";
import { addComment, linkFor, openShared } from "./share.ts";

test("the key is after # in the link, and in a header in the calls", async (t) => {
  assert.equal(linkFor("https://example.com", "abc"), "https://example.com/shared#abc");
  const asked: [string, RequestInit][] = [];
  t.mock.method(globalThis, "fetch", async (url: string, init: RequestInit) => {
    asked.push([url, init]);
    return Response.json({});
  });
  await openShared("abc");
  await addComment("abc", "line 1", "Dr Rao", "Check this");
  assert.deepEqual(asked.map(([url]) => url), ["/api/shared", "/api/shared/comments"]);
  for (const [, init] of asked) assert.equal((init.headers as Record<string, string>).Authorization, "Bearer abc");
  assert.deepEqual(JSON.parse(String(asked[1][1].body)), { line: "line 1", name: "Dr Rao", text: "Check this" });
});

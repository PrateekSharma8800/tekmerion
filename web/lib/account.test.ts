import { test, afterEach } from "node:test";
import assert from "node:assert/strict";
import { changePassword, deleteAccount, forgotPassword, getSession, googleWhy, nextPath, NO_SERVER, resetPassword, signIn, signOut, signUp } from "./account.ts";

const real = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = real;
});

// Stands in for the backend: answers once and remembers what was asked.
function backend(status: number, body: unknown) {
  const asked: { path: string; method?: string; body?: unknown }[] = [];
  globalThis.fetch = (async (path: string, init: RequestInit) => {
    asked.push({ path, method: init.method, body: init.body && JSON.parse(init.body as string) });
    return new Response(status === 204 ? null : typeof body === "string" ? body : JSON.stringify(body), { status });
  }) as typeof fetch;
  return asked;
}

test("a new account and a sign-in send only the email and the password", async () => {
  let asked = backend(201, { email: "a@b.in" });
  assert.deepEqual(await signUp("a@b.in", "long enough"), { ok: true, email: "a@b.in" });
  assert.deepEqual(asked, [{ path: "/api/account", method: "POST", body: { email: "a@b.in", password: "long enough" } }]);

  asked = backend(200, { email: "a@b.in" });
  assert.deepEqual(await signIn("a@b.in", "long enough"), { ok: true, email: "a@b.in" });
  assert.equal(asked[0].path, "/api/session");
});

test("the backend's reason is shown as a sentence", async () => {
  backend(400, { error: "there is already an account with this email" });
  assert.deepEqual(await signUp("a@b.in", "long enough"), { ok: false, why: "There is already an account with this email." });
});

test("an answer that isn't the backend's says the server wasn't reached", async () => {
  backend(502, "<html>Bad gateway</html>");
  assert.deepEqual(await signIn("a@b.in", "long enough"), { ok: false, why: NO_SERVER });
  globalThis.fetch = (async () => {
    throw new TypeError("offline");
  }) as typeof fetch;
  assert.deepEqual(await signIn("a@b.in", "long enough"), { ok: false, why: NO_SERVER });
});

test("only a 401 means signed out", async () => {
  backend(200, { email: "a@b.in" });
  assert.deepEqual(await getSession(), { state: "in", email: "a@b.in", hasPassword: true });
  backend(200, { email: "a@b.in", has_password: false });
  assert.deepEqual(await getSession(), { state: "in", email: "a@b.in", hasPassword: false });
  backend(401, { error: "sign in first" });
  assert.deepEqual(await getSession(), { state: "out" });
  backend(404, "not found");
  assert.deepEqual(await getSession(), { state: "unavailable" });
});

test("nextPath only allows same-origin paths", () => {
  assert.equal(nextPath("?next=%2Fcheck%23report%3Dr1"), "/check#report=r1");
  assert.equal(nextPath("?next=https://evil.example"), null);
  assert.equal(nextPath("?next=//evil.example"), null);
  assert.equal(nextPath("?next=/\\evil"), null);
  assert.equal(nextPath(""), null);
});

test("password reset, change and account deletion talk to the expected endpoints", async () => {
  let asked = backend(202, null);
  assert.deepEqual(await forgotPassword("a@b.in"), { ok: true });
  assert.deepEqual(asked[0], { path: "/api/account/forgot", method: "POST", body: { email: "a@b.in" } });

  asked = backend(200, { email: "a@b.in" });
  assert.deepEqual(await resetPassword("k123", "long enough"), { ok: true, email: "a@b.in" });
  assert.deepEqual(asked[0], { path: "/api/account/reset", method: "POST", body: { key: "k123", new_password: "long enough" } });

  asked = backend(204, null);
  assert.deepEqual(await changePassword(undefined, "new password"), { ok: true });
  assert.deepEqual(asked[0], { path: "/api/account/password", method: "PUT", body: { new_password: "new password" } });

  asked = backend(403, { error: "sign in again" });
  assert.deepEqual(await deleteAccount(undefined), { ok: false, status: 403, why: "Sign in again." });
});

test("signing out is done only when the backend says so", async () => {
  const asked = backend(204, null);
  assert.equal(await signOut(), null);
  assert.equal(asked[0].method, "DELETE");
  backend(500, "oops");
  assert.equal(await signOut(), NO_SERVER);
});

test("each word Google sign-in comes back with is explained, and any other says nothing", () => {
  assert.match(googleWhy("?google=taken"), /already has an account with a password/);
  for (const word of ["cancelled", "busy", "failed"]) assert.ok(googleWhy(`?google=${word}`));
  assert.equal(googleWhy("?google=toString"), "");
  assert.equal(googleWhy(""), "");
});

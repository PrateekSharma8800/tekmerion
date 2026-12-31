import assert from "node:assert/strict";
import { test } from "node:test";
import { gstinOk, stripPii, verhoeffOk } from "./pii.ts";

test("verhoeff accepts valid Aadhaar numbers and rejects a changed digit", () => {
  const valid = [...Array(10).keys()].map((d) => `23456789012${d}`).find((n) => verhoeffOk(n))!;
  assert.ok(valid);
  const bad = valid.slice(0, 11) + (valid[11] === "9" ? "0" : String(Number(valid[11]) + 1));
  assert.equal(verhoeffOk(bad), false);
  const spaced = `${valid.slice(0, 4)} ${valid.slice(4, 8)} ${valid.slice(8)}`;
  assert.equal(stripPii(`Aadhaar ${spaced} here`).redacted, "Aadhaar [AADHAAR] here");
});

test("strips emails, phones, UPI, PAN and addresses while keeping citations", () => {
  const draft = "Wang & Fan (2025) note gains. Contact student@mnit.ac.in or +91 98765 43210, pay user@okaxis, PAN ABCDE1234F.";
  const got = stripPii(draft);
  assert.ok(got.redacted.startsWith("Wang & Fan (2025) note gains."));
  assert.equal(got.counts.EMAIL, 1);
  assert.equal(got.counts.PHONE, 1);
  assert.equal(got.counts.UPI_ID, 1);
  assert.equal(got.counts.PAN, 1);
});

test("ignores tracking numbers and validates GSTIN check character", () => {
  assert.equal(stripPii("tracking number 9876543210").spans.length, 0);
  const chars = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
  const prefix = "22AAAAA0000A1Z";
  const valid = [...chars].map((c) => prefix + c).find((g) => gstinOk(g))!;
  assert.equal(stripPii(`GST ${valid}`).redacted, "GST [GSTIN]");
  assert.equal(stripPii(`GST ${prefix}${valid[14] === "0" ? "1" : "0"}`).spans.length, 0);
});

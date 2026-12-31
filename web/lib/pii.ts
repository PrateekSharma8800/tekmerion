// In-browser personal-detail remover ported from ekido-ai/ekido-web (`pii/src/lib.rs`).
// Skips name-list matching on purpose so academic author citations (e.g. "Sharma, 2024")
// are never stripped. This is a safety net, never a guarantee that nothing personal is left.

export type PiiKind = "GSTIN" | "EMAIL" | "UPI_ID" | "AADHAAR" | "PAN" | "PHONE" | "ADDRESS";
export type PiiSpan = { start: number; end: number; type: PiiKind };
export type Stripped = { redacted: string; spans: PiiSpan[]; counts: Partial<Record<PiiKind, number>> };

const D = [
  [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
  [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
  [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
  [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
  [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
  [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
  [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
  [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
  [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
  [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
];
const P = [
  [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
  [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
  [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
  [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
  [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
  [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
  [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
  [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
];
const GST_CHARS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const RANK: Record<PiiKind, number> = { GSTIN: 0, EMAIL: 1, UPI_ID: 2, AADHAAR: 3, PAN: 4, PHONE: 5, ADDRESS: 6 };

const NOT_A_PHONE = ["tracking", "awb", "waybill", "courier", "reference", "ref no", "consignment", "docket", "invoice no", "ट्रैकिंग", "कूरियर", "संदर्भ"];
const IS_A_PHONE = ["phone", "mobile", "call", "contact", "whatsapp", "number is", "ph ", "ph:"];
const NOT_A_PAN = ["coupon", "promo", "voucher", "code", "offer", "discount", "कूपन", "कोड"];

export function verhoeffOk(digits: string): boolean {
  if (!digits || !/^\d+$/.test(digits)) return false;
  let check = 0;
  for (let i = 0; i < digits.length; i++) {
    const d = digits.charCodeAt(digits.length - 1 - i) - 48;
    check = D[check][P[i % 8][d]];
  }
  return check === 0;
}

export function gstinOk(g: string): boolean {
  if (g.length !== 15) return false;
  let total = 0;
  for (let i = 0; i < 14; i++) {
    const v = GST_CHARS.indexOf(g[i]);
    if (v < 0) return false;
    const w = v * (i % 2 === 0 ? 1 : 2);
    total += Math.floor(w / 36) + (w % 36);
  }
  return GST_CHARS[(36 - (total % 36)) % 36] === g[14];
}

const isAlnum = (ch: string | undefined) => !!ch && /[\p{L}\p{N}]/u.test(ch);
const isDigit = (ch: string | undefined) => !!ch && ch >= "0" && ch <= "9";
const hasCue = (ctx: string, cues: string[]) => cues.some((c) => ctx.includes(c));
const saysPan = (before: string) =>
  before
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean)
    .slice(-3)
    .some((w) => w === "pan" || w === "पैन");

function findAll(re: RegExp, source: string, fn: (a: number, b: number, raw: string) => void) {
  re.lastIndex = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(source)) !== null) {
    fn(m.index, m.index + m[0].length, m[0]);
  }
}

export function detectPii(source: string): PiiSpan[] {
  const all: PiiSpan[] = [];

  findAll(/[0-9]{2}[A-Z]{5}[0-9]{4}[A-Z][1-9A-Z]Z[0-9A-Z]/g, source, (a, b, raw) => {
    if (!isAlnum(source[a - 1]) && !isAlnum(source[b]) && gstinOk(raw)) all.push({ start: a, end: b, type: "GSTIN" });
  });
  findAll(/[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}/g, source, (a, b) => {
    all.push({ start: a, end: b, type: "EMAIL" });
  });
  findAll(/[A-Za-z0-9._-]{2,}@[A-Za-z][A-Za-z0-9]+/g, source, (a, b) => {
    const nextIsDomain = source[b] === "." && isAlnum(source[b + 1]);
    if (!nextIsDomain) all.push({ start: a, end: b, type: "UPI_ID" });
  });
  findAll(/[0-9]{4}[ -]?[0-9]{4}[ -]?[0-9]{4}/g, source, (a, b, raw) => {
    const digits = raw.replace(/\D/g, "");
    if (!isDigit(source[a - 1]) && !isDigit(source[b]) && source[a - 1] !== "+" && digits.length === 12 && verhoeffOk(digits)) {
      all.push({ start: a, end: b, type: "AADHAAR" });
    }
  });
  findAll(/[A-Z]{5}[0-9]{4}[A-Z]/g, source, (a, b, raw) => {
    const before = source.slice(Math.max(0, a - 25), a).toLowerCase();
    if (!isAlnum(source[a - 1]) && !isAlnum(source[b]) && ("PCHABGJLFT".includes(raw[3]) || saysPan(before)) && !hasCue(before, NOT_A_PAN)) {
      all.push({ start: a, end: b, type: "PAN" });
    }
  });
  findAll(/(?:\+91[ -]?|91[ -]?|0)?[5-9][0-9]{4}[ -]?[0-9]{5}/g, source, (a, b, raw) => {
    if (isDigit(source[a - 1]) || isDigit(source[b]) || isAlnum(source[a - 1])) return;
    const digits = raw.replace(/\D/g, "");
    if (digits.length >= 10 && digits[digits.length - 10] === "5" && raw.startsWith("5") && !/[ -]/.test(raw)) return;
    const before = source.slice(Math.max(0, a - 30), a).toLowerCase();
    const near = source.slice(Math.max(0, a - 12), a).toLowerCase();
    if (hasCue(before, NOT_A_PHONE) && !hasCue(near, IS_A_PHONE)) return;
    all.push({ start: a, end: b, type: "PHONE" });
  });
  findAll(/(?:Flat|House No\.?|House|Plot|Shop|Door No\.?|Room)\s*[0-9]+[A-Za-z]?(?:[ ,]+[A-Za-z0-9][A-Za-z0-9 ]{1,30}?){1,4}?[ ,]+[1-9][0-9]{5}/g, source, (a, b) => {
    if (!isDigit(source[b])) all.push({ start: a, end: b, type: "ADDRESS" });
  });
  findAll(/(?:फ्लैट|मकान|प्लॉट|दुकान)\s*[0-9]+(?:[ ,]+[\u0900-\u097F0-9][\u0900-\u097F0-9 ]{1,30}?){1,4}?[ ,]+[1-9][0-9]{5}/gu, source, (a, b) => {
    if (!isDigit(source[b])) all.push({ start: a, end: b, type: "ADDRESS" });
  });

  all.sort((x, y) => RANK[x.type] - RANK[y.type] || x.start - y.start || y.end - x.end);
  const kept: PiiSpan[] = [];
  for (const span of all) {
    if (kept.every((k) => span.end <= k.start || span.start >= k.end)) kept.push(span);
  }
  return kept.sort((x, y) => x.start - y.start);
}

export function stripPii(source: string): Stripped {
  const spans = detectPii(source);
  const counts: Partial<Record<PiiKind, number>> = {};
  let redacted = "";
  let at = 0;
  for (const span of spans) {
    redacted += source.slice(at, span.start) + `[${span.type}]`;
    counts[span.type] = (counts[span.type] ?? 0) + 1;
    at = span.end;
  }
  redacted += source.slice(at);
  return { redacted, spans, counts };
}

// Adding the PDF of a paper we couldn't open ("Adding a PDF" in crates/app/README.md).
import { NO_ANSWER, type Job } from "./check.ts";

export const MAX_PDF = 10 * 1024 * 1024;

// `unsure`: the file doesn't look like the cited paper. Nothing was sent on, and the user decides.
export type Added = { ok: true; job: Job } | { ok: false; why: string; unsure?: boolean };

// The backend says why in plain words, without a capital or a full stop.
export const sentence = (s: string) => s.charAt(0).toUpperCase() + s.slice(1) + (/[.!?]$/.test(s) ? "" : ".");

export async function addPdf(report: string, source: string, file: File, sure = false): Promise<Added> {
  if (!file.size) return { ok: false, why: "That file is empty." };
  if (file.size > MAX_PDF) return { ok: false, why: "That file is over 10 MB." };
  const form = new FormData();
  form.append("file", file);
  if (sure) form.append("sure", "true");
  try {
    const res = await fetch(`/api/reports/${encodeURIComponent(report)}/sources/${encodeURIComponent(source)}/pdf`, { method: "POST", body: form });
    const said = (await res.json().catch(() => null)) as (Job & { error?: string }) | null;
    if (res.ok && said?.id) return { ok: true, job: said };
    return { ok: false, why: said?.error ? sentence(said.error) : NO_ANSWER, unsure: res.status === 409 };
  } catch {
    return { ok: false, why: NO_ANSWER };
  }
}

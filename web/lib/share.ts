// Sharing a report with a supervisor ("Sharing" in crates/server/README.md).
import { call, type Standing } from "./check.ts";
import type { Record_ } from "./record.ts";

export type Share = { key: string; made_at: string };
export type Comment = { n: number; line: string; name: string; text: string; at: string };
export type Shared = { report: Record_; standing: Standing[]; comments: Comment[] };

export const MAX_NAME = 100;
export const MAX_COMMENT = 2000;

const at = encodeURIComponent;
const share = <T>(report: string, method = "GET") => call<T>(`/api/reports/${at(report)}/share`, { method });

export const getShare = (report: string) => share<Share | null>(report);
export const startSharing = (report: string) => share<Share>(report, "PUT");
export const stopSharing = (report: string) => share<null>(report, "DELETE");
export const getComments = (report: string) => call<Comment[]>(`/api/reports/${at(report)}/comments`);
export const deleteComment = (report: string, n: number) => call<null>(`/api/reports/${at(report)}/comments/${n}`, { method: "DELETE" });

/** What is after # is never sent to a server, so the key stays out of their logs. */
export const linkFor = (origin: string, key: string) => `${origin}/shared#${key}`;

// Whoever has the link needs no account: the key goes in a header.
const bearer = (key: string) => ({ Authorization: `Bearer ${key}` });
export const openShared = (key: string) => call<Shared>("/api/shared", { headers: bearer(key) });
export const addComment = (key: string, line: string, name: string, text: string) =>
  call<Comment>("/api/shared/comments", {
    method: "POST",
    headers: { ...bearer(key), "Content-Type": "application/json" },
    body: JSON.stringify({ line, name, text }),
  });

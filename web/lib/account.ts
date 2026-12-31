// The account calls of the backend (see crates/server/README.md). The browser keeps the sign-in
// cookie by itself, so nothing here reads or saves it.

export type Session =
  | { state: "in"; email: string; hasPassword: boolean }
  | { state: "out" }
  | { state: "unavailable" };
export type Answer = { ok: true; email: string } | { ok: false; why: string };
export type Done = { ok: true } | { ok: false; status: number; why: string };

export const NO_SERVER = "We couldn’t reach the server. Try again in a moment.";

type Reply = { status: number; email?: string; has_password?: boolean; error?: string };

// Null when there is no answer at all. An answer that isn't JSON keeps only its status.
async function call(path: string, method: string, body?: object): Promise<Reply | null> {
  try {
    const res = await fetch(path, {
      method,
      cache: "no-store",
      ...(body && { headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }),
    });
    const said: unknown = await res.json().catch(() => null);
    return { ...(typeof said === "object" ? (said as Omit<Reply, "status">) : null), status: res.status };
  } catch {
    return null;
  }
}

// The backend says why in plain words, without a capital or a full stop.
const sentence = (s: string) => s[0].toUpperCase() + s.slice(1) + (/[.!?]$/.test(s) ? "" : ".");

const answer = (reply: Reply | null): Answer =>
  reply && reply.status < 300 && reply.email
    ? { ok: true, email: reply.email }
    : { ok: false, why: reply?.error ? sentence(reply.error) : NO_SERVER };

const done = (reply: Reply | null, ok: (status: number) => boolean): Done =>
  reply && ok(reply.status)
    ? { ok: true }
    : { ok: false, status: reply?.status ?? 0, why: reply?.error ? sentence(reply.error) : NO_SERVER };

// Same-origin redirect target only (blocks protocol-relative or external URLs).
export const nextPath = (search: string): string | null => {
  const next = new URLSearchParams(search).get("next") ?? "";
  return next.startsWith("/") && !next.startsWith("//") && !next.includes("\\") ? next : null;
};

// Signing in with Google comes back to /sign-in?google=<word> when it didn't work (crates/server/README.md).
const GOOGLE: Record<string, string> = {
  taken: "This email already has an account with a password. Sign in with that.",
  cancelled: "You went back before choosing an account.",
  busy: "Too many new accounts right now. Try again in an hour.",
  failed: "That didn’t work. Try again.",
};
export const googleWhy = (search: string) => {
  const word = new URLSearchParams(search).get("google") ?? "";
  return Object.hasOwn(GOOGLE, word) ? GOOGLE[word] : "";
};

export async function getSession(): Promise<Session> {
  const reply = await call("/api/session", "GET");
  if (reply?.status === 200 && reply.email) {
    return { state: "in", email: reply.email, hasPassword: reply.has_password !== false };
  }
  return { state: reply?.status === 401 ? "out" : "unavailable" };
}

export const signUp = async (email: string, password: string) => answer(await call("/api/account", "POST", { email, password }));

export const signIn = async (email: string, password: string) => answer(await call("/api/session", "POST", { email, password }));

export const forgotPassword = async (email: string) => done(await call("/api/account/forgot", "POST", { email }), (s) => s === 202 || s === 200);

export const resetPassword = async (key: string, newPassword: string) =>
  answer(await call("/api/account/reset", "POST", { key, new_password: newPassword }));

export const changePassword = async (password: string | undefined, newPassword: string) =>
  done(await call("/api/account/password", "PUT", { ...(password ? { password } : {}), new_password: newPassword }), (s) => s === 204);

export const deleteAccount = async (password: string | undefined) =>
  done(await call("/api/account", "DELETE", password ? { password } : {}), (s) => s === 204);

/** Null when signed out, or else why it didn't work. */
export async function signOut(): Promise<string | null> {
  const reply = await call("/api/session", "DELETE");
  return reply?.status === 204 ? null : reply?.error ? sentence(reply.error) : NO_SERVER;
}

// The account calls of the backend (see crates/server/README.md). The browser keeps the sign-in
// cookie by itself, so nothing here reads or saves it.

export type Session = { state: "in"; email: string } | { state: "out" } | { state: "unavailable" };
export type Answer = { ok: true; email: string } | { ok: false; why: string };

export const NO_SERVER = "We couldn’t reach the server. Try again in a moment.";

type Reply = { status: number; email?: string; error?: string };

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
  if (reply?.status === 200 && reply.email) return { state: "in", email: reply.email };
  return { state: reply?.status === 401 ? "out" : "unavailable" };
}

export const signUp = async (email: string, password: string) => answer(await call("/api/account", "POST", { email, password }));

export const signIn = async (email: string, password: string) => answer(await call("/api/session", "POST", { email, password }));

/** Null when signed out, or else why it didn't work. */
export async function signOut(): Promise<string | null> {
  const reply = await call("/api/session", "DELETE");
  return reply?.status === 204 ? null : reply?.error ? sentence(reply.error) : NO_SERVER;
}

"use client";

import Link from "next/link";
import { useEffect, useState, type FormEvent } from "react";
import { getSession, NO_SERVER, signIn, signOut, signUp, type Session } from "../../lib/account";

// A plain screen for now. What it does is in lib/account.ts, so its look can change on its own.
export default function Account() {
  const [session, setSession] = useState<Session | null>(null);
  const [making, setMaking] = useState(false);
  const [sending, setSending] = useState(false);
  const [why, setWhy] = useState("");

  const look = () => getSession().then(setSession);
  useEffect(() => {
    void look();
  }, []);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    setSending(true);
    setWhy("");
    const answer = await (making ? signUp : signIn)(String(form.get("email")), String(form.get("password")));
    setSending(false);
    if (answer.ok) setSession({ state: "in", email: answer.email });
    else setWhy(answer.why);
  }

  async function leave() {
    setSending(true);
    const failed = await signOut();
    setSending(false);
    setWhy(failed ?? "");
    if (failed) return;
    setMaking(false);
    setSession({ state: "out" });
  }

  return (
    <div className="sx account">
      <main>
        <Link href="/" className="account-home">← Tekmerion</Link>
        <h1>{session?.state === "in" ? "Your account" : making ? "Make an account" : "Sign in"}</h1>

        {!session && <p role="status">Checking…</p>}

        {session?.state === "unavailable" && (
          <>
            <p role="alert">{NO_SERVER}</p>
            <button type="button" onClick={() => { setSession(null); void look(); }}>Try again</button>
          </>
        )}

        {session?.state === "in" && (
          <>
            <p role="status">Signed in as <b>{session.email}</b></p>
            {why && <p className="account-why" role="alert">{why}</p>}
            <button type="button" onClick={leave} disabled={sending}>Sign out</button>
          </>
        )}

        {session?.state === "out" && (
          <>
            <form onSubmit={submit}>
              <label>Email<input name="email" type="email" autoComplete="email" required /></label>
              <label>
                {making ? "Password, 10 characters or more" : "Password"}
                <input name="password" type="password" autoComplete={making ? "new-password" : "current-password"} minLength={making ? 10 : undefined} required />
              </label>
              {why && <p className="account-why" role="alert">{why}</p>}
              <button type="submit" className="account-go" disabled={sending}>{sending ? "One moment…" : making ? "Make an account" : "Sign in"}</button>
            </form>
            <button type="button" className="account-other" onClick={() => { setMaking(!making); setWhy(""); }}>
              {making ? "I already have an account" : "Make a new account"}
            </button>
          </>
        )}
      </main>
    </div>
  );
}

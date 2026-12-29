"use client";

import Link from "next/link";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { getSession, NO_SERVER, signIn, signOut, signUp, type Session } from "../../lib/account";
import { ThemeButton } from "../sentry/ui";

// The screen only. What it does is in lib/account.ts.
// With `home`, this stands in front of the home page: it shows once someone is signed in.
export default function Account({ home }: { home?: ReactNode }) {
  const [session, setSession] = useState<Session | null>(null);
  const [making, setMaking] = useState(home !== undefined);
  const [sending, setSending] = useState(false);
  const [why, setWhy] = useState("");
  const [shown, setShown] = useState(false);
  const [skipped, setSkipped] = useState(false);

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

  // Without the server nobody can sign in, so the demo stays open.
  if (home !== undefined && (skipped || session?.state === "in" || session?.state === "unavailable")) return home;

  return (
    <div className="sx account">
      <div className="account-theme"><ThemeButton /></div>
      <section className="account-art">
        <h1><Link href="/">Tekmerion</Link></h1>
        <p>Cross out a source. See what falls.</p>
      </section>
      <main>
        <h2>{session?.state === "in" ? "Your account" : making ? "Make an account" : "Welcome back"}</h2>

        {!session && <p role="status">Checking…</p>}

        {session?.state === "unavailable" && (
          <div className="account-off">
            <p role="alert">{NO_SERVER}</p>
            <button type="button" onClick={() => { setSession(null); void look(); }}>Try again</button>
          </div>
        )}

        {session?.state === "in" && (
          <>
            <p role="status">Signed in as <b>{session.email}</b></p>
            {why && <p className="account-why" role="alert">{why}</p>}
            <Link href="/check" className="account-next">Check a draft or ask a question</Link>
            <button type="button" onClick={leave} disabled={sending}>Sign out</button>
          </>
        )}

        {session && session.state !== "in" && (
          <>
            <div className="account-tabs" role="group" aria-label="Sign in or make an account">
              {[false, true].map((make) => (
                <button key={String(make)} type="button" aria-pressed={making === make} onClick={() => { setMaking(make); setWhy(""); }}>
                  {make ? "Make an account" : "Sign in"}
                </button>
              ))}
            </div>
            <form onSubmit={submit}>
              <label>Email<input name="email" type="email" autoComplete="email" required /></label>
              <div className="account-password">
                <label htmlFor="password">{making ? "Password, 10 characters or more" : "Password"}</label>
                <input id="password" name="password" type={shown ? "text" : "password"} autoComplete={making ? "new-password" : "current-password"} minLength={making ? 10 : undefined} required />
                <button type="button" aria-pressed={shown} aria-label="Show password" onClick={() => setShown(!shown)}>{shown ? "Hide" : "Show"}</button>
              </div>
              {why && <p className="account-why" role="alert">{why}</p>}
              <button type="submit" className="account-go" disabled={sending}>{sending ? "One moment…" : making ? "Make an account" : "Sign in"}</button>
            </form>
          </>
        )}
      </main>
      {home !== undefined && <button type="button" className="account-skip" onClick={() => setSkipped(true)}>Skip, see the demo</button>}
      <Link href="/privacy" className="account-privacy">Privacy</Link>
    </div>
  );
}

"use client";

import Link from "next/link";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import {
  changePassword, deleteAccount, forgotPassword, getSession, googleWhy, nextPath, NO_SERVER,
  signIn, signOut, signUp, type Session,
} from "../../lib/account";
import { ThemeButton } from "../sentry/ui";

// Google's "G" in its own four colours, drawn here so nothing is loaded from Google.
const GoogleMark = () => (
  <svg width="20" height="20" viewBox="0 0 48 48" aria-hidden="true">
    <path fill="#EA4335" d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z" />
    <path fill="#4285F4" d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6c4.51-4.18 7.09-10.36 7.09-17.65z" />
    <path fill="#FBBC05" d="M10.53 28.59c-.48-1.45-.76-2.99-.76-4.59s.27-3.14.76-4.59l-7.98-6.19C.92 16.46 0 20.12 0 24c0 3.88.92 7.54 2.56 10.78l7.97-6.19z" />
    <path fill="#34A853" d="M24 48c6.48 0 11.93-2.13 15.89-5.81l-7.73-6c-2.15 1.45-4.92 2.3-8.16 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48z" />
  </svg>
);

// The screen only. What it does is in lib/account.ts.
// With `home`, this stands in front of the home page: it shows once someone is signed in.
export default function Account({ home }: { home?: ReactNode }) {
  const [session, setSession] = useState<Session | null>(null);
  const [making, setMaking] = useState(home !== undefined);
  const [sending, setSending] = useState(false);
  const [why, setWhy] = useState("");
  const [shown, setShown] = useState(false);
  const [skipped, setSkipped] = useState(false);
  const [forgotOpen, setForgotOpen] = useState(false);
  const [notice, setNotice] = useState("");
  const [reAuth, setReAuth] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [target, setTarget] = useState("/check");

  const look = () => getSession().then(setSession);
  useEffect(() => {
    void look().then(() => {
      setWhy(googleWhy(location.search));
      const next = nextPath(location.search);
      if (next) setTarget(next);
    });
  }, []);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    setSending(true);
    setWhy("");
    setNotice("");
    const answer = await (making ? signUp : signIn)(String(form.get("email")), String(form.get("password")));
    setSending(false);
    if (answer.ok) {
      if (home === undefined) {
        const next = nextPath(location.search);
        if (next) {
          location.assign(next);
          return;
        }
      }
      const nextSession = await getSession();
      setSession(nextSession.state === "in" ? nextSession : { state: "in", email: answer.email, hasPassword: true });
    } else {
      setWhy(answer.why);
    }
  }

  async function askReset(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const email = String(new FormData(event.currentTarget).get("reset_email") ?? "").trim();
    if (!email) return;
    setSending(true);
    setWhy("");
    setNotice("");
    const res = await forgotPassword(email);
    setSending(false);
    if (res.ok) setNotice("If that email has an account, we sent a reset link.");
    else if (res.status === 503) setWhy("Password reset emails are not set up on this server yet.");
    else setWhy(res.why);
  }

  async function updatePassword(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const current = session?.state === "in" && session.hasPassword ? String(form.get("current_password") ?? "") : undefined;
    const next = String(form.get("new_password") ?? "");
    setSending(true);
    setWhy("");
    setNotice("");
    setReAuth(false);
    const res = await changePassword(current, next);
    setSending(false);
    if (res.ok) {
      setNotice("Password updated. Other devices were signed out.");
      event.currentTarget.reset();
      const nextSession = await getSession();
      setSession(nextSession);
    } else {
      if (res.status === 403) setReAuth(true);
      setWhy(res.why);
    }
  }

  async function removeAccount(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const current = session?.state === "in" && session.hasPassword
      ? String(new FormData(event.currentTarget).get("delete_password") ?? "")
      : undefined;
    setSending(true);
    setWhy("");
    setNotice("");
    setReAuth(false);
    const res = await deleteAccount(current);
    setSending(false);
    if (res.ok) {
      location.assign("/");
    } else {
      if (res.status === 403) setReAuth(true);
      setWhy(res.why);
    }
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
        <h2 data-make={making}>{session?.state === "in" ? "Your account" : making ? "Make an account" : "Welcome back"}</h2>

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
            {notice && <p role="status">{notice}</p>}
            {why && <p className="account-why" role="alert">{why}</p>}
            {reAuth && <a className="account-google" href="/api/session/google"><GoogleMark />Sign in with Google again</a>}
            <Link href={target} className="account-next">{target === "/check" ? "Check a draft or ask a question" : "Back to your report"}</Link>
            <button type="button" onClick={leave} disabled={sending}>Sign out</button>
            <details>
              <summary>{session.hasPassword ? "Change password" : "Set a password"}</summary>
              <form onSubmit={updatePassword}>
                {session.hasPassword && <label>Current password<input name="current_password" type="password" autoComplete="current-password" required /></label>}
                <label>New password, 10 characters or more<input name="new_password" type="password" autoComplete="new-password" minLength={10} required /></label>
                <button type="submit" className="account-go" disabled={sending}>{session.hasPassword ? "Update password" : "Set password"}</button>
              </form>
            </details>
            <details>
              <summary>Delete account</summary>
              <form onSubmit={removeAccount}>
                <p>This deletes your account and all reports for good. Copies stay in backups for up to 7 days.</p>
                {session.hasPassword && <label>Confirm password<input name="delete_password" type="password" autoComplete="current-password" required /></label>}
                {confirmDelete ? (
                  <button type="submit" className="account-go" disabled={sending}>Delete my account for good</button>
                ) : (
                  <button type="button" onClick={() => setConfirmDelete(true)}>Yes, I want to delete it</button>
                )}
              </form>
            </details>
          </>
        )}

        {session && session.state !== "in" && (
          <>
            <div className="account-tabs" data-make={making} role="group" aria-label="Sign in or make an account">
              {[false, true].map((make) => (
                <button key={String(make)} type="button" aria-pressed={making === make} onClick={() => { setMaking(make); setWhy(""); setNotice(""); }}>
                  {make ? "Make an account" : "Sign in"}
                </button>
              ))}
            </div>
            <form onSubmit={submit} data-make={making}>
              <label>Email<input name="email" type="email" autoComplete="email" required /></label>
              <div className="account-password">
                <label htmlFor="password">{making ? "Password, 10 characters or more" : "Password"}</label>
                <input id="password" name="password" type={shown ? "text" : "password"} autoComplete={making ? "new-password" : "current-password"} minLength={making ? 10 : undefined} required />
                <button type="button" aria-pressed={shown} aria-label="Show password" onClick={() => setShown(!shown)}>{shown ? "Hide" : "Show"}</button>
              </div>
              {notice && <p role="status">{notice}</p>}
              {why && <p className="account-why" role="alert">{why}</p>}
              <button type="submit" className="account-go" disabled={sending}>{sending ? "One moment…" : making ? "Make an account" : "Sign in"}</button>
            </form>
            {!making && (
              forgotOpen ? (
                <form onSubmit={askReset}>
                  <label>Email for reset link<input name="reset_email" type="email" autoComplete="email" required /></label>
                  <button type="submit" disabled={sending}>Send reset link</button>
                </form>
              ) : (
                <button type="button" onClick={() => { setForgotOpen(true); setWhy(""); setNotice(""); }}>Forgot password?</button>
              )
            )}
            {/* A plain link, not a call: the browser has to leave the page, and nothing loads from Google. */}
            <p className="account-or">or</p>
            <a className="account-google" href="/api/session/google"><GoogleMark />Continue with Google</a>
          </>
        )}
      </main>
      {home !== undefined && <button type="button" className="account-skip" onClick={() => setSkipped(true)}>Skip, see the demo</button>}
      <Link href="/privacy" className="account-privacy">Privacy</Link>
    </div>
  );
}

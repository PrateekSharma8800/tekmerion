"use client";

import Link from "next/link";
import { useEffect, useState, type FormEvent } from "react";
import { resetPassword } from "../../lib/account";
import { ThemeButton } from "../sentry/ui";

// Reads the reset key from the URL fragment (#key), so the browser never sends it to servers in logs.
export default function Reset() {
  const [key, setKey] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const [why, setWhy] = useState("");
  const [done, setDone] = useState(false);

  useEffect(() => {
    const read = () => setKey(location.hash.slice(1).trim());
    read();
    addEventListener("hashchange", read);
    return () => removeEventListener("hashchange", read);
  }, []);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!key) return;
    const password = String(new FormData(event.currentTarget).get("new_password") ?? "");
    setSending(true);
    setWhy("");
    const answer = await resetPassword(key, password);
    setSending(false);
    if (answer.ok) setDone(true);
    else setWhy(answer.why);
  }

  return (
    <div className="sx account">
      <div className="account-theme"><ThemeButton /></div>
      <section className="account-art">
        <h1><Link href="/">Tekmerion</Link></h1>
        <p>Cross out a source. See what falls.</p>
      </section>
      <main>
        <h2>Set a new password</h2>
        {done ? (
          <>
            <p role="status">Your password was updated and you are signed in.</p>
            <Link href="/check" className="account-next">Check a draft or ask a question</Link>
          </>
        ) : key === null ? (
          <p role="status">Reading link…</p>
        ) : !key ? (
          <p className="account-why" role="alert">This link is missing its reset key. Open the full link from your email.</p>
        ) : (
          <form onSubmit={submit}>
            <label>New password, 10 characters or more<input name="new_password" type="password" autoComplete="new-password" minLength={10} required /></label>
            {why && <p className="account-why" role="alert">{why}</p>}
            <button type="submit" className="account-go" disabled={sending}>{sending ? "One moment…" : "Save new password"}</button>
          </form>
        )}
      </main>
      <Link href="/privacy" className="account-privacy">Privacy</Link>
    </div>
  );
}

"use client";

import Link from "next/link";
import { useEffect, useRef, useState } from "react";
import { getSession, signOut, type Session } from "@/lib/account";
import { Icon } from "./ui";

// The person icon at the top: who is signed in, and the way in or out.
export function AccountButton() {
  const box = useRef<HTMLDetailsElement>(null);
  const [session, setSession] = useState<Session | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [why, setWhy] = useState("");

  // A menu closes on Escape and on a tap anywhere else.
  useEffect(() => {
    const close = (e: Event) => {
      const menu = box.current;
      if (!menu?.open) return;
      if (e instanceof KeyboardEvent) {
        if (e.key !== "Escape") return;
        menu.querySelector("summary")?.focus();
      } else if (menu.contains(e.target as Node)) return;
      menu.open = false;
    };
    addEventListener("pointerdown", close);
    addEventListener("keydown", close);
    return () => { removeEventListener("pointerdown", close); removeEventListener("keydown", close); };
  }, []);

  async function leave() {
    setLeaving(true);
    const failed = await signOut();
    // A full load, so nothing from the signed-in visit stays on screen.
    // eslint-disable-next-line @next/next/no-location-assign-relative-destination
    if (!failed) return location.assign("/");
    setWhy(failed);
    setLeaving(false);
  }

  return (
    <details className="account-menu" ref={box} onToggle={(e) => { if (e.currentTarget.open) { setWhy(""); void getSession().then(setSession); } }}>
      <summary className="round" aria-label="Account"><Icon name="user" /></summary>
      <div className="account-pop">
        {!session && <p role="status">Checking…</p>}
        {session?.state === "unavailable" && <p role="status">We couldn’t reach the server.</p>}
        {session?.state === "out" && <Link href="/sign-in">Sign in or make an account</Link>}
        {session?.state === "in" && (
          <>
            <p>Signed in as <b>{session.email}</b></p>
            <Link href="/check">My reports</Link>
            <button type="button" disabled={leaving} onClick={() => void leave()}>{leaving ? "Signing out…" : "Sign out"}</button>
            {why && <p role="alert">{why}</p>}
          </>
        )}
      </div>
    </details>
  );
}

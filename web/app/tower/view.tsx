"use client";

import Link from "next/link";
import { useSyncExternalStore } from "react";
import { AccountButton } from "@/app/sentry/account-button";
import { Icon, ThemeButton } from "@/app/sentry/ui";
import RecordTower from "./record";
import Tower from "./tower";

const watch = (changed: () => void) => {
  addEventListener("hashchange", changed);
  return () => removeEventListener("hashchange", changed);
};

// With #report=<id> it is a saved report. Without, the tower is built in the browser, with no account.
export default function View() {
  const hash = useSyncExternalStore(watch, () => location.hash, () => "");
  const id = hash.startsWith("#report=") ? decodeURIComponent(hash.slice(8)) : "";
  if (!id) return <Tower />;
  return (
    <div className="sx tower-page">
      <header className="tower-top">
        <Link href="/check" className="tower-home"><Icon name="back" />My reports</Link>
        <div className="tower-tools"><ThemeButton /><AccountButton /></div>
      </header>
      <main><RecordTower key={id} id={id} /></main>
    </div>
  );
}

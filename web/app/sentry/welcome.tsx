"use client";

import Link from "next/link";
import Book from "./book";
import { lineNumber, sourceById } from "./model";
import type { Sentry } from "./use-sentry";

// Where a visitor lands: what it does, who it is for, and one button into the demo.
export default function Welcome({ app, onStart }: { app: Sentry; onStart: () => void }) {
  const { report, verdicts } = app;
  const line = report.lines[1];
  const source = sourceById(report, report.claims.find((c) => c.id === line.claimIds[0])!.sourceId);
  const out = verdicts[line.id].state === "falls";

  return (
    <div className="welcome">
      <div className="welcome-book">
        <Book out={out} />
        <p className="welcome-line" data-out={out} aria-live="polite">
          <b>Line {lineNumber(report, line.id)}</b> <span>{line.text}</span>
          <small key={String(out)}>
            {out ? `It fell: ${verdicts[line.id].why.toLowerCase()}.` : `Backed by (${source.id}) ${source.name}, retracted ${source.retracted}.`}
          </small>
        </p>
      </div>
      <div className="welcome-text">
        <p className="brand">Tekmerion <span>Greek for “proof”</span></p>
        <h1>Cross out a source. <em>See what falls.</em></h1>
        <p className="about">For students and researchers writing a literature review: when a paper is retracted, see which of your lines just lost their proof.</p>
        <div className="welcome-actions">
          <button type="button" className="primary" onClick={onStart}>Try the demo</button>
          <Link href="/tower" className="ghost">Check your own draft</Link>
        </div>
        <small>The demo is a sample report, written by hand from real papers.</small>
      </div>
    </div>
  );
}

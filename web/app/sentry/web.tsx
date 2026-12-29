"use client";

import Link from "next/link";
import { useEffect, useRef, type ReactNode } from "react";
import type { Crossed } from "@/lib/crossed";
import type { Report } from "@/lib/types";
import { ActivityList, AgentCards, MockNote, Monitor, NowList, PlanChange, useRunPlayer } from "./agents";
import { BulbTab, CurtainTab, MeterTab } from "./control";
import Demo from "./demo";
import { lineNumber } from "./model";
import Overlays from "./overlays";
import { TABS } from "./phone";
import Proof from "./proof";
import ReadReport from "./report";
import Sources from "./sources";
import { AgentsPitch, INTRO, Problem, Roadmap, TowerPitch } from "./story";
import { AccountButton } from "./account-button";
import { Icon, ThemeButton } from "./ui";
import { useSentry, type Sentry, type Tab } from "./use-sentry";
import Welcome from "./welcome";

type Next = { id: string; label: string };

const go = (id: string) => document.getElementById(id)?.scrollIntoView();

// One thing per screen. It comes in as you scroll to it, and offers the way to the next.
function Screen({ id, title, intro, next, children }: { id: string; title: string; intro?: string; next?: Next; children: ReactNode }) {
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    const seen = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) return;
      (entry.target as HTMLElement).dataset.seen = "";
      seen.disconnect();
    }, { threshold: 0.2 });
    seen.observe(ref.current!);
    return () => seen.disconnect();
  }, []);

  return (
    <section ref={ref} id={id} className={`full full-${id}`} aria-label={title}>
      <h2>{title}</h2>
      {intro && <p className="intro-line">{intro}</p>}
      <div className="full-body">{children}</div>
      {next && (
        <button type="button" className="more" onClick={() => go(next.id)}>
          {next.label} <span aria-hidden="true">↓</span>
        </button>
      )}
    </section>
  );
}

function LineChips({ app }: { app: Sentry }) {
  return (
    <div className="chips" role="group" aria-label="Lines">
      {app.report.lines.map((l, i) => (
        <button key={l.id} type="button" className="chip" aria-pressed={l.id === app.line} onClick={() => app.setLine(l.id)}>Line {i + 1}</button>
      ))}
    </div>
  );
}

function HomeBoard({ app }: { app: Sentry }) {
  const { report, crossed, source, setSource, line, setLine, change } = app;
  return (
    <>
      <Screen id="welcome" title="Welcome" next={{ id: "problem", label: "The problem" }}>
        <Welcome app={app} onStart={() => go("demo")} />
      </Screen>
      <Screen id="problem" title="The problem" intro={INTRO.problem} next={{ id: "demo", label: "Live demo" }}>
        <Problem />
      </Screen>
      <Screen id="demo" title="Live demo" intro={INTRO.demo} next={{ id: "proof", label: "The proof" }}>
        <Demo report={report} crossed={crossed} source={source} onSource={setSource} onChange={change} onLine={(id) => { setLine(id); go("proof"); }} />
      </Screen>
      <Screen id="proof" title={`The proof: line ${lineNumber(report, line)}`} intro={INTRO.proof} next={{ id: "tower", label: "The tower" }}>
        <LineChips app={app} />
        <Proof report={report} crossed={crossed} line={line} />
      </Screen>
      <Screen id="tower" title="The tower" intro={INTRO.tower} next={{ id: "team", label: "The agents" }}>
        <TowerPitch />
      </Screen>
      <Screen id="team" title="The agents" intro={INTRO.agents} next={{ id: "roadmap", label: "Roadmap" }}>
        <AgentsPitch onWatch={() => app.setTab("agents")} />
      </Screen>
      <Screen id="roadmap" title="Roadmap" intro={INTRO.roadmap}>
        <Roadmap />
      </Screen>
    </>
  );
}

function LinesBoard({ app }: { app: Sentry }) {
  const { report, crossed, line, change } = app;
  return (
    <>
      <Screen id="bulb" title="Bulb: one line's proof" next={{ id: "meter", label: "The whole report" }}>
        <LineChips app={app} />
        <div className="proof-split"><BulbTab key={line} report={report} crossed={crossed} line={line} onChange={change} /></div>
      </Screen>
      <Screen id="meter" title="Meter: the whole report" next={{ id: "curtain", label: "The exact quotes" }}>
        <MeterTab report={report} crossed={crossed} onChange={change} />
      </Screen>
      <Screen id="curtain" title="Curtain: the exact quotes">
        <LineChips app={app} />
        <CurtainTab report={report} crossed={crossed} line={line} />
      </Screen>
    </>
  );
}

function SourcesBoard({ app }: { app: Sentry }) {
  const { report, crossed, toggle, setSheet, change } = app;
  return (
    <>
      <Screen id="every" title="Every source" next={{ id: "effect", label: "What it does to the report" }}>
        <Sources report={report} crossed={crossed} onToggle={toggle} onMore={(id) => setSheet({ kind: "source", id })} />
      </Screen>
      <Screen id="effect" title="What it does to the report">
        <MeterTab report={report} crossed={crossed} onChange={change} />
      </Screen>
    </>
  );
}

function AgentsBoard({ app }: { app: Sentry }) {
  const { run, setRun } = app;
  useRunPlayer({ view: run, onView: setRun });
  return (
    <>
      <Screen id="now" title="Working now" next={{ id: "six", label: "The six agents" }}>
        <div className="now-split">
          <div><Monitor view={run} onView={setRun} /></div>
          <div>
            <PlanChange step={run.step} />
            <NowList step={run.step} />
            <MockNote />
          </div>
        </div>
      </Screen>
      <Screen id="six" title="The six agents" next={{ id: "activity", label: "Activity" }}>
        <AgentCards step={run.step} />
      </Screen>
      <Screen id="activity" title="Activity">
        <ActivityList view={run} onView={setRun} />
      </Screen>
    </>
  );
}

// The web layout: the same pieces as the phone, laid out side by side.
export default function Web({ report, crossed, onCrossed, start }: {
  report: Report;
  crossed: Crossed;
  onCrossed: (next: Crossed) => void;
  start: Tab;
}) {
  const app = useSentry(report, crossed, onCrossed, start);
  const { tab, setTab, hit, setSheet } = app;

  // A new tab starts at its first screen.
  useEffect(() => {
    window.scrollTo({ top: 0, behavior: "instant" });
  }, [tab]);

  return (
    <div className="web">
      <div className="web-bar">
        <header className="web-top">
          <nav className="web-nav" aria-label="Screens">
            {TABS.map((t) => (
              <button key={t.id} type="button" aria-current={t.id === tab ? "page" : undefined} onClick={() => { setTab(t.id); window.scrollTo({ top: 0, behavior: "instant" }); }}>
                <Icon name={t.icon} />{t.label}
              </button>
            ))}
            <Link href="/tower"><Icon name="lines" />Tower</Link>
          </nav>
          <div className="web-actions">
            <ThemeButton />
            <AccountButton />
            <button type="button" className="round bell" aria-label={`Alerts: ${hit.length}`} onClick={() => setSheet({ kind: "alerts" })}>
              <span key={`bell-${hit.length}`} data-ring={hit.length > 0}><Icon name="bell" /></span>
              {hit.length > 0 && <b key={`count-${hit.length}`} className="badge">{hit.length}</b>}
            </button>
          </div>
        </header>
      </div>

      <main key={tab}>
        {tab === "home" && <HomeBoard app={app} />}
        {tab === "report" && <ReadReport report={report} crossed={app.crossed} onToggle={app.toggle} />}
        {tab === "lines" && <LinesBoard app={app} />}
        {tab === "sources" && <SourcesBoard app={app} />}
        {tab === "agents" && <AgentsBoard app={app} />}
      </main>
      <footer>
        <nav aria-label="More">
          <Link href="/tower">Tower</Link>
          <Link href="/check">Check a draft</Link>
          <Link href="/privacy">Privacy</Link>
          <a href="https://github.com/PrateekSharma8800/tekmerion" target="_blank" rel="noreferrer">Code on GitHub</a>
        </nav>
        Sample report, written by hand from real papers. No AI made it.
      </footer>

      <Overlays app={app} />
    </div>
  );
}

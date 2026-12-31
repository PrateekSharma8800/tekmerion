"use client";

import Link from "next/link";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { AccountButton } from "@/app/sentry/account-button";
import { Icon, ThemeButton } from "@/app/sentry/ui";
import { checkRefs, MAX_REFS, parseDraft, type Found, type Ref } from "@/lib/draft";
import { build, fallen, SAMPLE, stack, weakest, type Paper, type Tower as Built } from "@/lib/tower";

type Checked = { tower: Built; refs: Ref[]; sample: boolean };

const STATUS: Record<Found["status"], string> = {
  retracted: "Retracted", notice: "This is a retraction notice, not the paper", concern: "Expression of concern",
  corrected: "Corrected, not retracted", none: "No retraction found", unknown: "Not checked",
};
const WORST: Found["status"][] = ["retracted", "notice", "concern", "corrected", "unknown", "none"];
const tag = (p: Paper) => p.ns.map((n) => `(${n})`).join(" ");
const lines = (n: number) => `${n} ${n === 1 ? "line" : "lines"}`;
export const and = (a: string[]) => (a.length > 1 ? `${a.slice(0, -1).join(", ")} and ${a[a.length - 1]}` : a[0]);

// A paper listed twice shows its worst answer.
function foundFor(paper: Paper, found: ReadonlyMap<number, Found>): Found | undefined {
  const all = paper.ns.flatMap((n) => found.get(n) ?? []);
  return WORST.flatMap((s) => all.find((f) => f.status === s) ?? [])[0];
}

export default function Tower() {
  const [text, setText] = useState("");
  const [say, setSay] = useState("");
  const [checked, setChecked] = useState<Checked | null>(null);
  const [out, setOut] = useState<ReadonlySet<number>>(new Set());
  const [found, setFound] = useState<ReadonlyMap<number, Found>>(new Map());
  const [asking, setAsking] = useState(false);
  const running = useRef<AbortController>(null);
  const result = useRef<HTMLHeadingElement>(null);
  const shouldScroll = useRef(false);

  useEffect(() => () => running.current?.abort(), []);
  useEffect(() => {
    if (!checked || !shouldScroll.current) return;
    shouldScroll.current = false;
    result.current?.focus({ preventScroll: true });
    result.current?.scrollIntoView({ block: "start" });
  }, [checked]);

  async function check(draft: string, sample = false, scroll = true) {
    running.current?.abort();
    shouldScroll.current = scroll;
    setChecked(null);
    setAsking(false);
    setOut(new Set());
    setFound(new Map());
    if (!draft.trim()) return setSay("Paste a draft first, or try the sample.");
    const { refs, lines: read } = parseDraft(draft);
    if (!refs.length) return setSay("We couldn’t find a numbered reference list. Put it at the end, under the word “References”, with each one starting like [1]. Citations like (Khan, 2024) don’t work yet.");
    const tower = build(read, refs);
    if (!tower.planks.length) return setSay("We found your references, but no citations like [1] in the text, so there is nothing to build.");
    setSay("");
    setChecked({ tower, refs, sample });

    const mine = (running.current = new AbortController());
    setAsking(true);
    try {
      const used = new Set(tower.papers.flatMap((p) => p.ns));
      await checkRefs(refs.filter((r) => used.has(r.n)), {
        signal: mine.signal,
        onStep: (n, f) => { if (!mine.signal.aborted) setFound((now) => new Map(now).set(n, f)); },
      });
    } catch {
      // Only a newer check or leaving the page ends up here. A failed look-up is an answer: "not checked".
    }
    if (running.current === mine) setAsking(false);
  }

  useEffect(() => {
    void Promise.resolve().then(() => check(SAMPLE, true, false));
  }, []);

  const toggle = (id: number) => setOut((now) => {
    const next = new Set(now);
    if (!next.delete(id)) next.add(id);
    return next;
  });

  return (
    <div className="sx tower-page">
      <header className="tower-top">
        <Link href="/" className="tower-home"><Icon name="back" />Tekmerion</Link>
        <nav aria-label="Screens">
          <Link href="/">Home</Link>
          <Link href="/tower" aria-current="page">Tower</Link>
          <Link href="/agents">Agents</Link>
          <Link href="/check">Check a draft</Link>
        </nav>
        <div className="tower-tools"><ThemeButton /><AccountButton /></div>
      </header>
      <main>
        <h1>Which one paper is your thesis standing on?</h1>
        <p className="tower-lead">Paste your draft. See its papers and lines as a tower, then pull a paper out.</p>
        <form className="tower-form" onSubmit={(e) => { e.preventDefault(); void check(text); }}>
          <label htmlFor="draft">Your draft, with its numbered reference list</label>
          <textarea id="draft" value={text} onChange={(e) => setText(e.target.value)} spellCheck={false} rows={8}
            placeholder={"AI tutors can help students learn [1, 2]. ...\n\nReferences\n[1] ... https://doi.org/..."} />
          <div className="tower-actions">
            <button type="submit" className="tower-go">Build my tower</button>
            <button type="button" className="tower-try" onClick={() => { setText(SAMPLE); void check(SAMPLE, true); }}>Try a sample</button>
          </div>
          <p className="tower-private">Your draft stays in this browser. Only the papers’ DOIs are sent, to Crossref, to look for retractions. No AI reads it.</p>
        </form>
        <p className="tower-say" role="status">{say}</p>
        {checked && <Result {...checked} heading={result} out={out} found={found} asking={asking} onToggle={toggle} onReset={() => setOut(new Set())} />}
      </main>
    </div>
  );
}

function Result({ tower, sample, heading, out, found, asking, onToggle, onReset }: Checked & {
  heading: React.RefObject<HTMLHeadingElement | null>;
  out: ReadonlySet<number>;
  found: ReadonlyMap<number, Found>;
  asking: boolean;
  onToggle: (id: number) => void;
  onReset: () => void;
}) {
  const { papers, planks, bare } = tower;
  const weak = weakest(tower), down = fallen(tower, out);
  const paper = (id: number) => papers.find((p) => p.id === id)!;
  const named = (id: number) => `${tag(paper(id))} ${paper(id).name}`;
  const status = papers.map((p) => foundFor(p, found));
  const unsure = papers.filter((_, i) => !asking && (status[i]?.status ?? "unknown") === "unknown");
  const bad = papers.filter((_, i) => status[i]?.status === "retracted");
  const one = weak.ids.length === 1;

  return (
    <section className="tower-result" aria-labelledby="stands-on">
      <h2 id="stands-on" ref={heading} tabIndex={-1}>
        {!weak.ids.length ? "No single paper brings a line down."
          : one ? <>Your draft leans most on <em>{named(weak.ids[0])}</em>.</>
          : weak.ids.length <= 3 ? <>Your draft leans equally on <em>{and(weak.ids.map(named))}</em>.</>
          : `${weak.ids.length} papers hold up equally much.`}
      </h2>
      <p className="tower-why">
        {weak.ids.length
          ? `Pull ${one ? "it" : "any one of them"} out, and ${weak.falls} of ${lines(planks.length)} with a citation ${weak.falls === 1 ? "falls" : "fall"}.`
          : "Every line cites at least two papers. We can’t tell whether each one is enough alone."}
        {sample && " This sample was written by hand from real papers."}
      </p>
      {bad.length > 0 && <p className="tower-bad"><Icon name="warn" />{and(bad.map((p) => named(p.id)))} {bad.length > 1 ? "were" : "was"} retracted, says Crossref.</p>}

      <Stage tower={tower} places={stack(tower, out)} out={out} status={status} weak={weak.ids} onToggle={onToggle} />

      <div className="tower-now">
        <p role="status">
          {out.size ? <><b>{out.size} {out.size === 1 ? "paper" : "papers"} out. {down.length} of {lines(planks.length)} {down.length === 1 ? "falls" : "fall"}.</b></> : "Tap a paper to pull it out."}
        </p>
        {out.size > 0 && <button type="button" onClick={onReset}>Put everything back</button>}
        {out.size === 0 && weak.ids.length > 0 && <button type="button" className="hot" onClick={() => onToggle(weak.ids[0])}>Pull out {tag(paper(weak.ids[0]))}</button>}
      </div>

      <div className="tower-lists">
        <div>
          <h3>Your lines</h3>
          <ol>
            {[...stack(tower, out)].map(([id, now]) => (
              <li key={id} data-state={now.state} data-touched={now.gone.length > 0}>
                <b>L{id}</b>
                <span>{planks.find((l) => l.id === id)!.text}
                  {now.gone.length > 0 && <small>{now.state === "falls"
                    ? (now.gone.length > 1 ? "Falls. All its papers are out" : "Falls. It lost its only paper")
                    : `Stands for now on ${and(now.left.map((p) => tag(paper(p))))}. Is that enough?`}</small>}
                </span>
              </li>
            ))}
          </ol>
        </div>
        <div>
          <h3>Your papers</h3>
          <ul>
            {papers.map((p, i) => (
              <li key={p.id} data-out={out.has(p.id)} data-status={status[i]?.status ?? "wait"}>
                <b>{tag(p)}</b>
                <span>{p.listed ? p.text.slice(0, 220) : "This number is not in your reference list"}
                  <small>
                    {p.listed ? (status[i] ? STATUS[status[i].status] + (status[i].why ? `: ${status[i].why}` : "") : asking ? "Asking Crossref..." : "Not checked") : "Not checked"}
                    {p.ns.length > 1 && ". Listed twice, counted once"}
                  </small>
                </span>
              </li>
            ))}
          </ul>
        </div>
      </div>

      <div className="tower-limits">
        <h3>What this can’t see</h3>
        <ul>
          <li>It knows which paper you cite. It hasn’t read the papers, so it can’t say if they back your line.</li>
          <li>A line can rest on another line, and one paper can already count another. It doesn’t see either yet.</li>
          {bare.length > 0 && <li>{lines(bare.length)} {bare.length === 1 ? "has" : "have"} no citation, so {bare.length === 1 ? "it isn’t" : "they aren’t"} in the tower: “{bare[0].slice(0, 110)}{bare[0].length > 110 ? "…" : ""}”{bare.length > 1 ? " and others." : ""}</li>}
          {unsure.length > 0 && <li>Not checked for a retraction: {unsure.slice(0, 12).map(tag).join(", ")}{unsure.length > 12 ? ` and ${unsure.length - 12} more` : ""}.{papers.length > MAX_REFS ? ` Only the first ${MAX_REFS} are looked up.` : ""}</li>}
        </ul>
      </div>
    </section>
  );
}

const TALLEST = 300;

export function Stage({ tower, places, out, status, weak, onToggle }: {
  tower: Built;
  places: ReadonlyMap<number, { state: string; on: number; at: number }>;
  out: ReadonlySet<number>;
  status: (Found | undefined)[];
  weak: number[];
  onToggle: (id: number) => void;
}) {
  const { papers, planks } = tower;
  // Room for the highest stack there can be, so nothing jumps when a line moves to its other paper.
  const highest = Math.max(...papers.map((p) => planks.filter((l) => l.papers.includes(p.id)).length));
  const high = Math.min(34, TALLEST / highest), floor = highest * high + 12;
  // --step is the width of one paper and its gap. It is smaller on a phone: see tower.css.
  const x = (id: number, nudge = 0) => `calc(var(--step) * ${papers.findIndex((p) => p.id === id)} + ${nudge}px)`;
  const drop = Math.min(22, 88 / highest); // how much of each fallen line shows below the next
  return (
    <div className="tower-scroll" tabIndex={0} role="group" aria-label="The tower. Papers are at the bottom, lines on top.">
      <div className="tower-stage" style={{ width: `calc(var(--step) * ${papers.length} - var(--gap))`, height: floor + 246 }}>
        {[...places].map(([id, now]) => {
          const falls = now.state === "falls", turn = ((id * 37) % 11) - 5;
          const style = {
            height: high - 3, fontSize: Math.max(9, Math.min(13, high * 0.45)),
            transform: falls
              ? `translate(${x(now.on, ((id * 13) % 13) - 6)}, ${floor + 238 - high - now.at * drop}px) rotate(${turn}deg)`
              : `translate(${x(now.on)}, ${floor - 6 - (now.at + 1) * high}px)`,
            transitionDelay: `${now.at * 45}ms`,
          } satisfies CSSProperties;
          return <span key={id} className="plank" data-state={now.state} style={style} aria-hidden="true">L{id}</span>;
        })}
        {papers.map((p, i) => {
          const off = out.has(p.id);
          return (
            <button key={p.id} type="button" className="brick" aria-pressed={off} data-weak={weak.includes(p.id)} data-status={status[i]?.status}
              style={{ transform: `translate(${x(p.id)}, ${floor + (off ? 22 : 0)}px) rotate(${off ? -4 : 0}deg)` }}
              onClick={() => onToggle(p.id)} aria-label={`${off ? "Put back" : "Pull out"} ${tag(p)} ${p.name}`}>
              <b>{tag(p)}</b>
              <span>{p.name}</span>
              <small>{off ? "Put back" : status[i]?.status === "retracted" ? "Retracted" : "Pull out"}</small>
            </button>
          );
        })}
      </div>
    </div>
  );
}

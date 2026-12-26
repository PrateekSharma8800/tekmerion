// The draft as a tower: papers at the bottom, lines on top. Which paper holds up the most?
// Plain code, no AI. It knows what a line cites, not whether the paper says it.
import type { DraftLine, Ref } from "./draft.ts";

export type Paper = {
  id: number; // the first number it has in the list
  ns: number[]; // every number it has: the same paper can be listed twice
  name: string;
  text: string;
  listed: boolean; // false: the draft cites this number, but the list doesn't have it
};
export type Plank = { id: number; text: string; papers: number[] }; // id: its place in the draft, from 1
export type Tower = { papers: Paper[]; planks: Plank[]; bare: string[] };
export type Standing = { state: "stands" | "falls"; left: number[]; gone: number[] };

// "Wang and Fan (2025). The effect of..." is "Wang and Fan 2025".
export function shortName(text: string) {
  const m = text.match(/^\s*(.{2,60}?)[\s,]*\(?\b((?:19|20)\d\d)[a-z]?\b/);
  const name = m && !/[.:]\s+\p{Lu}\p{Ll}+\s+\p{L}+\s+\p{L}+/u.test(m[1]) ? `${m[1].trim()} ${m[2]}` : text.replace(/https?:\S+/g, "").trim();
  return name.length > 42 ? name.slice(0, 40).trimEnd() + "…" : name || "No name";
}

export function build(lines: DraftLine[], refs: Ref[]): Tower {
  const papers: Paper[] = [], byDoi = new Map<string, Paper>(), byNumber = new Map<number, Paper>();
  const add = (n: number, text: string, listed: boolean) => {
    const paper = { id: n, ns: [n], name: listed ? shortName(text) : "Not in your list", text, listed };
    papers.push(paper);
    byNumber.set(n, paper);
    return paper;
  };
  for (const ref of refs) {
    const same = ref.dois.map((d) => byDoi.get(d)).find(Boolean);
    const paper = same ?? add(ref.n, ref.text, true);
    if (same) { same.ns.push(ref.n); byNumber.set(ref.n, same); }
    ref.dois.forEach((d) => byDoi.set(d, byDoi.get(d) ?? paper));
  }
  const planks: Plank[] = [], bare: string[] = [];
  lines.forEach(({ text, cites }, i) => {
    if (!cites.length) return void bare.push(text);
    const on = cites.map((n) => (byNumber.get(n) ?? add(n, "", false)).id);
    planks.push({ id: i + 1, text, papers: [...new Set(on)] });
  });
  return { papers: papers.filter((p) => planks.some((l) => l.papers.includes(p.id))), planks, bare };
}

export function stand(plank: Plank, out: ReadonlySet<number>): Standing {
  const left = plank.papers.filter((id) => !out.has(id)), gone = plank.papers.filter((id) => out.has(id));
  return { state: left.length ? "stands" : "falls", left, gone };
}

export const fallen = (tower: Tower, out: ReadonlySet<number>) => tower.planks.filter((l) => stand(l, out).state === "falls");

// The paper whose loss takes the most lines down. More than one if they are level,
// and none if every line has a second paper.
export function weakest(tower: Tower): { ids: number[]; falls: number } {
  const falls = tower.papers.map((p) => fallen(tower, new Set([p.id])).length), most = Math.max(0, ...falls);
  return { ids: most ? tower.papers.filter((_, i) => falls[i] === most).map((p) => p.id) : [], falls: most };
}

// Where each line lies now: on the first paper it still has, in the order of the draft.
export function stack(tower: Tower, out: ReadonlySet<number>) {
  const height = new Map<number, number>();
  return new Map(tower.planks.map((l) => {
    const now = stand(l, out), on = now.left[0] ?? l.papers[0], key = now.state === "falls" ? -on : on;
    const at = height.get(key) ?? 0;
    height.set(key, at + 1);
    return [l.id, { ...now, on, at }];
  }));
}

export const SAMPLE = `ChatGPT has a large positive effect on learning performance [1]. It also helps how students see their learning, and their higher-order thinking [1]. So it should be used broadly in teaching [1]. AI tutors can help students learn [1, 2]. Students can do worse on exams once a plain chatbot is taken away [3]. AI can raise maths scores [3, 4]. Teachers will need time to adapt.

References
[1] Wang and Fan (2025). The effect of ChatGPT on students' learning performance, learning perception, and higher-order thinking. https://doi.org/10.1057/s41599-025-04787-y
[2] Kestin et al. (2025). AI tutoring outperforms in-class active learning. https://doi.org/10.1038/s41598-025-97652-6
[3] Bastani et al. (2025). Generative AI without guardrails can harm learning. https://doi.org/10.1073/pnas.2422633122
[4] LLAMA LIMA (2026). A living meta-analysis on learning mathematics. arXiv:2601.18685`;

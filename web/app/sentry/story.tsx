import Link from "next/link";

// The short screens around the demo: why it matters, the tower, the agents and what comes next.
export const INTRO = {
  problem: "A paper can be retracted long after you cited it.",
  demo: "A sample report on one question: does using AI help students learn?",
  proof: "Every line keeps the words it rests on, and where they came from.",
  tower: "Your own draft, stacked on the papers it cites.",
  agents: "Six agents share one record of claims.",
  roadmap: "What we build next, and how we will know it works.",
};

export function Problem() {
  return (
    <ol className="points">
      <li><b>You cite a paper.</b><span>Several lines of your review lean on it, some without saying so.</span></li>
      <li><b>The paper is retracted.</b><span>Your draft does not change. Nothing tells you which lines lost their proof.</span></li>
      <li><b>Tekmerion remembers the links.</b><span>Cross the paper out and see what falls, what stands and what to check.</span></li>
    </ol>
  );
}

export function TowerPitch() {
  return (
    <div className="pitch">
      <p>Paste a draft with numbered citations. It shows which paper most lines stand on, and asks Crossref whether any paper was retracted.</p>
      <Link href="/tower" className="pitch-go">Open the tower</Link>
      <small>Works on your own text. No AI reads it, and no account is needed.</small>
    </div>
  );
}

const AGENTS = [
  ["Planner", "Splits the question into parts"],
  ["Discovery", "Finds papers"],
  ["Extractor", "Pulls claims with the exact quote"],
  ["Skeptic", "Asks who said it first, and who disagrees"],
  ["Analyst", "Maps which line rests on which source"],
  ["Writer", "Writes from saved claims only"],
];

export function AgentsPitch({ onWatch }: { onWatch: () => void }) {
  return (
    <div className="pitch">
      <ul className="points six">
        {AGENTS.map(([name, job]) => <li key={name}><b>{name}</b><span>{job}</span></li>)}
      </ul>
      <button type="button" className="pitch-go" onClick={onWatch}>Watch a sample run</button>
      <small>Prototype: the run shown here is a mock, written by hand.</small>
    </div>
  );
}

const STAGES = [
  ["Now", "Word and PDF files, accounts, daily checks and a view for supervisors.", ""],
  ["Finale", "Paste a draft or ask a question. Cross out a source and get a suggested new line.", "8 in 10 of the right lines fall in our 10-question test"],
  ["Pilot", "10 students try it on their own drafts.", "5 of the 10 come back on their own"],
  ["Later", "An email if a source falls after you hand in.", ""],
];

export function Roadmap() {
  return (
    <>
      <ol className="points">
        {STAGES.map(([name, adds, goal]) => (
          <li key={name}><b>{name}</b><span>{adds}{goal && <small>Goal: {goal}</small>}</span></li>
        ))}
      </ol>
      <p className="note">Built by Team Outliers for GENISYS ’27. “Backed by a source” does not mean “true”.</p>
    </>
  );
}

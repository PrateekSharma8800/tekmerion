import type { Metadata } from "next";
import Link from "next/link";
import "./privacy.css";

export const metadata: Metadata = {
  title: "Tekmerion: privacy",
  description: "What Tekmerion keeps, where it sends it, and how to delete it.",
};

export default function Page() {
  return (
    <div className="sx privacy">
      <main>
        <p><Link href="/">← Tekmerion</Link></p>
        <h1>Privacy</h1>
        <p>Tekmerion is a student project. There are no ads and no tracking, and we don&apos;t sell anything you give us.</p>

        <h2>What we keep</h2>
        <ul>
          <li>Your account: your email, and a scrambled form (hash) of your password, never the password itself.</li>
          <li>If you sign in with Google: your email and Google&apos;s id for you. We ask Google for nothing else.</li>
          <li>Your work: the drafts, questions and reports you save.</li>
          <li>If you share a report: anyone with its link can read it and comment. We keep the comments and the names typed with them.</li>
          <li>One cookie that keeps you signed in for up to 30 days. Your browser also remembers the light or dark theme.</li>
        </ul>

        <h2>What leaves our service</h2>
        <ul>
          <li>To check for retractions we send a paper&apos;s DOI to Crossref. To find a paper without a DOI, we send that one reference.</li>
          <li>The words of a draft are not sent to any AI model.</li>
          <li>If you add the PDF of a paper, its text goes to the AI services from Google and Groq. The file is not kept.</li>
          <li>If you ask a question, AI services from Google and Groq get its text, and paper libraries such as OpenAlex and arXiv get search words. They may keep what we send, so don&apos;t put anything private in a question.</li>
          <li>The website runs on Vercel and the server on Railway.</li>
          <li>If we email you about a retraction or a new password, a mail service carries it.</li>
        </ul>

        <h2>Deleting</h2>
        <ul>
          <li>“Delete for good” removes a report and its draft. A copy stays in our backups for up to 7 days.</li>
          <li>To delete your whole account, ask us. It also leaves the backups within 7 days.</li>
        </ul>

        <h2>Contact</h2>
        <p>Write to <a href="mailto:helpprateek@muse.ai">helpprateek@muse.ai</a>, also to have your account deleted.</p>
        <p className="privacy-date">Last changed: 29 December 2026</p>
      </main>
    </div>
  );
}

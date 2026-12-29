"use client";

import { useState } from "react";
import { getRun, NO_ANSWER } from "../../lib/check";
import { addPdf, sentence } from "../../lib/pdf";

// "Add the PDF" on a line we couldn't check. The file is used for this report only, and not kept.
export default function AddPdf({ report, source, name, read }: { report: string; source: string; name: string; read: () => Promise<void> }) {
  const [working, setWorking] = useState(false);
  const [said, setSaid] = useState("");
  const [unsure, setUnsure] = useState<File | null>(null);

  async function send(file: File, sure = false) {
    setWorking(true);
    setUnsure(null);
    setSaid("Reading the PDF. This can take a few minutes.");
    const added = await addPdf(report, source, file, sure);
    if (!added.ok) {
      if (added.unsure) setUnsure(file);
      setSaid(added.why);
      setWorking(false);
      return;
    }
    let job = added.job;
    while (job.state === "queued" || job.state === "working") {
      await new Promise((r) => setTimeout(r, 3000));
      const got = await getRun(job.id);
      if (!got.ok) {
        setSaid(got.why || NO_ANSWER);
        setWorking(false);
        return;
      }
      job = got.data;
    }
    // A run for a PDF can't be resumed: the file is not kept, so it is added again.
    setSaid(job.message ? sentence(job.message) : (job.state === "done" ? "Done." : "The run stopped. Add the PDF again."));
    setWorking(false);
    await read();
  }

  return (
    <div className="add-pdf">
      <label className="check-back add-pdf-pick" data-busy={working}>
        {working ? "Working…" : `Add the PDF of ${name}`}
        <input type="file" accept=".pdf,application/pdf" disabled={working} onChange={(e) => {
          const file = e.target.files?.[0];
          e.target.value = "";
          if (file) void send(file);
        }} />
      </label>
      {said && <p role="status">{said}</p>}
      {unsure && (
        <div className="check-actions">
          <button type="button" className="check-back" onClick={() => void send(unsure, true)}>Yes, it is the right paper</button>
          <button type="button" className="check-back" onClick={() => { setUnsure(null); setSaid(""); }}>No, leave it</button>
        </div>
      )}
    </div>
  );
}

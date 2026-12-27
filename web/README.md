# Tekmerion web

The report screen (issue #13) and the live agent view (issue #15). Next.js, TypeScript.

- `/`: the report. Phone screens get the mobile layout, wider ones the web layout.
  The Report tab is the whole report to read from top to bottom, with each line's quotes and the sources.
- `/agents`: the same app, opened on the agents.
- `/mobile`: the mobile layout in three phone frames, to show it on a computer.
- `/check`: paste a draft, add a Word or PDF file, or ask a question. Then see first the lines that need attention, or
  the whole report with its quotes. Sources can be crossed out, and the user can change what a line rests on.
  Unsettled lines show both sides, and the report can be downloaded once the user approves it.
  It needs the backend and a sign-in.
- `/tower#report=<id>`: a saved report as a tower. Pulling a paper out crosses it out in the record. Without an id,
  the tower is built in the browser.
- `/check#steps=<id>`: what each agent did, played from the report's log. A saved run file opens the same way.
- `/sign-in`: make an account, sign in and sign out. It needs the backend: run `cargo run -p app`, and start
  the website with `TEKMERION_BACKEND=http://127.0.0.1:4000`.

Both layouts have a dark and a light theme and share their pieces (`app/sentry/`). The look was chosen by the
team, after a smart home app design; all drawing is done here in code. Red Hat Text is under the SIL Open Font
License (`app/fonts/`).

The report is a sample written by hand (`lib/sample-report.ts`). No AI runs in it, and it isn't connected to the
backend yet. The cross-out rule in `lib/judge.ts` is a copy of the prototype's, to be replaced by the backend's
answer once #4 is done. The data shape in `lib/types.ts` follows the proposal in #3, which isn't agreed yet.
The agent view plays a mock run written by hand (`lib/sample-run.ts`). It takes a list of saved steps, one `Run`
each (`lib/run.ts`, copied from `crates/agents`), so a real saved run plays the same way.

    npm install
    npm run dev      # http://localhost:3000
    npm test         # the cross-out rule, and what a slider may undo
    npm run build

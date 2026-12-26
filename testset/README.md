# Test set (#30)

Drafts marked by people, to measure which line rests on which source.

| Folder or file | Holds |
|---|---|
| `drafts/` | The drafts. One file can hold several |
| `sheet-01-05.md` | An empty sheet for drafts 1 to 5 |
| `answers/` | The final answers, agreed by two people |

## Adding a draft

Copy the shape of `drafts/d01-05.md`: a `## Draft 6: title` heading, lines that start `L1.`, a `References` row, then `[1] Authors (year). Title. https://...`. Cite as `[1]`, `[1, 2]` or `[1-3]`. A line can run onto the next row. Draft numbers must not repeat. Only public or self-written text: this repo is public.

## Marking

1. Two people who did not write the draft each fill their own copy of the sheet, without seeing the other's marks or the tool's answer.
2. Don't commit a filled sheet until both are done.
3. Where they differ, agree on one answer and write the reason in its `Note`.
4. Put the agreed sheet in `answers/`, and only that one.

In a sheet, write numbers only: `1, 3` after `Backed by:`, `L1, L2` after `Rests on lines:`, or `-`. Reasons go in `Note`. The command refuses anything else, and names the draft and line.

## The score

```sh
cargo run -p agents --example score
```

It needs `GEMINI_API_KEY` and `GROQ_API_KEY` in `.env`. It runs the draft check on every draft that has answers, and prints:

- **Backed by:** which references back each line.
- **Rests on:** which earlier lines a line depends on.

A paper whose page will not open is read from its open PDF on OpenAlex, or else only its abstract. `OPENALEX_API_KEY` is optional.

Precision is how much of what the tool said was right. Recall is how much of what the people marked the tool found. A line and source pair whose paper would not open is left out of the score and counted next to it.

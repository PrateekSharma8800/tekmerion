import "./book.css";

// An open book whose pages turn by themselves. Every leaf is printed like the two pages under it, so a
// turned leaf can go back unseen. One line on the right page is marked, and it turns red when it falls.
const page = (side: "left" | "right") => (
  <div className={`book-page book-${side}`}>{Array.from({ length: 8 }, (_, i) => <i key={i} />)}</div>
);

export default function Book({ out }: { out: boolean }) {
  return (
    <div className="book" data-out={out} aria-hidden="true">
      {page("left")}
      {page("right")}
      {[0, 1, 2].map((n) => <div key={n} className="book-leaf">{page("right")}{page("left")}</div>)}
    </div>
  );
}

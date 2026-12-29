import type { Metadata } from "next";
import Shared from "./shared";
import "../check/check.css";

export const metadata: Metadata = {
  title: "Tekmerion: a shared report",
  description: "Read a report and comment on its lines.",
  robots: { index: false, follow: false },
};

export default function Page() {
  return <Shared />;
}

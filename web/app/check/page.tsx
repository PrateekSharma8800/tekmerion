import type { Metadata } from "next";
import Check from "./check";
import "./check.css";

export const metadata: Metadata = {
  title: "Tekmerion: check a draft",
  description: "Check a draft, or ask a question.",
};

export default function Page() {
  return <Check />;
}

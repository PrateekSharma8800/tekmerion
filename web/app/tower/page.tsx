import type { Metadata } from "next";
import Tower from "./tower";
import "./tower.css";

export const metadata: Metadata = {
  title: "Tekmerion: your tower",
  description: "Paste your draft and see which one paper it stands on. Pull it out and watch what falls.",
};

export default function Page() {
  return <Tower />;
}

import type { Metadata } from "next";
import Account from "./account";
import "./sign-in.css";

export const metadata: Metadata = {
  title: "Tekmerion: sign in",
  description: "Sign in to keep your drafts and reports.",
};

export default function Page() {
  return <Account />;
}

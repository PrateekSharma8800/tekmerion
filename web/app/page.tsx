import App from "./sentry/app";
import Account from "./sign-in/account";
import "./sign-in/sign-in.css";

export default function Page() {
  return <Account home={<App start="home" />} />;
}

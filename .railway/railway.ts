// What runs on Railway. Look first with `railway config plan`, then `railway config apply`.
import { defineRailway, github, project, service, volume } from "railway/iac";

const SINGAPORE = "asia-southeast1-eqsg3a"; // the nearest one to India

export default defineRailway(() => {
  // The database and its backups. Losing this disk loses every account and report.
  const data = volume("backend-data", { region: SINGAPORE, sizeMB: 500 });

  const backend = service("backend", {
    source: github("PrateekSharma8800/tekmerion", { branch: "main" }),
    build: {
      builder: "DOCKERFILE",
      dockerfilePath: "Dockerfile",
      watchPatterns: ["crates/**", "Cargo.toml", "Cargo.lock", "Dockerfile"],
    },
    healthcheck: "/health",
    healthcheckTimeout: 120,
    replicas: { [SINGAPORE]: 1 }, // never more: SQLite, the queue and the limits live in one program
    volumeMounts: { "/data": data },
    env: {
      PORT: "4000",
      RAILWAY_RUN_UID: "0", // Railway's disks belong to root
      RAILWAY_DEPLOYMENT_DRAINING_SECONDS: "30",
      TEKMERION_DB_MB: "50", // seven backups are on the same disk
    },
  });

  return project("tekmerion", {
    // Secrets are set on Railway and never written here.
    variables: {
      ignore: ["*_API_KEY", "TEKMERION_SMTP", "TEKMERION_MAIL_FROM", "TEKMERION_URL", "TEKMERION_ALERT_URL", "TEKMERION_GOOGLE_ID", "TEKMERION_GOOGLE_SECRET"],
    },
    resources: [backend, data],
  });
});

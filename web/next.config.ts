import type { NextConfig } from "next";

// Where the backend runs. The browser only talks to the website, so the sign-in cookie belongs
// to the website too. Without this setting there is no /api.
const backend = process.env.TEKMERION_BACKEND?.replace(/\/+$/, "");

const headers = {
  // The page may talk to our own address and to Crossref, and to nobody else. So even a mistake in
  // the code can't send a draft away. No other site can put the page in a frame.
  "Content-Security-Policy": [
    "connect-src 'self' https://api.crossref.org",
    "frame-ancestors 'none'",
    "form-action 'self'",
    "base-uri 'self'",
    "object-src 'none'",
  ].join("; "),
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "same-origin",
  "Permissions-Policy": "camera=(), microphone=(), geolocation=()",
};

const nextConfig: NextConfig = {
  headers: async () => [
    { source: "/:path*", headers: Object.entries(headers).map(([key, value]) => ({ key, value })) },
  ],
  poweredByHeader: false,
  rewrites: async () => (backend ? [{ source: "/api/:path*", destination: `${backend}/api/:path*` }] : []),
  cacheComponents: true,
  partialPrefetching: true,
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
};

export default nextConfig;

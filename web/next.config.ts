import type { NextConfig } from "next";

// Where the backend runs. The browser only talks to the website, so the sign-in cookie belongs
// to the website too. Without this setting there is no /api.
const backend = process.env.TEKMERION_BACKEND?.replace(/\/+$/, "");

const nextConfig: NextConfig = {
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

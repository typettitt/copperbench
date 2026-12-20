import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: "./tests",
  testMatch: "**/*.spec.ts",
  webServer: {
    command: "npm run dev",
    url: "http://127.0.0.1:1420",
    reuseExistingServer: false,
  },
  use: {
    baseURL: "http://127.0.0.1:1420",
    channel: process.env.CI ? undefined : "chrome",
  },
});

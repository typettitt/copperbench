import { expect, test, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

async function load(page: Page, variants: Record<string, string>[]) {
  const rows = variants.map((variant, index) => ({
    id: String(index + 1),
    time: "2026-01-0" + (index + 1) + "T12:00:00Z",
    cable: "Jack " + index,
    device: "demo",
    adapter: "Simulated Ethernet",
    mode: "Full",
    target_mbps: "1000",
    mbps: "1000",
    gateway: "10.42.0.1",
    server: "10.42.0.2",
    peer_mbps: "1000",
    avg_ms: "0.58",
    max_ms: "1.10",
    jitter_ms: "0.21",
    upload_mbps: "820",
    download_mbps: "931.5",
    status: "PASS",
    ...variant,
  }));
  await page.addInitScript((history) => {
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string) => {
          if (cmd === "runtime_mode") return { simulation: true };
          if (cmd === "history") return structuredClone(history);
          if (cmd === "probe")
            return { wifi: false, wired: false, ports: [], route: null };
          throw new Error("Unexpected command " + cmd);
        },
      },
    });
  }, rows);
  await page.setViewportSize({ width: 840, height: 660 });
  await page.goto("/");
  await page
    .getByRole("button", { name: "Pin baseline", exact: true })
    .press("Enter");
  await expect(page.locator(".comparison")).toContainText(
    "Choose another saved run",
  );
}

test("pin a saved run, compare a filtered result and clear without rewriting history", async ({
  page,
}) => {
  await load(page, [
    { cable: "A".repeat(120) },
    { avg_ms: "0.42", upload_mbps: "893.3", download_mbps: "931.5" },
  ]);
  const search = page.getByLabel("Search history");
  await search.fill("Jack 1");
  await page.locator(".rows button").press("Space");
  await expect(page.locator(".comparison dd")).toHaveText([
    "-0.16 ms",
    "+73.3 Mbps",
    "0 Mbps",
  ]);
  await expect(page.locator("body")).toHaveJSProperty("scrollWidth", 840);
  const report = await new AxeBuilder({ page })
    .include(".history")
    .withTags(["wcag2a", "wcag2aa", "wcag21aa"])
    .analyze();
  expect(report.violations.map((v) => v.id)).toEqual([]);
  await page.getByRole("button", { name: "Unpin baseline" }).click();
  await expect(page.locator(".comparison")).toHaveCount(0);
  await search.clear();
  await expect(page.locator(".rows button")).toHaveCount(2);
  await expect(page.locator(".rows button").first()).toContainText("820");
  await expect(page.locator(".rows button").last()).toHaveAttribute(
    "aria-pressed",
    "true",
  );
});

test("Quick compares only latency measurements and preserves unavailable data", async ({
  page,
}) => {
  await load(page, [
    { mode: "Quick" },
    { mode: "Quick", avg_ms: "0", jitter_ms: "", max_ms: "n/a" },
  ]);
  await page.locator(".rows button").last().click();
  await expect(page.locator(".comparison dt")).toHaveText([
    "Avg latency",
    "Jitter",
    "Peak",
  ]);
  await expect(page.locator(".comparison dd")).toHaveText([
    "-0.58 ms",
    "Unavailable",
    "Unavailable",
  ]);
});

test("incompatible runs explain the mismatch and never show stale deltas", async ({
  page,
}) => {
  await load(page, [
    {},
    {},
    { device: "en7" },
    { mode: "Quick" },
    { target_mbps: "2500" },
    { mbps: "100" },
    { gateway: "" },
    { server: "10.42.0.3" },
    { peer_mbps: "" },
    { adapter: "Other" },
    { target_mbps: "" },
  ]);
  const rows = page.locator(".rows button");
  await rows.nth(1).click();
  await expect(page.locator(".comparison dd")).toHaveCount(3);
  for (const [index, reason] of [
    "separate",
    "mode",
    "speeds",
    "speeds",
    "gateway",
    "server",
    "server",
    "adapter",
    "speeds",
  ].entries()) {
    await rows.nth(index + 2).click();
    await expect(page.locator(".comparison")).toContainText(reason);
    await expect(page.locator(".comparison dd")).toHaveCount(0);
  }
});

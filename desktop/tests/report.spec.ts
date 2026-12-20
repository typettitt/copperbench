import { expect, test, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

const full = {
  id: "1",
  time: "2026-07-01T12:00:00Z",
  mode: "Full",
  status: "PASS",
  cable: "Private cable",
  device: "en14",
  adapter: "Private adapter",
  server: "10.0.0.3",
  gateway: "10.0.0.1",
  // Legacy rows may still contain inventory details. Never print them.
  category: "Private category",
  length: "189.7",
  length_unit: "ft",
  room: "Private room",
  wall_jack: "Private jack",
  end_a: "Private end",
  end_b: "Private termination",
  patch_panel: "X".repeat(80),
  reason: "Connected to 192.168.0.7",
  target_mbps: "1000",
  mbps: "1000",
  upload_mbps: "931.5",
  download_mbps: "941",
  upload_min_mbps: "800",
  received: "50",
  sent: "50",
  avg_ms: "0.24",
  rx_errors: "0",
  jitter_ms: "Private imported value",
};
const quick = {
  ...full,
  id: "2",
  device: "demo",
  mode: "Quick",
  cable: "Simulated cable",
  status: "CHECK",
};
async function load(page: Page, rows: (typeof full)[]) {
  await page.addInitScript((history) => {
    Object.assign(window, {
      print: () => sessionStorage.setItem("printed", "true"),
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string) => {
          if (cmd === "runtime_mode") return { simulation: true };
          if (cmd === "history") return history;
          if (cmd === "probe")
            return { wifi: false, wired: false, ports: [], route: null };
          throw new Error("Unexpected command " + cmd);
        },
      },
    });
  }, rows);
  await page.setViewportSize({ width: 840, height: 660 });
  await page.goto("/");
  return page.getByRole("button", { name: "Print report" });
}

test("prints only the selected redacted report with conditions and measured values", async ({
  page,
}) => {
  const open = await load(page, [full, quick]);
  await open.click();
  const dialog = page.getByRole("dialog", { name: "Print preview" });
  await expect(dialog).toBeVisible();
  await expect(dialog).not.toContainText(
    /Private|en14|10\.0\.|192\.168|XXXXX|Simulated cable/,
  );
  for (const text of [
    "Full",
    "PASS",
    "01 Jul 2026",
    "931.5 Mbps",
    "800 Mbps",
    "50 / 50",
    "0.24 ms",
    "cannot certify",
  ]) {
    await expect(dialog).toContainText(text);
  }
  await expect(
    dialog.locator("dl div").filter({ hasText: "RX errors" }),
  ).toHaveText("RX errors0");
  await expect(
    dialog.locator("dl div").filter({ hasText: "TX errors" }),
  ).toHaveText("TX errors—");
  expect(
    (await new AxeBuilder({ page }).include(".runReport").analyze()).violations,
  ).toEqual([]);
  await dialog.getByRole("button", { name: "Print", exact: true }).click();
  expect(await page.evaluate(() => sessionStorage.getItem("printed"))).toBe(
    "true",
  );
  await page.emulateMedia({ media: "print" });
  await expect(page.locator(".history")).toBeHidden();
  await expect(dialog.locator("button").first()).toBeHidden();
  await expect(dialog.locator("article")).toBeVisible();
});

test("cable labels require fresh consent and Quick simulations omit transfer fields", async ({
  page,
}) => {
  const open = await load(page, [full, quick]);
  await open.click();
  const dialog = page.getByRole("dialog");
  const toggle = dialog.getByLabel("Include cable label");
  await toggle.check();
  await expect(dialog).toContainText(full.cable);
  for (const privateValue of [
    full.room,
    full.gateway,
    full.server,
    full.device,
    full.adapter,
    full.reason,
    full.category,
    full.length,
    full.wall_jack,
    full.patch_panel,
    full.end_a,
    full.end_b,
    full.jitter_ms,
  ]) {
    await expect(dialog).not.toContainText(privateValue);
  }
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(
    true,
  );
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await open.click();
  await expect(toggle).not.toBeChecked();
  await expect(dialog).not.toContainText(full.cable);
  await dialog.getByRole("button", { name: "Close" }).click();
  await page.getByRole("button", { name: /Simulated cable/ }).click();
  await open.click();
  await expect(toggle).not.toBeChecked();
  await expect(dialog).not.toContainText(quick.cable);
  await expect(dialog).toContainText("Simulation");
  await expect(dialog).toContainText("Quick");
  await expect(dialog).toContainText("CHECK");
  await expect(dialog).not.toContainText(/931.5|LAN throughput|PASS/);
});

test("no report without a saved selection", async ({ page }) => {
  await expect(await load(page, [])).toBeDisabled();
});

test("a legacy room never expands the printout beyond the selected run", async ({
  page,
}) => {
  const open = await load(page, [
    full,
    {
      ...full,
      id: "3",
      cable: "Other cable",
      status: "REVIEW",
      upload_mbps: "730.4",
    },
  ]);
  await open.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.locator("select, table")).toHaveCount(0);
  await dialog.getByLabel("Include cable label").check();
  await page.emulateMedia({ media: "print" });
  const article = dialog.locator("article");
  await expect(article).toContainText(full.cable);
  await expect(article).toContainText("931.5 Mbps");
  await expect(article).not.toContainText(
    /Other cable|730\.4|Private room|Private jack|REVIEW/,
  );
  await expect(page.locator(".history")).toBeHidden();
});

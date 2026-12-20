import { expect, test } from "@playwright/test";

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string) => {
          if (cmd === "runtime_mode") return { simulation: true };
          if (cmd === "history")
            return [
              {
                id: "1",
                cable: "Saved 01",
                device: "demo",
                status: "PASS",
                mode: "Quick",
                time: "2026-01-01T00:00:00Z",
              },
            ];
          if (cmd === "probe")
            return { wifi: false, wired: false, ports: [], route: null };
          if (cmd === "start") sessionStorage.setItem("started", "yes");
          throw new Error("Unexpected command " + cmd);
        },
        transformCallback: () => 1,
      },
    });
  });
  await page.setViewportSize({ width: 840, height: 660 });
  await page.goto("/");
});

test("advance a label by keyboard without running or replacing saved history", async ({
  page,
}) => {
  const input = page.getByLabel("Cable label", { exact: true });
  await input.fill("Rack 7 / 009");
  await input.press("Tab");
  const next = page.getByRole("button", { name: "Next 010 · Rack 7 / 010" });
  await expect(next).toHaveText("Next 010");
  await expect(next).toBeFocused();
  await next.press("Enter");
  await expect(input).toHaveValue("Rack 7 / 010");
  await expect(page.locator(".rows button")).toHaveCount(1);
  await expect(page.locator(".rows button")).toContainText("Saved 01");
  await expect(page.locator("h1")).toHaveText("Saved 01");
  expect(
    await page.evaluate(() => sessionStorage.getItem("started")),
  ).toBeNull();
});

test("suggest only trailing numbers and respect label length and precision", async ({
  page,
}) => {
  const input = page.getByLabel("Cable label", { exact: true });
  const next = page.getByRole("button", { name: /^Next \d+ · / });
  for (const label of ["", "Hall", "5th floor", "Desk 01 ", "9".repeat(120)]) {
    await input.fill(label);
    await expect(next).toHaveCount(0);
  }
  for (const [before, after] of [
    ["Desk 99", "Desk 100"],
    ["9007199254740992", "9007199254740993"],
    ["0".repeat(120), "0".repeat(119) + "1"],
  ]) {
    await input.fill(before);
    const visible = await next.textContent();
    await expect(next).toHaveAccessibleName(`${visible} · ${after}`);
    await next.click();
    await expect(input).toHaveValue(after);
    await expect(page.locator("body")).toHaveJSProperty("scrollWidth", 840);
  }
});

import AxeBuilder from "@axe-core/playwright";
import { test, expect } from "@playwright/test";

test("Inspect a Linux link without starting a test", async ({ page }, info) => {
  await page.setViewportSize({ width: 840, height: 660 });
  const starts: string[] = [];
  await page.exposeFunction("recordStart", (s: string) => starts.push(s));
  await page.addInitScript(() => {
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string) => {
          if (cmd === "runtime_mode") return { simulation: true };
          if (cmd === "history") return [];
          if (cmd === "probe") {
            const unplugged = sessionStorage.getItem("unplugged") === "1";
            return {
              wifi: false,
              wired: !unplugged,
              route: null,
              ports: [
                {
                  dev: "enp1s0",
                  name: "r8169",
                  speed: unplugged ? null : 2500,
                  inspection: {
                    state: unplugged ? "down" : "up",
                    carrier: !unplugged,
                    fullDuplex: unplugged ? null : true,
                    rxPackets: "18348",
                    txPackets: "15021",
                    rxErrors: null,
                    txErrors: "0",
                  },
                },
              ],
            };
          }
          if (cmd === "start") await (window as any).recordStart(cmd);
          throw new Error("Unexpected invocation");
        },
      },
    });
  });
  await page.goto("/");
  const adapter = page.getByLabel("Ethernet adapter");
  await adapter.selectOption("enp1s0");
  const panel = page.getByRole("region", { name: "Current Ethernet link" });
  await expect(panel).toContainText("Carrier detected");
  await expect(panel).toContainText("2500 Mbps");
  const target = page.getByLabel("Target link speed", { exact: true });
  await expect(target.locator("option:checked")).toHaveText("Auto · 2500 Mbps");
  await target.selectOption("5000");
  await expect(page.getByText(/below the 5000 Mbps target/)).toBeVisible();
  await expect(panel.getByText("Unavailable", { exact: true })).toBeVisible();
  await expect(panel.getByText("0", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Run test" })).toHaveCount(0);
  await expect(page.locator("body")).toHaveJSProperty("scrollWidth", 840);
  await page.screenshot({
    path: info.outputPath("inspection.png"),
    fullPage: true,
  });
  const scan = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa"])
    .analyze();
  expect(scan.violations.map((v) => v.id)).toEqual([]);
  await page.evaluate(() => sessionStorage.setItem("unplugged", "1"));
  await page.getByRole("button", { name: "Refresh adapters" }).click();
  await expect(panel).toContainText("No carrier");
  await expect(panel).not.toContainText("2500 Mbps");
  await adapter.selectOption("demo");
  await expect(
    page.getByRole("button", { name: "Run simulation" }),
  ).toBeVisible();
  expect(starts).toEqual([]);
});

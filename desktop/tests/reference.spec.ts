import { expect, test, type Page } from "@playwright/test";

const pass = {
  id: "101",
  device: "en7",
  adapter: "Lab Ethernet",
  time: "2026-06-11T12:00:00Z",
  cable: "Golden cable",
  mode: "Full",
  status: "PASS",
  target_mbps: "1000",
  mbps: "1000",
  server: "10.0.0.5",
  peer_mbps: "",
  upload_mbps: "935.2",
  download_mbps: "912",
};

async function setup(page: Page, variants: Partial<typeof pass>[]) {
  const rows = variants.map((variant, i) => ({
    ...pass,
    id: String(i),
    ...variant,
  }));
  await page.addInitScript((history) => {
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        unregisterCallback: () => {},
        invoke: async (cmd: string, args: { request: unknown }) => {
          if (cmd === "runtime_mode") return { simulation: true };
          if (cmd === "history") return history;
          if (cmd === "probe")
            return {
              ports: [{ dev: "en7", name: "Lab Ethernet", speed: 1000 }],
              wired: true,
              wifi: false,
              route: "en7",
            };
          if (cmd === "start") {
            sessionStorage.setItem("request", JSON.stringify(args.request));
            return { status: "PASS" };
          }
          throw new Error("Unexpected command " + cmd);
        },
      },
    });
  }, rows);
  await page.setViewportSize({ width: 840, height: 660 });
  await page.goto("/");
  await page.getByLabel("Ethernet adapter").selectOption("en7");
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Desk 01");
  await page.getByLabel("iPerf3 server").fill(pass.server);
  return page.getByRole("combobox", { name: "Reference run", exact: true });
}

async function run(page: Page) {
  await page.evaluate(() => sessionStorage.removeItem("request"));
  await page.getByRole("button", { name: "Run test", exact: true }).click();
  await page.waitForFunction(() => sessionStorage.getItem("request") !== null);
  return page.evaluate(() => JSON.parse(sessionStorage.getItem("request")!));
}

test("only compatible Full passes can be selected and cleared", async ({
  page,
}) => {
  const picker = await setup(page, [
    pass,
    { device: "demo" },
    { device: "en9" },
    { adapter: "Other adapter" },
    { target_mbps: "2500" },
    { peer_mbps: "1000" },
    { server: "10.0.0.6" },
    { mode: "Quick" },
    { status: "FAIL" },
    { id: "" },
    { time: "" },
    { time: "bad" },
    { id: "abc" },
    { mbps: "100" },
    { upload_mbps: "1001" },
    { upload_mbps: "Infinity" },
    { download_mbps: "NaN" },
    { upload_mbps: "0" },
    { download_mbps: "-1" },
  ]);
  await expect(picker.getByRole("option")).toHaveCount(2);
  await expect(picker).toHaveValue("");
  await expect(picker).toHaveAccessibleDescription(/trusted pass.*90%/);
  await picker.selectOption({ label: "No reference" });
  await picker.selectOption(pass.id);
  expect(await run(page)).toMatchObject({
    referenceId: pass.id,
    full: true,
    server: pass.server,
  });
  await picker.selectOption("");
  expect(await run(page)).not.toHaveProperty("referenceId");
});

test("changes to the server link, server or mode cannot reuse stale references", async ({
  page,
}) => {
  const picker = await setup(page, [
    pass,
    { id: "102", peer_mbps: "1000" },
    { server: "8.8.8.8" },
  ]);
  await picker.selectOption(pass.id);
  await page
    .getByLabel("Server port speed", { exact: true })
    .selectOption("1000");
  await expect(picker).toHaveValue("");
  await picker.selectOption("102");
  const server = page.getByLabel("iPerf3 server");
  await server.fill("8.8.8.8");
  await expect(picker).toHaveCount(0);
  await server.fill(pass.server);
  await expect(picker).toHaveValue("");
  await picker.selectOption(pass.id);
  await page.getByRole("button", { name: "Quick", exact: true }).click();
  await expect(picker).toHaveCount(0);
  expect(await run(page)).not.toHaveProperty("referenceId");
});

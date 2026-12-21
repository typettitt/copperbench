import { expect, test, type Page } from "@playwright/test";
import AxeBuilder from "@axe-core/playwright";

const dock = { dev: "en7", name: "USB Ethernet", speed: 1000, active: true };
const spare = { ...dock, dev: "en8", name: "Other Ethernet" };
const saved = {
  id: "1",
  device: "demo",
  time: "2026-07-08T12:00:00Z",
  mode: "Quick",
  status: "PASS",
  cable: "Old sample",
};

async function release(
  page: Page,
  platform: string,
  ports: object[] = [],
  history: object[] = [],
  launchPeer?: { server: string; peer: number },
) {
  const starts: Record<string, unknown>[] = [];
  await page.exposeFunction("recordStart", (req: Record<string, unknown>) =>
    starts.push(req),
  );
  await page.addInitScript(
    ({ platform, ports, history, launchPeer }) => {
      Object.assign(window, {
        __TAURI_INTERNALS__: {
          transformCallback: () => 1,
          unregisterCallback: () => {},
          invoke: async (
            cmd: string,
            args: { request: Record<string, unknown>; peer?: string },
          ) => {
            if (cmd === "runtime_mode") {
              if (platform === "pending") return new Promise(() => {});
              if (platform === "error") throw new Error("Mode unavailable");
              if (platform === "malformed") return { simulation: "true" };
              return { simulation: false, platform, launchPeer };
            }
            if (cmd === "history") return history;
            if (cmd === "probe") {
              const current =
                JSON.parse(sessionStorage.getItem("ports") ?? "null") ?? ports;
              return {
                ports: current,
                route:
                  launchPeer && args.peer === launchPeer.server
                    ? "en7"
                    : sessionStorage.getItem("route"),
                wired: platform === "windows" || current.length > 0,
                wifi: true,
              };
            }
            if (cmd === "start") {
              await (
                window as unknown as {
                  recordStart: (req: Record<string, unknown>) => Promise<void>;
                }
              ).recordStart(args.request);
              return { status: "PASS" };
            }
            throw new Error("Unexpected command " + cmd);
          },
        },
      });
    },
    { platform, ports, history, launchPeer },
  );
  await page.setViewportSize({ width: 840, height: 660 });
  await page.goto("/");
  return {
    starts,
    adapter: page.getByLabel("Ethernet adapter"),
    run: page.getByRole("button", { name: "Run test", exact: true }),
  };
}

async function updatePorts(page: Page, ports: object[]) {
  await page.evaluate(
    (list) => sessionStorage.setItem("ports", JSON.stringify(list)),
    ports,
  );
  await page.getByRole("button", { name: "Refresh adapters" }).click();
}

async function noPractice(page: Page) {
  await expect(
    page.locator('option[value="demo"],option[value="healthy"]'),
  ).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Run simulation" }),
  ).toHaveCount(0);
  await expect(page.locator("form")).not.toContainText(
    /simulation|demo|practice/i,
  );
  await expect(page.locator("header")).not.toContainText(
    /simulation|demo|practice/i,
  );
}

test("macOS release chooses a connected port and retains the selection through unplug", async ({
  page,
}) => {
  const { adapter, starts, run } = await release(page, "macos", [
    { ...spare, active: false },
    dock,
    { ...dock, dev: "demo" },
  ]);
  await expect(adapter).toHaveValue("en7");
  await noPractice(page);
  await expect(
    page.getByRole("textbox", { name: "Cable label", exact: true }),
  ).toHaveValue("");
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Jack 12");
  await page.getByRole("button", { name: "Quick", exact: true }).click();
  await expect(run).toBeEnabled();
  await run.click();
  await expect.poll(() => starts.length).toBe(1);
  expect(starts[0]).toMatchObject({
    device: "en7",
    label: "Jack 12",
    full: false,
    scenario: "healthy",
  });
  await updatePorts(page, [spare]);
  await expect(run).toBeDisabled();
  await expect(adapter).toHaveValue("en7");
  await updatePorts(page, [spare, dock]);
  await expect(page.locator(".source")).toContainText("en7");
  await expect(adapter).toHaveValue("en7");
  expect(starts).toHaveLength(1);
});

test("macOS release waits for an adapter without offering practice", async ({
  page,
}) => {
  const { adapter, starts, run } = await release(page, "macos");
  await expect(page.locator("h1")).toHaveText("No supported adapter");
  await expect(page.locator(".source")).toContainText("Wi-Fi connected");
  await expect(adapter).toBeDisabled();
  await expect(run).toHaveCount(0);
  await noPractice(page);
  await updatePorts(page, [dock]);
  await expect(adapter).toHaveValue("en7");
  await expect(run).toBeDisabled();
  expect(starts).toEqual([]);
});

test("Windows release shows connection status and keeps synthetic history distinct", async ({
  page,
}) => {
  const { starts, run } = await release(
    page,
    "windows",
    [],
    [saved, { ...saved, id: "2", device: "en7", scenario: "slow" }],
  );
  await expect(page.locator(".source")).toContainText("Ethernet connected");
  await expect(page.locator("form")).toContainText("Windows");
  await expect(run).toHaveCount(0);
  await noPractice(page);
  const connections = page.getByRole("region", { name: "Network connections" });
  await expect(connections.locator("dt")).toHaveText(["Ethernet", "Wi-Fi"]);
  await expect(connections.locator("dd")).toHaveText([
    "Connected",
    "Connected",
  ]);
  await expect(page.locator(".rows button")).toHaveCount(2);
  for (const item of await page.locator(".rows button").all()) {
    await expect(item).toContainText("Sim ·");
    await item.click();
    await expect(page.locator(".summary")).toContainText("Saved simulation");
  }
  await page.getByRole("button", { name: "Print report" }).click();
  await expect(page.getByRole("dialog")).toContainText(
    "Synthetic measurements",
  );
  expect(starts).toEqual([]);
});

test("Windows inspects the selected link without live traffic", async ({
  page,
}) => {
  const inspection = {
    state: "up",
    carrier: true,
    fullDuplex: null,
    rxPackets: "9007199254740993",
    txPackets: "10",
    rxErrors: "0",
    txErrors: "2",
  };
  const fast = { dev: "if3", name: "Ethernet", speed: 1000, inspection };
  const slow = { dev: "if7", name: "Dock", speed: 100, inspection };
  const { adapter, starts, run } = await release(page, "windows", [fast, slow]);
  const panel = page.getByRole("region", { name: "Current Ethernet link" });
  await expect(panel).toContainText("1000 Mbps");
  await adapter.selectOption("if7");
  await expect(panel).toContainText("100 Mbps");
  const warning = page.getByText(/below the 1000 Mbps target/);
  await expect(warning).toBeVisible();
  const target = page.getByLabel("Target link speed", { exact: true });
  await target.selectOption("100");
  await expect(warning).toHaveCount(0);
  await adapter.selectOption("if3");
  await expect(target).toHaveValue("auto");
  await adapter.selectOption("if7");
  await expect(target).toHaveValue("100");
  await target.selectOption("auto");
  await expect(warning).toBeVisible();
  await expect(panel).toContainText("9,007,199,254,740,993");
  await expect(panel).toContainText("Unknown");
  await updatePorts(page, [
    fast,
    {
      ...slow,
      speed: null,
      inspection: { ...inspection, carrier: false, state: "down" },
    },
  ]);
  await expect(panel).toContainText("No carrier");
  await expect(warning).toHaveCount(0);
  await expect(panel).not.toContainText("100 Mbps");
  await expect(adapter).toHaveValue("if7");
  await expect(run).toHaveCount(0);
  await expect(page.locator("body")).toHaveJSProperty("scrollWidth", 840);
  expect(starts).toEqual([]);
});

test("Linux ports without live capability only offer inspection", async ({
  page,
}) => {
  const { starts, run } = await release(page, "linux", [
    {
      ...dock,
      inspection: {
        state: "up",
        carrier: true,
        fullDuplex: true,
        rxPackets: null,
        txPackets: null,
        rxErrors: null,
        txErrors: null,
      },
    },
  ]);
  await expect(
    page.getByRole("region", { name: "Current Ethernet link" }),
  ).toContainText("Carrier detected");
  await noPractice(page);
  await expect(run).toHaveCount(0);
  const scan = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa"])
    .analyze();
  expect(scan.violations.map((v) => v.id)).toEqual([]);
  expect(starts).toEqual([]);
});

for (const mode of ["pending", "error", "malformed"]) {
  test("release fails closed when native mode is " + mode, async ({ page }) => {
    const { adapter, starts, run } = await release(page, mode, [dock]);
    await expect(page.locator(".source")).toContainText("Ethernet connected");
    await expect(page.locator("h1")).toHaveText(
      mode === "pending" ? "Checking links…" : "Runtime unavailable",
    );
    await expect(adapter).toBeDisabled();
    await noPractice(page);
    await expect(run).toHaveCount(0);
    await page
      .locator("form")
      .evaluate((form) => (form as HTMLFormElement).requestSubmit());
    expect(starts).toEqual([]);
  });
}

test("target follows faster detected speeds but never hides a downshift or overrides manual selection", async ({
  page,
}) => {
  const { adapter } = await release(page, "macos", [
    { ...dock, speed: 100 },
    spare,
  ]);
  const target = page.getByLabel("Target link speed", { exact: true });
  await expect(target.locator("option:checked")).toHaveText("Auto · 1000 Mbps");
  await updatePorts(page, [{ ...dock, speed: 2500 }, spare]);
  await expect(target.locator("option:checked")).toHaveText("Auto · 2500 Mbps");
  await updatePorts(page, [{ ...dock, speed: 1000 }, spare]);
  await expect(page.locator(".source")).toContainText("1000 Mbps");
  await expect(target.locator("option:checked")).toHaveText("Auto · 2500 Mbps");
  await expect(page.locator("form")).toContainText(
    "below the 2500 Mbps target",
  );
  await target.selectOption("5000");
  await updatePorts(page, [{ ...dock, speed: 10000 }, spare]);
  await expect(page.locator(".source")).toContainText("10000 Mbps");
  await expect(target).toHaveValue("5000");
  await adapter.selectOption("en8");
  await expect(target.locator("option:checked")).toHaveText("Auto · 1000 Mbps");
  await adapter.selectOption("en7");
  await expect(target).toHaveValue("5000");
  await target.selectOption("auto");
  await expect(target.locator("option:checked")).toHaveText(
    "Auto · 10000 Mbps",
  );
  await expect(
    page.getByLabel("Server port speed", { exact: true }),
  ).toHaveValue("0");
});

test("peer handoff uses the direct adapter and waits for an explicit start", async ({
  page,
}) => {
  const server = "10.42.0.2";
  const { adapter, starts, run } = await release(
    page,
    "macos",
    [spare, dock],
    [saved],
    { server, peer: 1000 },
  );
  await expect(adapter).toHaveValue("en7");
  await expect(page.getByLabel("iPerf3 server")).toHaveValue(server);
  await expect(
    page.getByLabel("Server port speed", { exact: true }),
  ).toHaveValue("1000");
  await expect(
    page.getByRole("button", { name: "Full", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("h1")).not.toHaveText(saved.cable);
  await expect(run).toBeEnabled();
  expect(
    await page.evaluate(() =>
      localStorage.getItem("copperbench.serverProfiles.v1"),
    ),
  ).toBeNull();
  expect(starts).toEqual([]);
  await run.click();
  await expect.poll(() => starts.length).toBe(1);
  expect(starts[0]).toMatchObject({
    device: "en7",
    server,
    peer: 1000,
    full: true,
  });
});

test("peer handoff blocks a route outside Ethernet and leaves unknown speed blank", async ({
  page,
}) => {
  const { adapter, starts, run } = await release(page, "macos", [spare], [], {
    server: "10.42.0.2",
    peer: 0,
  });
  await expect(adapter).toHaveValue("en8");
  await expect(
    page.getByLabel("Server port speed", { exact: true }),
  ).toHaveValue("0");
  await expect(run).toBeDisabled();
  await expect(
    page.getByText(/Choose a server directly reachable/),
  ).toBeVisible();
  expect(starts).toEqual([]);
});

for (const platform of ["linux", "windows"]) {
  test(
    platform + " live ports gate Full by route and Quick by carrier",
    async ({ page }, info) => {
      await page.clock.install({ time: new Date("2026-01-01T00:00:00Z") });
      const dev = platform === "linux" ? "enp1s0" : "if7";
      const inspection = {
        state: "up",
        carrier: true,
        fullDuplex: true,
        rxPackets: "100",
        txPackets: "20",
        rxErrors: "0",
        txErrors: "1",
      };
      const port = { dev, name: "Wired", speed: 1000, inspection, live: true };
      const server = "10.42.0.50";
      await page.addInitScript(
        (server) =>
          localStorage.setItem(
            "copperbench.serverProfiles.v1",
            JSON.stringify([{ name: "Bench", server, peer: 1000 }]),
          ),
        server,
      );
      const { adapter, starts, run } = await release(
        page,
        platform,
        [{ ...port, dev: "other", live: false }, port],
        [
          {
            ...saved,
            device: dev,
            adapter: port.name,
            server,
            mode: "Full",
            target_mbps: "1000",
            mbps: "1000",
            peer_mbps: "1000",
            upload_mbps: "905",
            download_mbps: "927",
          },
        ],
      );
      await expect(adapter).toHaveValue(dev);
      await page.getByText("Link details", { exact: true }).click();
      await expect(
        page.getByRole("region", { name: "Current Ethernet link" }),
      ).toContainText("Carrier detected");
      await page.getByText("Link details", { exact: true }).click();
      await page
        .getByLabel("Server profile", { exact: true })
        .selectOption({ label: "Bench" });
      await page.getByLabel("Reference run", { exact: true }).selectOption("1");
      await expect(page.locator(".source")).toContainText("Route unverified");
      await expect(run).toBeDisabled();
      await page.evaluate(() => sessionStorage.setItem("route", "other"));
      await updatePorts(page, [port]);
      await expect(page.locator(".source")).toContainText("Different route");
      await expect(run).toBeDisabled();
      await page.evaluate((dev) => sessionStorage.setItem("route", dev), dev);
      await updatePorts(page, [port]);
      await expect(run).toBeEnabled();
      for (const [width, height] of [
        [1160, 800],
        [840, 660],
      ]) {
        await page.setViewportSize({ width, height });
        await expect(page.locator("body")).toHaveJSProperty(
          "scrollWidth",
          width,
        );
        await expect(run).toBeInViewport({ ratio: 1 });
        const scroll = page.locator(".setupScroll");
        const instructions = page.locator("form > small");
        const box = await scroll.boundingBox();
        const hint = await instructions.boundingBox();
        expect(box!.y + box!.height).toBeLessThanOrEqual(hint!.y);
        await page
          .getByLabel("Reference run", { exact: true })
          .scrollIntoViewIfNeeded();
        await expect(
          page.getByLabel("Reference run", { exact: true }),
        ).toBeInViewport({ ratio: 1 });
        await page.screenshot({
          path: info.outputPath(platform + "-" + width + ".png"),
        });
      }
      await run.click();
      await expect.poll(() => starts.length).toBe(1);
      expect(starts[0]).toMatchObject({
        device: dev,
        server,
        peer: 1000,
        referenceId: "1",
        full: true,
      });
      await page.getByRole("button", { name: "Quick", exact: true }).click();
      await updatePorts(page, [
        { ...port, inspection: { ...inspection, carrier: null } },
      ]);
      await expect(run).toBeDisabled();
      await expect(page.locator(".source")).toContainText(
        "Ethernet link unknown",
      );
      await updatePorts(page, [port]);
      await expect(run).toBeEnabled();
      const label = page.getByRole("textbox", {
        name: "Cable label",
        exact: true,
      });
      await label.fill("Jack 01");
      await updatePorts(page, [
        { ...port, inspection: { ...inspection, carrier: false } },
      ]);
      await expect(run).toBeDisabled();
      await page.clock.runFor(650);
      await updatePorts(page, [port]);
      await expect(label).toHaveAccessibleDescription(/Ethernet reconnected/);
      await expect(run).toBeDisabled();
      await label.fill("Jack 02");
      await run.click();
      await expect.poll(() => starts.length).toBe(2);
      expect(starts[1]).toMatchObject({
        device: dev,
        server: "",
        peer: null,
        full: false,
      });
      expect(starts[1]).not.toHaveProperty("referenceId");
      await updatePorts(page, [{ ...port, live: false }]);
      await expect(run).toHaveCount(0);
      await expect(page.locator("form")).toContainText("inspection only");
    },
  );
}

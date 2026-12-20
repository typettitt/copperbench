import { expect, test, type Page } from "@playwright/test";

type Probe = { force: boolean; peer: string };
type Request = { device: string; full: boolean; server: string; label: string };

async function dashboard(page: Page, connected: boolean) {
  // Mutate only the simulated hardware. The UI has to poll for every change.
  const link = {
    connected,
    detached: false,
    failed: false,
    hold: null as Promise<void> | null,
    route: null as string | null | Promise<string | null>,
  };
  const probes: Probe[] = [];
  const starts: Request[] = [];
  await page.exposeFunction("mockProbe", async (args: Probe) => {
    probes.push(args);
    if (link.failed) throw new Error("Probe interrupted");
    return {
      ports: link.detached
        ? []
        : [{ dev: "en7", name: "Dock", active: link.connected, speed: 1000 }],
      wifi: true,
      wired: !link.detached && link.connected,
      route: args.peer && link.connected ? await link.route : null,
    };
  });
  await page.exposeFunction("mockStart", (request: Request) => {
    starts.push(request);
    return link.hold;
  });
  await page.addInitScript(() => {
    const api = window as unknown as {
      mockProbe: (args: Probe) => Promise<unknown>;
      mockStart: (request: Request) => Promise<void>;
    };
    const history: Record<string, string>[] = [];
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        unregisterCallback: () => {},
        invoke: async (cmd: string, args: Probe & { request: Request }) => {
          if (cmd === "runtime_mode") return { simulation: true };
          if (cmd === "probe") return api.mockProbe(args);
          if (cmd === "history") return structuredClone(history);
          if (cmd === "start") {
            await api.mockStart(args.request);
            const row = {
              id: String(history.length + 1),
              device: args.request.device,
              cable: args.request.label,
              mode: args.request.full ? "Full" : "Quick",
              status: "PASS",
              time: "2026-03-01T09:42:13Z",
              avg_ms: "0.82",
            };
            history.unshift(row);
            return row;
          }
          throw new Error("Unexpected command " + cmd);
        },
      },
    });
  });
  await page.setViewportSize({ width: 840, height: 660 });
  await page.goto("/");
  const adapter = page.getByLabel("Ethernet adapter");
  const label = page.getByLabel("Cable label", { exact: true });
  const source = page.locator(".source");
  const run = page.getByRole("button", { name: "Run test", exact: true });
  return { link, probes, starts, adapter, label, source, run };
}

async function refresh(page: Page, probes: Probe[]) {
  const count = probes.filter((p) => p.force).length;
  const button = page.getByRole("button", { name: "Refresh adapters" });
  await button.click();
  await expect
    .poll(() => probes.filter((p) => p.force).length)
    .toBeGreaterThan(count);
  await expect(button).toBeEnabled();
}

test("plugging in updates the header without leaving simulation", async ({
  page,
}) => {
  const { link, probes, starts, adapter, label, source } = await dashboard(
    page,
    false,
  );
  await expect(source).toContainText("Wi-Fi");
  await expect(source).toContainText("Simulation");
  await label.fill("Practice 01");
  link.connected = true;
  await expect(source).toContainText("Ethernet");
  await expect(source).toContainText("Simulation");
  await expect(adapter).toHaveValue("demo");
  await expect(label).toHaveValue("Practice 01");
  await expect(
    page.getByRole("button", { name: "Run simulation" }),
  ).toBeEnabled();
  expect(probes.at(-1)).toMatchObject({ force: false, peer: "" });
  expect(starts).toEqual([]);
});

test("selected cable loss disables Quick despite Wi-Fi and a stale negotiated speed", async ({
  page,
}) => {
  const { link, starts, adapter, label, run, probes } = await dashboard(
    page,
    true,
  );
  await adapter.selectOption("en7");
  await label.fill("Port 07");
  await page.getByRole("button", { name: "Quick", exact: true }).click();
  await expect(run).toBeEnabled();
  link.connected = false;
  await expect(run).toBeDisabled();
  await expect(page.locator(".instrument")).toHaveClass(/\bunavailable\b/);
  await expect(adapter).toHaveValue("en7");
  await label.press("Enter");
  expect(starts).toEqual([]);
  const down = probes.length;
  await expect.poll(() => probes.length).toBeGreaterThan(down);
  link.connected = true;
  const reuse = page.getByRole("button", { name: "Reuse label" });
  await expect(reuse).toBeVisible();
  await expect(run).toBeDisabled();
  await label.press("Enter");
  await reuse.click();
  expect(starts).toEqual([]);
  await expect(run).toBeEnabled();
  await expect(page.locator(".instrument")).not.toHaveClass(/\bunavailable\b/);
  await expect(label).toHaveValue("Port 07");
  await run.click();
  await expect(page.locator(".rows button")).toContainText("Port 07");
  expect(starts).toEqual([
    expect.objectContaining({ device: "en7", full: false, server: "" }),
  ]);
  link.connected = false;
  await expect(run).toBeDisabled();
  await expect(page.locator(".summary .eyebrow")).toContainText(
    "Saved test · en7",
  );
  await expect(
    page.getByRole("status", { name: "Current connection" }),
  ).toContainText("No Ethernet link");
  await expect(page.locator("h1")).toHaveText("Port 07");
  await expect(page.locator(".badge")).toHaveText("PASS");
  await expect(page.locator(".instrument")).not.toHaveClass(/\bunavailable\b/);
  await expect(page.locator(".rows button")).toHaveCount(1);
  await page.getByRole("button", { name: "Back to setup" }).press("Enter");
  await expect(page.locator(".summary .eyebrow")).toHaveText(
    "Waiting for Ethernet",
  );
  await expect(page.locator(".badge")).toHaveText("Waiting");
  await expect(page.locator(".rows button")).toHaveAttribute(
    "aria-pressed",
    "false",
  );
  await expect(run).toBeDisabled();
  expect(starts).toHaveLength(1);
});

test("confirmed swap gates Quick until a distinct label, preserving the saved run", async ({
  page,
}) => {
  const { link, starts, adapter, label, run, probes, source } = await dashboard(
    page,
    true,
  );
  await adapter.selectOption("en7");
  await page.getByRole("button", { name: "Quick", exact: true }).click();
  await label.fill("Desk 01");
  await run.click();
  await expect(page.locator(".rows button")).toHaveCount(1);
  await expect(run).toBeEnabled();
  link.connected = false;
  await refresh(page, probes);
  await expect(source).toContainText("No Ethernet link");
  const down = probes.length;
  await expect.poll(() => probes.length).toBeGreaterThan(down);
  link.connected = true;
  await refresh(page, probes);
  await expect(label).toHaveAccessibleDescription(/Ethernet reconnected/);
  await label.fill(" desk 01 ");
  await expect(run).toBeDisabled();
  await label.fill("Desk 02");
  await expect(run).toBeEnabled();
  await label.fill("Desk 01");
  await expect(run).toBeDisabled();
  await page.getByRole("button", { name: /Next 02/ }).click();
  await expect(label).toHaveValue("Desk 02");
  await expect(run).toBeEnabled();
  await expect(page.locator("h1")).toHaveText("Desk 01");
  await expect(page.locator(".rows button")).toHaveCount(1);
  expect(starts).toHaveLength(1);
  await run.click();
  await expect(page.locator(".rows button")).toHaveCount(2);
  expect(starts.map((s) => s.label)).toEqual(["Desk 01", "Desk 02"]);
});

test("first connection, brief flaps and probe failures do not invalidate a prepared label", async ({
  page,
}) => {
  await page.clock.install({ time: new Date("2026-01-01T00:00:00Z") });
  const { link, starts, adapter, label, run, probes, source } = await dashboard(
    page,
    false,
  );
  await adapter.selectOption("en7");
  await page.getByRole("button", { name: "Quick", exact: true }).click();
  await label.fill("Jack 3");
  link.connected = true;
  await refresh(page, probes);
  await expect(run).toBeEnabled();
  await page.clock.pauseAt(new Date("2026-01-01T00:01:00Z"));
  async function sample() {
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.clock.runFor(20);
  }
  link.connected = false;
  await sample();
  await expect(run).toBeDisabled();
  link.connected = true;
  await sample();
  await expect(run).toBeEnabled();
  link.failed = true;
  await sample();
  await expect(source).toContainText("Adapter unavailable");
  await page.clock.runFor(2000);
  link.failed = false;
  await sample();
  await expect(run).toBeEnabled();
  await expect(label).toHaveValue("Jack 3");
  expect(starts).toEqual([]);
});

test("Full detects a detached dock, rejects an unstable return and clears on adapter change", async ({
  page,
}) => {
  await page.clock.install({ time: new Date("2026-01-01T00:00:00Z") });
  const { link, starts, adapter, label, run, probes, source } = await dashboard(
    page,
    true,
  );
  await adapter.selectOption("en7");
  await label.fill("Dock 09");
  link.route = "en7";
  await page.getByLabel("iPerf3 server").fill("10.42.0.2");
  await expect(run).toBeEnabled();
  await page.clock.pauseAt(new Date("2026-01-01T00:01:00Z"));
  async function sample(detached: boolean) {
    const before = probes.length;
    link.detached = detached;
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.clock.runFor(20);
    await expect.poll(() => probes.length).toBeGreaterThan(before);
  }
  await sample(true);
  await expect(source).toContainText("Adapter unavailable");
  await page.clock.runFor(600);
  await sample(false);
  await expect(source).toContainText("Checking Ethernet link");
  await expect(run).toBeDisabled();
  await sample(true);
  await expect(source).toContainText("Adapter unavailable");
  await page.clock.runFor(600);
  await sample(false);
  await expect(source).toContainText("Checking Ethernet link");
  await expect(page.getByRole("button", { name: "Reuse label" })).toHaveCount(
    0,
  );
  await page.clock.runFor(600);
  await expect(label).toHaveAccessibleDescription(/Ethernet reconnected/);
  await expect(run).toBeDisabled();
  await adapter.selectOption("demo");
  await label.fill("Dock 09");
  await expect(page.getByRole("button", { name: "Reuse label" })).toHaveCount(
    0,
  );
  await expect(
    page.getByRole("button", { name: "Run simulation" }),
  ).toBeEnabled();
  expect(starts).toEqual([]);
});

test("Full checks the actual peer route and blocks Wi-Fi fallback", async ({
  page,
}) => {
  const { link, probes, starts, adapter, label, run } = await dashboard(
    page,
    true,
  );
  await adapter.selectOption("en7");
  await label.fill("Rack 5");
  link.route = "en0";
  await page.getByLabel("iPerf3 server").fill("10.42.0.2");
  await expect(page.locator(".source")).toContainText("Different route");
  await expect(run).toBeDisabled();
  await label.press("Enter");
  expect(starts).toEqual([]);
  expect(probes.at(-1)?.peer).toBe("10.42.0.2");
  link.route = "en7";
  await page.getByRole("button", { name: "Refresh adapters" }).click();
  await expect(run).toBeEnabled();
  expect(probes).toContainEqual(
    expect.objectContaining({ force: true, peer: "10.42.0.2" }),
  );
  link.route = "en0";
  await expect(run).toBeDisabled();
  await expect(adapter).toHaveValue("en7");
  expect(starts).toEqual([]);
});

test("changing the server revokes a prior matching route while the new lookup is pending", async ({
  page,
}) => {
  const { link, probes, starts, adapter, label, run } = await dashboard(
    page,
    true,
  );
  await adapter.selectOption("en7");
  await label.fill("Desk 04");
  const server = page.getByLabel("iPerf3 server");
  link.route = "en7";
  await server.fill("10.42.0.2");
  await expect(run).toBeEnabled();
  let finish!: (route: string | null) => void;
  link.route = new Promise<string | null>((resolve) => {
    finish = resolve;
  });
  try {
    await server.fill("10.42.0.3");
    await expect.poll(() => probes.at(-1)?.peer).toBe("10.42.0.3");
    await expect(page.locator(".source")).toContainText("Checking route");
    await expect(run).toBeDisabled();
    await label.press("Enter");
  } finally {
    finish(null);
  }
  await expect(page.locator(".source")).toContainText("Route unverified");
  await expect(run).toBeDisabled();
  expect(starts).toEqual([]);
});

test("discovery stays paused through a measurement and resumes on completion", async ({
  page,
}) => {
  await page.clock.install();
  const { link, source, probes, starts } = await dashboard(page, true);
  await expect(source).toContainText("Ethernet");
  let release!: () => void;
  link.hold = new Promise<void>((resolve) => {
    release = resolve;
  });
  try {
    await page.getByRole("button", { name: "Run simulation" }).click();
    await expect(
      page.getByRole("button", { name: "Cancel test" }),
    ).toBeVisible();
    await expect.poll(() => starts.length).toBe(1);
    const before = probes.length;
    link.connected = false;
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.clock.runFor(10000);
    expect(probes).toHaveLength(before);
  } finally {
    release();
  }
  await expect(source).toContainText("Wi-Fi");
  await expect(page.locator(".badge")).toHaveText("PASS");
});

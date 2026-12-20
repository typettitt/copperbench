import AxeBuilder from "@axe-core/playwright";
import { test, expect, type Page } from "@playwright/test";

async function failNext(
  page: Page,
  command: "start" | "history" | "probe" | "csv_file",
  message: string,
) {
  await page.evaluate(
    ([cmd, error]) => sessionStorage.setItem("fail:" + cmd, error),
    [command, message],
  );
}

// Fail before any off-origin request can leave the test browser.
const blocked = new WeakMap<Page, string[]>();
test.beforeEach(async ({ page, context, baseURL }) => {
  const denied: string[] = [];
  blocked.set(page, denied);
  const origin = new URL(baseURL!).origin;
  await context.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin === origin) return route.continue();
    denied.push(url.origin);
    return route.abort();
  });
  await context.routeWebSocket(
    (url) => url.origin !== origin.replace("http:", "ws:"),
    (socket) => {
      denied.push(new URL(socket.url()).origin);
      return socket.close();
    },
  );
});
test.afterEach(async ({ page }) => {
  expect(blocked.get(page)).toEqual([]);
});

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    // Each test has its own browser context. A reload retains only saved runs.
    const rows: Record<string, string>[] = JSON.parse(
      sessionStorage.getItem("runs") ?? "[]",
    );
    function save(row: Record<string, string>) {
      rows.unshift(row);
      sessionStorage.setItem("runs", JSON.stringify(rows));
    }
    let aborted = false;
    const callbacks = new Map();
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: (cb: Function) => {
          callbacks.set(1, cb);
          return 1;
        },
        unregisterCallback: () => {},
        invoke: async (cmd: string, args: any) => {
          if (cmd === "runtime_mode") return { simulation: true };
          const error = sessionStorage.getItem("fail:" + cmd);
          if (error !== null) {
            sessionStorage.removeItem("fail:" + cmd);
            throw error;
          }
          if (cmd === "probe")
            return {
              ports: [{ dev: "en7", name: "Test adapter", speed: 1000 }],
              wifi: false,
              wired: true,
              route: "en7",
            };
          // Real IPC returns a snapshot, never a shared mutable array.
          if (cmd === "history") {
            if (sessionStorage.getItem("delayHistory")) {
              await new Promise<void>((resolve) =>
                window.addEventListener("release-history", () => resolve(), {
                  once: true,
                }),
              );
            }
            return structuredClone(rows);
          }
          if (cmd === "csv_file") {
            if (!args.importing) return "History exported.";
            save({
              id: String(rows.length + 1),
              cable: "Archive A",
              time: "2025-05-04T11:11:00Z",
              device: "en8",
              adapter: "Archive adapter",
              status: "CHECK",
              reason: "Review the connection.",
            });
            return "Imported 1 runs.";
          }
          if (cmd === "cancel") {
            aborted = true;
            return;
          }
          if (cmd === "start") {
            aborted = false;
            const { label, full, device, target, server } = args.request;
            const data = {
              cable: label,
              device,
              mode: full ? "Full" : "Quick",
              adapter: device === "demo" ? "Demo adapter" : "Test adapter",
              server: full && device !== "demo" ? server : "",
              mbps: String(target),
              target_mbps: String(target),
            };
            callbacks.get(1)({ index: 0, message: { event: "ping", data } });
            callbacks.get(1)({
              index: 1,
              message: { event: "samples", data: { values: [0.6, 0.8, 0.7] } },
            });
            if (label === "Hold upload") {
              callbacks.get(1)({
                index: 2,
                message: { event: "upload", data },
              });
              await new Promise<void>((resolve) =>
                window.addEventListener("finish-upload", () => resolve(), {
                  once: true,
                }),
              );
              callbacks.get(1)({
                index: 3,
                message: {
                  event: "download",
                  data: { ...data, upload_mbps: "731.2" },
                },
              });
              while (!aborted) await new Promise((r) => setTimeout(r, 20));
            }
            if (label === "Hold for cancellation") {
              while (!aborted) await new Promise((r) => setTimeout(r, 20));
            } else await new Promise((r) => setTimeout(r, 350));
            if (aborted) throw "Cancelled";
            const saved = {
              ...data,
              id: String(rows.length + 1),
              status: "PASS",
              reason: full
                ? "Clean link, no loss and both transfers met the target."
                : "Clean link and all gateway replies received.",
              time: "2026-03-01T09:42:13Z",
              trace: Array.from(
                { length: 50 },
                (_, i) =>
                  [
                    0.62, 0.69, 0.54, 0.68, 0.75, 0.58, 0.61, 0.79, 0.63, 1.12,
                    0.83, 0.57, 0.59, 0.66, 0.61,
                  ][i % 15],
              ).join(","),
              upload_min_mbps: full ? String(target * 0.8) : "",
              download_min_mbps: full ? String(target * 0.8) : "",
              upload_mbps: full ? "936.0" : "",
              download_mbps: full ? "948.0" : "",
              avg_ms: "0.68",
              jitter_ms: "0.14",
              max_ms: "1.12",
              received: "50",
              sent: "50",
              rx_errors: "0",
              tx_errors: "0",
            };
            save(saved);
            return saved;
          }
          throw "Unexpected command " + cmd;
        },
      },
    });
  });
  await page.goto("/");
});
for (const [width, height] of [
  [1160, 800],
  [840, 660],
]) {
  test("Full and Quick history " + width, async ({ page }, info) => {
    await page.setViewportSize({ width, height });
    const run = page.getByRole("button", { name: "Run simulation" });
    await run.click();
    await expect(page.locator(".badge")).toHaveText("PASS");
    await expect(page.locator(".up strong")).toHaveText("936.0");
    await expect(page.locator(".minimumTick")).toHaveCount(2);
    await expect(run).toBeInViewport({ ratio: 1 });
    await page.screenshot({
      path: info.outputPath("full.png"),
      fullPage: true,
    });
    await expect(page.locator("body")).toHaveJSProperty("scrollWidth", width);
    await page.getByRole("button", { name: "Quick" }).click();
    await page
      .getByRole("textbox", { name: "Cable label", exact: true })
      .fill("Panel B");
    await run.click();
    await expect(page.locator(".rows button")).toHaveCount(2);
    await expect(page.locator(".up strong")).toHaveText("—");
    await expect(page.locator(".minimumTick")).toHaveCount(0);
    await page.getByLabel("Search history").fill("Desk");
    await page.locator(".rows button").click();
    await expect(page.locator("h1")).toHaveText("Desk 01");
  });
}
test("cancel and adapter change", async ({ page }) => {
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Hold for cancellation");
  await page.getByText("Run simulation").click();
  await page.getByText("Cancel test").click();
  await expect(page.getByText(/No result saved/)).toBeVisible();
  await expect(page.locator(".rows button")).toHaveCount(0);
  await page.getByLabel("Ethernet adapter").selectOption("en7");
  await expect(page.getByText("Run test", { exact: true })).toBeDisabled();
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Test");
  await page.getByLabel("iPerf3 server").fill("10.42.0.2");
  await expect(page.getByText("Run test", { exact: true })).toBeEnabled();
});

test("keyboard access and automated accessibility checks", async ({ page }) => {
  const run = page.getByRole("button", { name: "Run simulation" });
  await run.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator(".badge")).toHaveText("PASS");
  const report = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
    .analyze();
  expect(
    report.violations.map((v) => [v.id, v.nodes.map((n) => n.target)]),
  ).toEqual([]);
});

test("repeated runs keep history accessible without a session goal", async ({
  page,
}) => {
  for (let i = 1; i <= 6; i++) {
    await page
      .getByRole("textbox", { name: "Cable label", exact: true })
      .fill("Desk " + i);
    await page.getByRole("button", { name: "Run simulation" }).click();
    await expect(page.locator(".rows button")).toHaveCount(i);
  }
  await expect(page.locator("header button")).toHaveCount(0);
  await expect(page.locator(".rows button").first()).toBeInViewport();
  expect(
    await page.evaluate(() => document.documentElement.scrollHeight),
  ).toBeLessThanOrEqual(page.viewportSize()!.height);
  await page.locator(".rows button").last().click();
  await expect(page.locator("h1")).toHaveText("Desk 1");
});
test("ping progress and reduced motion", async ({ page }, info) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Hold for cancellation");
  await page.getByText("Run simulation").click();
  const step = page.locator("[aria-current=step]");
  await expect(step).toContainText("Ping3/50");
  expect(
    await step.evaluate((el) => getComputedStyle(el, "::after").animationName),
  ).toBe("none");
  await page.screenshot({ path: info.outputPath("running.png") });
  await page.getByText("Cancel test").click();
  await expect(page.locator(".testPath")).toHaveCount(0);
});

test("reopening history keeps saved source separate from the current adapter", async ({
  page,
}) => {
  const adapter = page.getByLabel("Ethernet adapter");
  const label = page.getByRole("textbox", { name: "Cable label", exact: true });
  const rows = page.locator(".rows button");
  const source = page.locator(".summary .eyebrow");
  await page.getByRole("button", { name: "Quick" }).click();
  await page.getByText("Run simulation").click();
  await expect(rows).toHaveCount(1);

  await adapter.selectOption("en7");
  await page.getByRole("button", { name: "Full", exact: true }).click();
  await label.fill("Rack 7");
  await page.getByLabel("iPerf3 server").fill("10.42.0.2");
  await page.getByText("Run test", { exact: true }).click();
  await expect(rows).toHaveCount(2);

  await page.reload();
  await expect(adapter).toHaveValue("demo");
  await expect(page.locator(".source")).toContainText("Simulation");
  await expect(source).toContainText(/Saved test.*Full/);
  await expect(page.locator("h1")).toHaveText("Rack 7");
  await expect(rows.first()).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".up strong")).toHaveText("936.0");

  const search = page.getByLabel("Search history");
  for (const query of ["RACK", "10.42.0.2", "test ADAPTER", "fulL"]) {
    await search.fill(query);
    await expect(rows).toHaveCount(1);
    await expect(rows).toContainText("Rack 7");
  }
  await search.fill("missing");
  await expect(page.getByText("No matching tests")).toBeVisible();
  await expect(page.locator("h1")).toHaveText("Rack 7");
  await search.fill("QUICK");
  await rows.click();
  await expect(source).toContainText(/Saved simulation.*Quick/);
  await expect(page.locator(".up strong")).toHaveText("—");
  await search.clear();
  await expect(rows.first()).toHaveAttribute("aria-pressed", "false");
  await expect(rows.last()).toHaveAttribute("aria-pressed", "true");
  await adapter.selectOption("en7");
});

test("CSV actions recover from failure and handle a legacy row without measurements", async ({
  page,
}) => {
  const rows = page.locator(".rows button");
  const load = page.getByRole("button", { name: "Import CSV" });
  const save = page.getByRole("button", { name: "Export CSV" });
  await expect(
    page.getByText("Completed tests will appear here."),
  ).toBeVisible();
  await expect(save).toBeDisabled();
  await failNext(page, "csv_file", "Choose a .csv file.");
  await load.click();
  await expect(page.getByRole("main").getByRole("status")).toContainText(
    "Choose a .csv file.",
  );
  await expect(rows).toHaveCount(0);
  await expect(save).toBeDisabled();
  await page.getByRole("button", { name: "Dismiss" }).click();
  await expect(page.getByRole("main").getByRole("status")).toHaveCount(0);

  await load.click();
  await expect(page.getByRole("main").getByRole("status")).toContainText(
    "Imported 1 runs.",
  );
  await expect(rows).toHaveCount(1);
  await page.getByLabel("Search history").fill("check");
  await rows.click();
  await expect(page.locator("h1")).toHaveText("Archive A");
  await expect(page.locator(".summary .eyebrow")).toContainText("Legacy");
  await expect(page.locator(".badge")).toHaveText("CHECK");
  await expect(page.locator(".up strong")).toHaveText("—");
  await save.click();
  await expect(page.getByRole("main").getByRole("status")).toContainText(
    "History exported.",
  );
  await expect(rows).toHaveCount(1);
});

test("adapter discovery failure blocks a mock live run until refresh succeeds", async ({
  page,
}) => {
  const adapter = page.getByLabel("Ethernet adapter");
  const refresh = page.getByRole("button", { name: "Refresh adapters" });
  const run = page.getByText("Run test", { exact: true });
  await adapter.selectOption("en7");
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("A");
  await page.getByRole("button", { name: "Quick" }).click();
  await expect(run).toBeEnabled();
  await failNext(page, "probe", "Cannot read interfaces");
  await refresh.click();
  await expect(page.getByText("Cannot read interfaces")).toBeVisible();
  await expect(page.locator(".source")).toContainText("Adapter unavailable");
  await expect(run).toBeDisabled();
  await refresh.click();
  await expect(page.getByText("Cannot read interfaces")).toHaveCount(0);
  await expect(adapter).toHaveValue("en7");
  await expect(run).toBeEnabled();
  await run.click();
  await expect(page.locator(".rows button")).toHaveCount(1);
});

test("start failure clears stale measurements and retry preserves history", async ({
  page,
}) => {
  const run = page.getByText("Run simulation");
  const rows = page.locator(".rows button");
  await run.click();
  await expect(rows).toHaveCount(1);
  await expect(page.locator(".up strong")).toHaveText("936.0");
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("New run");
  await failNext(page, "start", "Could not start test");
  await run.click();
  await expect(page.getByRole("main").getByRole("status")).toContainText(
    "Could not start test",
  );
  await expect(page.locator(".badge")).toHaveText("Ready");
  await expect(page.locator(".up strong")).toHaveText("—");
  await expect(rows).toHaveCount(1);
  await expect(rows).toHaveAttribute("aria-pressed", "false");
  await run.click();
  await expect(rows).toHaveCount(2);
  await expect(page.getByRole("main").getByRole("status")).toHaveCount(0);
});

test("history refresh failure retains the saved result and reload recovers it", async ({
  page,
}) => {
  await expect(page.getByRole("option", { name: /Test adapter/ })).toHaveCount(
    1,
  );
  await failNext(page, "history", "History unavailable");
  await page.getByText("Run simulation").click();
  await expect(page.getByRole("main").getByRole("status")).toContainText(
    "History unavailable",
  );
  await expect(page.locator(".badge")).toHaveText("PASS");
  await expect(page.locator(".rows button")).toHaveCount(0);
  await page.reload();
  await expect(page.locator(".rows button")).toHaveCount(1);
  await expect(page.locator(".badge")).toHaveText("PASS");
  await expect(page.getByRole("main").getByRole("status")).toHaveCount(0);
});

test("busy controls protect a long saved label through cancellation", async ({
  page,
}) => {
  await page.setViewportSize({ width: 840, height: 660 });
  const label = page.getByRole("textbox", { name: "Cable label", exact: true });
  const name = "X".repeat(120);
  const row = page.locator(".rows button");
  await label.fill(name);
  await page.getByText("Run simulation").click();
  await expect(row).toContainText(name);
  await expect(page.locator("h1")).toHaveAttribute("title", name);
  await expect(page.locator("body")).toHaveJSProperty("scrollWidth", 840);
  await label.fill("Hold for cancellation");
  await page.getByText("Run simulation").click();
  const controls = [
    label,
    row,
    page.getByRole("button", { name: "Import CSV" }),
    page.getByRole("button", { name: "Export CSV" }),
    page.getByLabel("Ethernet adapter"),
  ];
  for (const control of controls) await expect(control).toBeDisabled();
  await page.getByText("Cancel test").click();
  await expect(page.getByText(/No result saved/)).toBeVisible();
  for (const control of controls) await expect(control).toBeEnabled();
  await expect(row).toHaveCount(1);
  await row.click();
  await expect(page.locator("h1")).toHaveText(name);
});

test("numbered labels advance without overwriting prior runs and remain searchable after reload", async ({
  page,
}) => {
  await page.setViewportSize({ width: 840, height: 660 });
  const label = page.getByRole("textbox", { name: "Cable label", exact: true });
  const run = page.getByRole("button", { name: "Run simulation" });
  await label.fill("Studio 07");
  await run.click();
  await expect(page.locator(".rows button")).toHaveCount(1);
  await page.getByRole("button", { name: "Next 08 · Studio 08" }).click();
  await expect(label).toHaveValue("Studio 08");
  await expect(page.locator("h1")).toHaveText("Studio 07");
  await run.click();
  await expect(page.locator(".rows button")).toHaveCount(2);
  await page.reload();
  await page.getByLabel("Search history").fill("studio 07");
  await page.locator(".rows button").click();
  await expect(page.locator("h1")).toHaveText("Studio 07");
});

test("TCP sender counts distinguish zero from missing and never leak into Quick", async ({
  page,
}) => {
  await page.evaluate(() => {
    const row = {
      id: "1",
      device: "en7",
      mode: "Full",
      status: "PASS",
      cable: "Studio",
      time: "2026-03-01T09:42:13Z",
      upload_retransmits: "0",
    };
    sessionStorage.setItem(
      "runs",
      JSON.stringify([
        row,
        { ...row, id: "2", cable: "Quick cable", mode: "Quick" },
      ]),
    );
  });
  await page.reload();
  const counts = page.locator(".tcpCounts");
  await expect(counts).toContainText("Upload 0");
  await expect(counts).toContainText("Download Unavailable");
  await page.locator(".rows button").last().click();
  await expect(counts).toHaveCount(0);
});

test("simulation controls and first result fit desktop window heights", async ({
  page,
}) => {
  const sizes = [
    [1160, 800],
    [1160, 778],
    [840, 660],
  ];
  const measure = async (phase: string) => {
    for (const [width, height] of sizes) {
      await page.setViewportSize({ width, height });
      const overflow = await page.evaluate(() =>
        [document.documentElement, document.querySelector("fieldset")!].map(
          (el) => [
            el.scrollWidth - el.clientWidth,
            el.scrollHeight - el.clientHeight,
          ],
        ),
      );
      expect
        .soft(
          overflow,
          phase + " " + width + "x" + height + " " + JSON.stringify(overflow),
        )
        .toEqual([
          [0, 0],
          [0, 0],
        ]);
    }
  };
  await page.getByText("Run simulation").click();
  await expect(page.locator(".badge")).toHaveText("PASS");
  await measure("saved");
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Hold for cancellation");
  await page.getByText("Run simulation").click();
  await expect(page.locator(".testPath")).toBeVisible();
  await measure("running");
  for (const step of await page.locator(".testPath li").all()) {
    expect(await step.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(
      true,
    );
  }
  await page.getByText("Cancel test").click();
});

test("speed help uses keyboard and pointer without submitting a test", async ({
  page,
}) => {
  await page.setViewportSize({ width: 840, height: 660 });
  const help = page.getByRole("button", { name: "Explain target link speed" });
  await help.focus();
  await expect(page.getByRole("tooltip")).toContainText(
    "not your internet speed",
  );
  await page.keyboard.press("Escape");
  await expect(page.getByRole("tooltip")).toHaveCount(0);
  await page.getByRole("button", { name: "Explain server port speed" }).hover();
  await expect(page.getByRole("tooltip")).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole("tooltip")).toContainText("iPerf3");
  await page.getByRole("heading", { name: "Test setup" }).hover();
  await expect(page.getByRole("tooltip")).toHaveCount(0);
  await expect(page.locator(".rows button")).toHaveCount(0);
});

test("speed mismatches warn without blocking valid tests, impossible scenarios are disabled", async ({
  page,
}) => {
  const target = page.getByLabel("Target link speed", { exact: true });
  const peer = page.getByLabel("Server port speed", { exact: true });
  const run = page.getByRole("button", { name: "Run simulation" });
  await peer.selectOption("10000");
  await expect(page.locator("form")).toContainText("800 Mbps");
  await expect(run).toBeEnabled();
  await peer.selectOption("100");
  await expect(page.locator("form")).toContainText(
    "100 Mbps server port cannot verify 1000 Mbps",
  );
  await expect(run).toBeEnabled();
  await target.selectOption("100");
  await expect(page.locator('option[value="downshift"]')).toBeDisabled();
  await page.getByRole("button", { name: "Quick", exact: true }).click();
  await expect(peer).toHaveCount(0);
  await expect(page.locator('option[value="slow"]')).toBeDisabled();
  await expect(page.locator('option[value="busy"]')).toBeDisabled();
});

test("elapsed time never advances a phase or invents a throughput reading", async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.clock.install();
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Hold upload");
  await page.getByRole("button", { name: "Run simulation" }).click();
  const current = page.locator("[aria-current=step]");
  await expect(current).toHaveText("Upload");
  await expect(page.locator(".up")).toContainText("Measuring");
  await page.clock.fastForward(15000);
  await expect(current).toHaveText("Upload");
  expect(
    await current.evaluate(
      (el) => getComputedStyle(el, "::after").animationName,
    ),
  ).toBe("none");
  await expect(page.locator(".up strong")).toHaveText("—");
  await expect(page.locator(".down strong")).toHaveText("—");
  await page.evaluate(() => window.dispatchEvent(new Event("finish-upload")));
  await expect(current).toHaveText("Download");
  await expect(page.locator(".up strong")).toHaveText("731.2");
  await expect(page.locator(".down strong")).toHaveText("—");
  await expect(page.locator(".down")).toContainText("Measuring");
  await page.getByText("Cancel test").click();
  await expect(page.locator(".up strong")).toHaveText("—");
});

test("late startup history never overwrites an active measurement", async ({
  page,
}) => {
  await page.evaluate(() => {
    sessionStorage.setItem(
      "runs",
      JSON.stringify([
        {
          id: "7",
          device: "demo",
          cable: "Old record",
          upload_mbps: "982.1",
          trace: "0.1,,0.4",
          status: "PASS",
        },
      ]),
    );
    sessionStorage.setItem("delayHistory", "1");
  });
  await page.reload();
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Hold for cancellation");
  await page.getByText("Run simulation").click();
  await expect(page.locator(".traceCount")).toHaveText("3 replies");
  await page.evaluate(() => window.dispatchEvent(new Event("release-history")));
  await expect(page.locator(".rows button")).toHaveCount(1);
  await expect(page.locator(".up strong")).toHaveText("—");
  await expect(page.locator(".traceCount")).toHaveText("3 replies");
  await expect(page.locator("h1")).toHaveText("Hold for cancellation");
  await page.getByText("Cancel test").click();
  await page.locator(".rows button").click();
  await expect(page.locator(".traceCount")).toHaveText("2 replies");
});

test("a keyboard launch keeps Cancel focused and restores Run after cancellation", async ({
  page,
}) => {
  await page.setViewportSize({ width: 840, height: 660 });
  const label = page.getByRole("textbox", { name: "Cable label", exact: true });
  await label.fill("Hold for cancellation");
  await label.press("Enter");
  const cancel = page.getByRole("button", { name: "Cancel test" });
  await expect(cancel).toBeFocused();
  await expect(cancel).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Space");
  await expect(
    page.getByRole("button", { name: "Run simulation" }),
  ).toBeFocused();
  await expect(page.locator(".rows button")).toHaveCount(0);
});

test("leaving saved results clears old measurements but retains setup and history", async ({
  page,
}) => {
  await page.setViewportSize({ width: 840, height: 660 });
  await page.getByRole("button", { name: "Run simulation" }).click();
  const history = page.getByRole("region", { name: "Test history" });
  const saved = history.getByRole("button", { name: /Desk 01/ });
  await expect(saved).toHaveAccessibleDescription(
    /Simulation, Full.*Upload 936.0 Mbps, Download 948.0 Mbps/,
  );
  await expect(saved).toHaveAttribute("aria-pressed", "true");
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Rack 8");
  await page.getByRole("button", { name: "Back to setup" }).press("Enter");
  await expect(page.locator("h1")).toBeFocused();
  await expect(page.locator("h1")).toHaveText("Rack 8");
  await expect(page.locator(".up strong")).toHaveText("—");
  await expect(page.locator(".traceCount")).toHaveCount(0);
  await expect(saved).toHaveAttribute("aria-pressed", "false");
  await saved.press("Enter");
  await expect(page.locator(".summary .eyebrow")).toContainText(
    "Saved simulation",
  );
  await expect(page.locator(".up strong")).toHaveText("936.0");
  await expect(
    page.getByRole("textbox", { name: "Cable label", exact: true }),
  ).toHaveValue("Rack 8");
});

test("a blank label needs no inventory setup and preserves the saved measurement", async ({
  page,
}) => {
  const label = page.getByLabel("Cable label", { exact: true });
  await label.fill("   ");
  await expect(page.getByText("Cable details")).toHaveCount(0);
  await page.getByRole("button", { name: "Run simulation" }).click();
  await expect(page.locator(".rows button")).toContainText("Unlabeled");
  await expect(page.locator(".badge")).toHaveText("PASS");
  await expect(label).toHaveValue("   ");
  await page.reload();
  await expect(page.locator("h1")).toHaveText("Unlabeled");
  await expect(page.locator(".up strong")).toHaveText("936.0");
});

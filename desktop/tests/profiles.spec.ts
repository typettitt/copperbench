import { expect, test, type Page } from "@playwright/test";

// Exercise the real profile store and inspect requests at the IPC boundary.
// A mock adapter is the only live-looking device in this browser context.
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    Object.assign(window, {
      __TAURI_INTERNALS__: {
        transformCallback: () => 1,
        unregisterCallback: () => {},
        invoke: async (cmd: string, args: { request: unknown }) => {
          if (cmd === "runtime_mode") return { simulation: true };
          if (cmd === "probe")
            return {
              ports: [{ dev: "en7", name: "Test adapter", speed: 2500 }],
              wifi: false,
              wired: true,
              route: "en7",
            };
          if (cmd === "history") return [];
          if (cmd === "start") {
            const requests = JSON.parse(
              sessionStorage.getItem("starts") ?? "[]",
            );
            requests.push(args.request);
            sessionStorage.setItem("starts", JSON.stringify(requests));
            return { status: "PASS" };
          }
          throw new Error("Unexpected command " + cmd);
        },
      },
    });
  });
  await page.goto("/");
  await chooseLive(page);
});

async function chooseLive(page: Page) {
  await page.getByLabel("Ethernet adapter").selectOption("en7");
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Desk A");
}

function button(page: Page, name: string) {
  return page.getByRole("button", { name, exact: true });
}

async function saveProfile(page: Page, name: string, address: string) {
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Profile name").fill(name);
  await dialog.getByLabel("Private IPv4 address").fill(address);
  await dialog
    .getByLabel("Profile link speed", { exact: true })
    .selectOption("2500");
  await button(page, "Save profile").click();
}

async function addProfile(page: Page) {
  await button(page, "Add profile").click();
  await saveProfile(page, "Workshop", "10.42.0.50");
  await expect(page.getByRole("dialog")).toBeHidden();
}

function starts(page: Page) {
  return page.evaluate(() =>
    JSON.parse(sessionStorage.getItem("starts") ?? "[]"),
  );
}

test("save, rename, reselect and explicitly delete a server across reloads", async ({
  page,
}) => {
  await page.setViewportSize({ width: 840, height: 660 });
  const profile = page.getByLabel("Server profile", { exact: true });
  const server = page.getByLabel("iPerf3 server");
  const link = page.getByLabel("Server port speed", { exact: true });
  await addProfile(page);
  await expect(server).toHaveValue("10.42.0.50");
  await expect(link).toHaveValue("2500");
  await button(page, "Edit profile").click();
  await saveProfile(page, "Rack A", "172.17.0.11");
  await expect(server).toHaveValue("172.17.0.11");
  await page.reload();
  await chooseLive(page);
  await expect(profile).toHaveValue("");
  await expect(profile.getByRole("option", { name: "Workshop" })).toHaveCount(
    0,
  );
  await profile.selectOption({ label: "Rack A" });
  await expect(server).toHaveValue("172.17.0.11");
  await expect(link).toHaveValue("2500");
  await button(page, "Run test").click();
  expect(await starts(page)).toEqual([
    expect.objectContaining({
      device: "en7",
      full: true,
      server: "172.17.0.11",
      peer: 2500,
    }),
  ]);
  await button(page, "Edit profile").click();
  await button(page, "Delete profile").click();
  await expect(button(page, "Confirm deletion")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(server).toHaveValue("172.17.0.11");
  await button(page, "Edit profile").click();
  await button(page, "Delete profile").click();
  await button(page, "Confirm deletion").click();
  await expect(server).toHaveValue("");
  await expect(link).toHaveValue("0");
  await expect(button(page, "Run test")).toBeDisabled();
  await page.reload();
  await chooseLive(page);
  await expect(profile.getByRole("option")).toHaveCount(1);
});

test("invalid addresses and duplicate names leave the saved endpoint intact", async ({
  page,
}) => {
  await addProfile(page);
  await button(page, "Add profile").click();
  const alert = page.getByRole("dialog").getByRole("alert");
  for (const address of [
    "8.8.8.8",
    "127.0.0.1",
    "172.32.0.1",
    "10.0.0.256",
    "10.0.0.1:5201",
  ]) {
    await saveProfile(page, "Remote", address);
    await expect(alert).toContainText(/private IPv4/i);
  }
  await saveProfile(page, "  workSHOP ", "10.42.0.51");
  await expect(alert).toContainText(/already exists/i);
  await page.keyboard.press("Escape");
  await expect(page.getByLabel("iPerf3 server")).toHaveValue("10.42.0.50");
  await expect(
    page.getByLabel("Server profile", { exact: true }).getByRole("option"),
  ).toHaveCount(2);
  expect(await starts(page)).toEqual([]);
});

test("a custom address clears the saved speed without overwriting the profile", async ({
  page,
}) => {
  const profile = page.getByLabel("Server profile", { exact: true });
  const server = page.getByLabel("iPerf3 server");
  await addProfile(page);
  await server.fill("192.169.0.2");
  await expect(button(page, "Run test")).toBeDisabled();
  await server.fill("192.168.0.2");
  await expect(profile).toHaveValue("");
  await expect(
    page.getByLabel("Server port speed", { exact: true }),
  ).toHaveValue("0");
  await button(page, "Run test").click();
  expect(await starts(page)).toEqual([
    expect.objectContaining({
      server: "192.168.0.2",
      peer: null,
      full: true,
      device: "en7",
    }),
  ]);
  await profile.selectOption({ label: "Workshop" });
  await expect(server).toHaveValue("10.42.0.50");
  await expect(
    page.getByLabel("Server port speed", { exact: true }),
  ).toHaveValue("2500");
});

test("Quick and simulated requests never include saved connection details", async ({
  page,
}) => {
  await addProfile(page);
  const profile = page.getByLabel("Server profile", { exact: true });
  await button(page, "Quick").click();
  await expect(profile).toBeHidden();
  await button(page, "Run test").click();
  await button(page, "Full").click();
  await profile.selectOption({ label: "Workshop" });
  await page.getByLabel("Ethernet adapter").selectOption("demo");
  await expect(profile).toBeHidden();
  await expect(button(page, "Add profile")).toBeHidden();
  await page
    .getByRole("textbox", { name: "Cable label", exact: true })
    .fill("Example");
  await button(page, "Run simulation").click();
  expect(await starts(page)).toEqual([
    expect.objectContaining({
      device: "en7",
      full: false,
      server: "",
      peer: null,
    }),
    expect.objectContaining({
      device: "demo",
      full: true,
      server: "",
      peer: null,
    }),
  ]);
});

test("damaged profile storage is preserved and custom entry stays available", async ({
  page,
}) => {
  const key = "copperbench.serverProfiles.v1";
  await page.evaluate((key) => localStorage.setItem(key, "{"), key);
  await page.reload();
  await chooseLive(page);
  await expect(page.getByRole("alert")).toContainText(
    "Saved profiles unavailable",
  );
  await expect(button(page, "Add profile")).toBeHidden();
  await page.getByLabel("iPerf3 server").fill("172.31.0.2");
  await expect(button(page, "Run test")).toBeEnabled();
  expect(await page.evaluate((key) => localStorage.getItem(key), key)).toBe(
    "{",
  );
});

test("storage failure leaves the existing profile unchanged after reload", async ({
  page,
}) => {
  await addProfile(page);
  await page.evaluate(() => {
    Storage.prototype.setItem = () => {
      throw new DOMException("Storage full", "QuotaExceededError");
    };
  });
  await button(page, "Edit profile").click();
  await saveProfile(page, "Unavailable", "172.16.0.2");
  await expect(page.getByRole("dialog").getByRole("alert")).toContainText(
    "Could not save",
  );
  await page.reload();
  await chooseLive(page);
  await page
    .getByLabel("Server profile", { exact: true })
    .selectOption({ label: "Workshop" });
  await expect(page.getByLabel("iPerf3 server")).toHaveValue("10.42.0.50");
});

(async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const wait = (condition) =>
    new Promise((resolve, reject) => {
      const observer = new MutationObserver(check);
      const timer = setTimeout(() => {
        observer.disconnect();
        reject(
          new Error(
            "Timeout waiting for " +
              condition +
              " on " +
              document.body.textContent,
          ),
        );
      }, 16000);
      function check() {
        if (condition()) {
          clearTimeout(timer);
          observer.disconnect();
          resolve();
        }
      }
      observer.observe(document.body, {
        subtree: true,
        attributes: true,
        childList: true,
        characterData: true,
      });
      check();
    });
  const run = () => document.querySelector(".primary");
  try {
    const mode = await invoke("runtime_mode");
    if (mode.simulation !== true || !mode.platform)
      throw new Error("Native smoke requires a debug runtime");
    await wait(() => run()?.textContent === "Run simulation");
    run().click();
    await wait(() => document.body.textContent.includes("Testing download"));
    run().click();
    await wait(() => document.body.textContent.includes("No result saved"));
    if ((await invoke("history")).length !== 0)
      throw new Error("Cancelled result persisted");
    run().click();
    await wait(
      () =>
        document.querySelector(".badge").textContent === "PASS" &&
        document.querySelector(".rows button"),
    );
    const [first] = await invoke("history");
    if (first.trace.split(",").length !== 50 || first.download_mbps !== "948.0")
      throw new Error("Full result mismatch");
    if (document.querySelectorAll(".minimumTick").length !== 2)
      throw new Error("Missing Full thresholds");
    document.querySelector(".pinRun").click();
    document.querySelector(".nextCable").click();
    await wait(() => document.querySelector(".comparison"));
    document.querySelector(".switch button").click();
    await wait(
      () =>
        document
          .querySelector(".switch button")
          .getAttribute("aria-pressed") === "true",
    );
    run().click();
    await wait(() => document.querySelectorAll(".rows button").length === 2);
    if (document.querySelector(".up strong").textContent !== "—")
      throw new Error("Stale speed");
    if (document.querySelector(".minimumTick"))
      throw new Error("Stale Quick thresholds");
    await wait(() =>
      document
        .querySelector(".comparison")
        ?.textContent.includes("same test mode"),
    );
    const [quick] = await invoke("history");
    if (quick.cable !== "Desk 02") throw new Error("Next cable label mismatch");
    document.querySelectorAll(".rows button")[1].click();
    await wait(
      () => document.querySelector(".up strong").textContent === "936.0",
    );
    await invoke("smoke_done", { error: "" });
  } catch (e) {
    await invoke("smoke_done", { error: String(e) });
  }
})();

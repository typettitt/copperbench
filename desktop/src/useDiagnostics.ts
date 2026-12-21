import { referenceOptions } from "./Reference";
import { sampleStore, stages } from "./Progress";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { invoke, Channel } from "@tauri-apps/api/core";
import type { Row } from "./Readings";
export type Inspection = {
  state: string;
  carrier: boolean | null;
  fullDuplex: boolean | null;
  rxPackets: string | null;
  txPackets: string | null;
  rxErrors: string | null;
  txErrors: string | null;
};
type Port = {
  dev: string;
  name: string;
  speed: number | null;
  active?: boolean;
  live?: boolean;
  inspection?: Inspection;
};
type RuntimeMode = {
  simulation: boolean;
  platform?: string;
  launchPeer?: { server: string; peer: number };
};
type Progress =
  | { event: "samples"; data: { values: number[] } }
  | { event: "link" | "ping" | "upload" | "download"; data: Row };
export const rates = [100, 1000, 2500, 5000, 10000];

const confirmDelay = 500;
const labelKey = (value: string) => value.trim().normalize().toLowerCase();

// A successful inventory without this adapter means it was detached.
// Indeterminate carrier and failed probes provide no swap evidence.
function carrier(port?: Port) {
  return port?.inspection
    ? (port.inspection.carrier ?? undefined)
    : (port?.active ?? !!port?.speed);
}

function useCableSwap(label: string) {
  const watch = useRef<{
    connected: boolean;
    candidate?: number;
    previous?: string;
  }>({ connected: false });
  const [recovering, setRecovering] = useState(false);
  const [previous, setPrevious] = useState("");
  function reset(port?: Port) {
    watch.current = { connected: !!carrier(port) };
    setRecovering(false);
    setPrevious("");
  }

  // Count actual probes, including unchanged snapshots. Re-renders, focus
  // events and fast manual refreshes alone cannot confirm a transition.
  const observe = useEffectEvent((active?: boolean) => {
    const state = watch.current;
    if (active === undefined || active === state.connected) {
      state.candidate = undefined;
      if (state.connected) state.previous = undefined;
      setRecovering(false);
      return;
    }
    if (active && state.previous === undefined) {
      // First connection after selecting an idle adapter is not a swap.
      state.connected = true;
      return;
    }
    const now = performance.now();
    if (state.candidate === undefined) {
      state.candidate = now;
      if (active) setRecovering(true);
      else state.previous = labelKey(label);
      return confirmDelay;
    }
    const remaining = confirmDelay - (now - state.candidate);
    if (remaining > 0) return Math.ceil(remaining);
    state.connected = active;
    state.candidate = undefined;
    if (active) {
      setPrevious(state.previous ?? "");
      state.previous = undefined;
      setRecovering(false);
    }
  });

  return {
    observe,
    reset,
    recovering,
    needsLabel: !!previous && previous === labelKey(label),
    reuse: () => setPrevious(""),
  };
}
export function useDiagnostics() {
  type Snapshot = {
    ports: Port[];
    wifi: boolean | null;
    wired: boolean | null;
    route: string | null;
  };
  const [network, setNetwork] = useState<(Snapshot & { peer: string }) | null>(
    null,
  );
  const [runtime, setRuntime] = useState<RuntimeMode | null>(null);
  const [modeError, setModeError] = useState(false);
  const simulation = runtime?.simulation === true;
  const ports = network?.ports.filter((p) => p.dev && p.dev !== "demo") ?? [];
  const inFlight = useRef(false);
  const [revision, recheck] = useState(0);
  const [device, selectDevice] = useState("");
  const demo = simulation && device === "demo";
  // Never lower an expectation simply because a replacement cable negotiated less.
  const [targets, setTargets] = useState<Record<string, number | undefined>>(
    {},
  );
  const [observed, setObserved] = useState<Record<string, number>>({});
  const [peer, setPeer] = useState(0);
  const [server, setServer] = useState("");
  const [label, setLabel] = useState("");
  const { observe, reset, recovering, needsLabel, reuse } = useCableSwap(label);
  function setDevice(next: string) {
    if (!runtime || (next === "demo" && !simulation)) return;
    reset(ports.find((p) => p.dev === next));
    selectDevice(next);
  }
  useEffect(() => {
    invoke<RuntimeMode>("runtime_mode")
      .then((mode) => {
        if (typeof mode?.simulation !== "boolean") {
          setModeError(true);
          return;
        }
        setRuntime(mode);
        if (mode.platform === "macos" && mode.launchPeer) {
          allowInitialSelection.current = false;
          show({});
          setServer(mode.launchPeer.server);
          setPeer(mode.launchPeer.peer);
          setFull(true);
        } else if (mode.simulation) {
          selectDevice("demo");
          setLabel("Desk 01");
        }
      })
      .catch(() => setModeError(true));
  }, []);
  // Only choose once. If a dock disappears, keep its selection until the
  // operator chooses another adapter rather than silently switching routes.
  useEffect(() => {
    if (!runtime || device || !network) return;
    const handoff = runtime.platform === "macos" && runtime.launchPeer;
    if (simulation && !handoff) return;
    if (handoff && network.peer !== server.trim()) return;
    const first =
      (handoff ? ports.find((p) => p.dev === network.route) : undefined) ??
      ports.find((p) => p.live === true && carrier(p) === true) ??
      ports.find((p) => carrier(p) === true) ??
      ports[0];
    if (first) setDevice(first.dev);
  }, [runtime, device, network, server]);
  const [scenario, setScenario] = useState("healthy");
  const [full, setFull] = useState(true);
  const [history, setHistory] = useState<Row[]>([]);
  const [referenceId, setReferenceId] = useState("");
  const [row, setRow] = useState<Row>({});
  const [trace] = useState(sampleStore);
  const [query, setQuery] = useState("");
  const [phase, setPhase] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [probing, setProbing] = useState(false);
  const [probeError, setProbeError] = useState("");
  const port = ports.find((p) => p.dev === device);
  const speed = port?.speed;
  const detected =
    !demo && carrier(port) === true && speed && rates.includes(speed)
      ? speed
      : 0;
  const suggested = Math.max(1000, observed[device] ?? 0, detected);
  const target = targets[device] ?? suggested;
  function setTarget(value: number | undefined) {
    setTargets((previous) => ({ ...previous, [device]: value }));
  }
  useEffect(() => {
    if (detected > (observed[device] ?? 1000)) {
      setObserved((previous) => ({ ...previous, [device]: detected }));
    }
  }, [detected, device, observed]);
  const canTest =
    demo ||
    (!!runtime &&
      !!device &&
      device !== "demo" &&
      (runtime.platform === undefined || runtime.platform === "macos"
        ? !port?.inspection
        : (runtime.platform === "linux" || runtime.platform === "windows") &&
          port?.live === true &&
          !!port.inspection));
  const referenceContext = {
    history,
    device,
    adapter: port?.name ?? "",
    target,
    server: server.trim(),
    peer,
  };
  const reference =
    referenceId && full && !demo && canTest
      ? referenceOptions(referenceContext).find((r) => r.id === referenceId)
      : undefined;
  useEffect(() => {
    if (referenceId && !reference) setReferenceId("");
  }, [referenceId, reference]);
  const routeTarget =
    !demo &&
    full &&
    (canTest ||
      (!device && runtime?.platform === "macos" && runtime.launchPeer))
      ? server.trim()
      : "";
  const routePending = !!routeTarget && network?.peer !== routeTarget;
  const linkDown = !demo && (recovering || !port || carrier(port) !== true);
  const wrongRoute =
    !linkDown && !!routeTarget && !routePending && network?.route !== device;
  const refresh = () => recheck((n) => n + 1);
  const lastManual = useRef(0);
  useEffect(() => {
    if (busy) return;
    let stopped = false,
      timer: number;
    const schedule = (delay: number) => {
      window.clearTimeout(timer);
      if (!stopped && !document.hidden) timer = window.setTimeout(check, delay);
    };
    async function check() {
      if (stopped || document.hidden) return;
      if (inFlight.current) {
        schedule(120);
        return;
      }
      const force = lastManual.current !== revision;
      let delay = 1750;
      lastManual.current = revision;
      inFlight.current = true;
      if (force) setProbing(true);
      try {
        const data = await invoke<Snapshot>("probe", {
          force,
          peer: routeTarget,
        });
        if (stopped) return;
        if (device && !demo) {
          delay =
            observe(carrier(data.ports.find((p) => p.dev === device))) ?? delay;
        }
        const next = { ...data, peer: routeTarget };
        setNetwork((prev) =>
          JSON.stringify(prev) === JSON.stringify(next) ? prev : next,
        );
        setProbeError("");
      } catch (error) {
        if (!stopped) {
          if (device && !demo) observe();
          setNetwork(null);
          setProbeError(String(error));
        }
      } finally {
        inFlight.current = false;
        if (force) setProbing(false);
        schedule(delay);
      }
    }
    const resume = () => schedule(0);
    schedule(routeTarget && lastManual.current === revision ? 180 : 0);
    document.addEventListener("visibilitychange", resume);
    window.addEventListener("focus", resume);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", resume);
      window.removeEventListener("focus", resume);
    };
  }, [busy, routeTarget, revision, device]);
  const allowInitialSelection = useRef(true);
  const historyRevision = useRef(0);
  async function load(initial = false) {
    const revision = ++historyRevision.current;
    const rows = await invoke<Row[]>("history");
    if (revision !== historyRevision.current) return;
    setHistory(rows);
    if (initial && allowInitialSelection.current && rows.length) show(rows[0]);
  }
  function show(item: Row) {
    setRow(item);
    trace.publish(
      item.trace
        ? item.trace
            .split(",")
            .slice(0, 3000)
            .filter((value) => value.trim() !== "")
            .map(Number)
            .filter((n) => Number.isFinite(n) && n >= 0)
        : [],
    );
  }
  useEffect(() => {
    load(true).catch((e) => setNotice(String(e)));
  }, []);
  async function run() {
    if (
      !canTest ||
      busy ||
      needsLabel ||
      linkDown ||
      wrongRoute ||
      routePending
    )
      return;
    setNotice("");
    setQuery("");
    allowInitialSelection.current = false;
    setBusy(true);
    const runLabel = label.trim() || "Unlabeled";
    setRow({ cable: runLabel });
    trace.publish([]);
    setPhase(stages.link);
    let active = true;
    const events = new Channel<Progress>((e) => {
      if (!active) return;
      if (e.event === "samples") trace.publish(e.data.values);
      else {
        setPhase(stages[e.event]);
        setRow((prev) => ({ ...prev, ...e.data }));
      }
    });
    try {
      const result = await invoke<Row>("start", {
        request: {
          device,
          full,
          server: full && !demo ? server.trim() : "",
          target,
          peer: full && peer ? peer : null,
          label: runLabel,
          ...(reference ? { referenceId: reference.id } : {}),
          scenario: demo ? scenario : "healthy",
        },
        events,
      });
      active = false;
      reuse();
      show(result);
      await load().catch((e) => setNotice(String(e)));
    } catch (e) {
      show({});
      setNotice(
        String(e) === "Cancelled"
          ? "Test cancelled. No result saved."
          : String(e),
      );
    } finally {
      active = false;
      setBusy(false);
    }
  }
  async function file(importing: boolean) {
    try {
      const message = await invoke<string>("csv_file", { importing });
      setNotice(message);
      if (importing && message) await load();
    } catch (e) {
      setNotice(String(e));
    }
  }
  return {
    runtime,
    modeError,
    canTest,
    needsLabel,
    reuse,
    recovering,
    reference,
    referenceContext,
    setReferenceId,
    device,
    setDevice,
    demo,
    target,
    suggested,
    automatic: targets[device] === undefined,
    setTarget,
    peer,
    setPeer,
    server,
    setServer,
    label,
    setLabel,
    scenario,
    setScenario,
    full,
    setFull,
    history,
    row,
    trace,
    query,
    setQuery,
    phase,
    busy,
    notice,
    setNotice,
    network,
    linkDown,
    wrongRoute,
    routePending,
    probing,
    probeError,
    port,
    ports,
    refresh,
    show,
    run,
    file,
    cancel: () => invoke("cancel").catch((e) => setNotice(String(e))),
  };
}

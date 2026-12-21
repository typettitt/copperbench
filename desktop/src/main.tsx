import { FieldHelp } from "./FieldHelp";
import { Reference } from "./Reference";
import { NextCable } from "./NextCable";
import { useRef, useState } from "react";
import { privateIPv4, ServerLink, ServerProfiles } from "./ServerProfiles";
import { HistoryPanel, date } from "./HistoryPanel";
import { isSimulation, TestPath } from "./Progress";
import { useDiagnostics, rates, type Inspection } from "./useDiagnostics";
import { createRoot } from "react-dom/client";

import {
  EthernetPort,
  Play,
  Square,
  RefreshCw,
  Wifi,
  Unplug,
  Cable,
} from "lucide-react";
import Readings from "./Readings";
import "@fontsource-variable/inter/index.css";
import "./style.css";
import "./swap.css";

function AdapterDetails({
  info,
  speed,
}: {
  info: Inspection;
  speed: number | null;
}) {
  const duplex =
    info.fullDuplex === null ? "Unknown" : info.fullDuplex ? "Full" : "Half";
  const count = (n: string | null) =>
    n === null ? "Unavailable" : BigInt(n).toLocaleString();
  return (
    <section className="linkDetails" aria-label="Current Ethernet link">
      <h2>
        <span role="status" aria-atomic="true">
          {info.carrier === false
            ? "No carrier"
            : info.carrier === null
              ? "Carrier unknown"
              : "Carrier detected"}
        </span>
      </h2>
      <dl>
        <dt>State</dt>
        <dd>{info.state}</dd>
        <dt>Link speed</dt>
        <dd>{speed ? speed + " Mbps" : "Unknown"}</dd>
        <dt>Duplex</dt>
        <dd>{duplex}</dd>
      </dl>
      <h3>Interface totals</h3>
      <dl>
        <dt>Received</dt>
        <dd>{count(info.rxPackets)}</dd>
        <dt>Sent</dt>
        <dd>{count(info.txPackets)}</dd>
        <dt>RX errors</dt>
        <dd>{count(info.rxErrors)}</dd>
        <dt>TX errors</dt>
        <dd>{count(info.txErrors)}</dd>
      </dl>
      <p>
        Packet and error counts are cumulative. They can include traffic from
        other cables.
      </p>
    </section>
  );
}

function connection(active: boolean | null | undefined) {
  return active == null ? "Unknown" : active ? "Connected" : "Disconnected";
}

function App() {
  const {
    runtime,
    modeError,
    canTest,
    needsLabel,
    recovering,
    reuse,
    reference,
    referenceContext,
    setReferenceId,
    device,
    setDevice,
    demo,
    target,
    suggested,
    automatic,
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
    cancel,
  } = useDiagnostics();
  const [profile, setProfile] = useState("");
  const primary = useRef<HTMLButtonElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const selected = !!row.id;
  const inspection = canTest ? undefined : port?.inspection;
  const simulation = runtime?.simulation === true;
  const readOnly = !canTest;
  const windowsStatus = !simulation && runtime?.platform === "windows";
  const showPicker = !windowsStatus || !!ports.length || !!device;
  const refreshButton = (
    <button
      type="button"
      aria-label="Refresh adapters"
      title="Refresh adapters"
      disabled={probing}
      onClick={refresh}
    >
      <RefreshCw />
      {!showPicker && "Refresh adapters"}
    </button>
  );
  const standby = modeError
    ? "Runtime unavailable"
    : !runtime || (!network && !probeError)
      ? "Checking links…"
      : runtime.platform === "windows"
        ? "Windows link status"
        : device
          ? "Adapter unavailable"
          : "No supported adapter";
  const guidance = modeError
    ? "Could not verify this build’s capabilities. Restart CopperBench to retry."
    : !runtime || (!network && !probeError)
      ? "Looking for Ethernet adapters."
      : runtime.platform === "windows"
        ? "Windows shows connection status and saved results. Connect a supported Ethernet adapter to inspect it."
        : "Connect a supported Ethernet adapter. This view refreshes automatically.";
  const mismatch = wrongRoute && privateIPv4(server);
  const unavailable = canTest && !busy && (linkDown || mismatch);
  const wireless = network?.wifi && !network.wired;
  const linkText = probeError
    ? "Adapter unavailable"
    : !network
      ? "Checking links…"
      : demo || !device
        ? network.wired
          ? "Ethernet connected"
          : wireless
            ? "Wi-Fi connected"
            : network.wired === null
              ? "Link unknown"
              : "No Ethernet link"
        : !port
          ? "Adapter unavailable"
          : port.inspection?.carrier === null
            ? "Ethernet link unknown"
            : recovering
              ? "Checking Ethernet link…"
              : linkDown
                ? wireless
                  ? "Wi-Fi · No Ethernet link"
                  : "No Ethernet link"
                : mismatch
                  ? network.route
                    ? "Different route"
                    : "Route unverified"
                  : "Ethernet · " +
                    device +
                    (port.speed ? " · " + port.speed + " Mbps" : "");
  const advice =
    port?.inspection?.carrier === null
      ? "Waiting for the adapter to confirm its link."
      : recovering
        ? "Confirming the Ethernet connection…"
        : linkDown
          ? "Connect the selected Ethernet adapter to run a live test."
          : mismatch
            ? "Choose a server directly reachable through the selected adapter."
            : "";
  const speedWarning =
    !demo && port?.speed && port.speed < target
      ? `Connected at ${port.speed} Mbps, below the ${target} Mbps target. Check the cable and both ports.`
      : full && peer && peer < target
        ? `The ${peer} Mbps server port cannot verify ${target} Mbps. You can still test this link.`
        : "";
  const targetPicker = (
    <div>
      <FieldHelp label="Target link speed" htmlFor="target-speed">
        Choose what you expect from this Ethernet connection. Auto starts at
        1000 Mbps and remembers faster links on this adapter until you quit. It
        cannot detect the cable rating. This is not your internet speed.
      </FieldHelp>
      <select
        id="target-speed"
        value={!demo && automatic ? "auto" : target}
        onChange={(e) => {
          setTarget(e.target.value === "auto" ? undefined : +e.target.value);
          if (+e.target.value === 100 && scenario === "downshift")
            setScenario("healthy");
        }}
      >
        {!demo && <option value="auto">Auto · {suggested} Mbps</option>}
        {rates.map((n) => (
          <option key={n} value={n}>
            {n} Mbps
          </option>
        ))}
      </select>
    </div>
  );
  const invalid =
    readOnly ||
    unavailable ||
    needsLabel ||
    routePending ||
    (!demo && (!port || (full && !privateIPv4(server)))) ||
    (scenario === "downshift" && demo && target === 100);
  return (
    <div className="app">
      <header>
        <div className="brand">
          <EthernetPort />
          CopperBench
        </div>
        {busy && <TestPath phase={phase} full={full} store={trace} />}
        <div
          className="source"
          role="status"
          aria-label="Current connection"
          aria-atomic="true"
          data-signal={
            unavailable || probeError
              ? "blocked"
              : network?.wired
                ? "wired"
                : "idle"
          }
        >
          {wireless ? <Wifi /> : network?.wired ? <Cable /> : <Unplug />}
          <div>
            <strong>{linkText}</strong>
            <small>
              {demo
                ? "Simulation · no network traffic"
                : readOnly
                  ? "Read only"
                  : busy
                    ? "Live test"
                    : unavailable
                      ? "Live test unavailable"
                      : routePending
                        ? "Checking route…"
                        : "Live adapter"}
            </small>
          </div>
        </div>
      </header>
      <div className="layout">
        <form
          className={canTest && !demo && full ? "liveSetup" : undefined}
          onSubmit={(e) => {
            e.preventDefault();
            if (!busy && !invalid) {
              // Enter in an input disables that field. Keep cancellation in reach.
              primary.current?.focus();
              run();
            }
          }}
        >
          <div className="setupScroll">
            <fieldset disabled={busy}>
              <h2>{readOnly ? "Link inspection" : "Test setup"}</h2>
              {windowsStatus && readOnly && (
                <section
                  className="linkDetails"
                  aria-label="Network connections"
                >
                  <dl>
                    <dt>Ethernet</dt>
                    <dd>{connection(network?.wired)}</dd>
                    <dt>Wi-Fi</dt>
                    <dd>{connection(network?.wifi)}</dd>
                  </dl>
                  {!showPicker && refreshButton}
                </section>
              )}
              {showPicker && (
                <div>
                  <label htmlFor="adapter">Ethernet adapter</label>
                  <div className="adapter">
                    <select
                      id="adapter"
                      value={device}
                      disabled={!runtime || (!simulation && !ports.length)}
                      onChange={(e) => {
                        setDevice(e.target.value);
                        setProfile("");
                        setServer("");
                        setPeer(0);
                        setLabel("");
                      }}
                    >
                      {simulation && <option value="demo">Demo adapter</option>}
                      {ports.map((p) => (
                        <option key={p.dev} value={p.dev}>
                          {p.name} · {p.dev}
                        </option>
                      ))}
                      {!demo && !port && (
                        <option value={device}>
                          {device
                            ? device + " · Disconnected"
                            : "None available"}
                        </option>
                      )}
                    </select>
                    {refreshButton}
                  </div>
                </div>
              )}
              {probeError && <small>{probeError}</small>}
              {inspection && port ? (
                <>
                  {targetPicker}
                  <AdapterDetails info={inspection} speed={port.speed} />
                </>
              ) : canTest ? (
                <>
                  {port?.inspection && (
                    <details className="adapterInspection">
                      <summary>Link details</summary>
                      <AdapterDetails
                        info={port.inspection}
                        speed={port.speed}
                      />
                      {windowsStatus && (
                        <p>Wi-Fi · {connection(network?.wifi)}</p>
                      )}
                    </details>
                  )}
                  {demo && (
                    <label>
                      Simulation
                      <select
                        value={scenario}
                        onChange={(e) => setScenario(e.target.value)}
                      >
                        <option value="healthy">Healthy connection</option>
                        <option value="slow" disabled={!full}>
                          Slow download
                        </option>
                        <option value="loss">Packet loss</option>
                        <option value="downshift" disabled={target === 100}>
                          100 Mbps downshift
                        </option>
                        <option value="busy" disabled={!full}>
                          Server busy
                        </option>
                      </select>
                    </label>
                  )}
                  <div>
                    <label htmlFor="cable-label">Cable label</label>
                    <div className="cableLabelRow">
                      <input
                        id="cable-label"
                        aria-describedby={
                          needsLabel && !linkDown ? "swap-hint" : undefined
                        }
                        placeholder="Optional"
                        maxLength={120}
                        value={label}
                        onChange={(e) => setLabel(e.target.value)}
                      />
                      <NextCable label={label} onChoose={setLabel} />
                    </div>
                    {needsLabel && !linkDown && (
                      <div className="swapPrompt">
                        <span id="swap-hint" role="status">
                          Ethernet reconnected. Enter a new label or reuse this
                          one.
                        </span>
                        <button type="button" onClick={reuse}>
                          Reuse label
                        </button>
                      </div>
                    )}
                  </div>
                  {targetPicker}
                  <div>
                    <FieldHelp label="Test mode">
                      Quick checks the link, gateway replies and errors. Full
                      also measures upload and download using an iPerf3 server
                      on your local network.
                    </FieldHelp>
                    <div className="switch">
                      {["Quick", "Full"].map((name, i) => (
                        <button
                          type="button"
                          key={name}
                          aria-pressed={full === !!i}
                          onClick={() => {
                            setFull(!!i);
                            if (!i && ["slow", "busy"].includes(scenario))
                              setScenario("healthy");
                          }}
                        >
                          {name}
                        </button>
                      ))}
                    </div>
                  </div>
                  {full &&
                    (demo ? (
                      <ServerLink peer={peer} change={setPeer} />
                    ) : (
                      <ServerProfiles
                        current={{ name: profile, server, peer }}
                        choose={(value) => {
                          setProfile(value.name);
                          setServer(value.server);
                          setPeer(value.peer);
                        }}
                      />
                    ))}
                  {full && !demo && (
                    <Reference
                      {...referenceContext}
                      value={reference?.id ?? ""}
                      onChange={setReferenceId}
                    />
                  )}
                </>
              ) : null}
            </fieldset>
          </div>
          {readOnly ? (
            inspection &&
            inspection.carrier &&
            port?.speed &&
            port.speed < target ? (
              <small role="status" className="blockedHint">
                {speedWarning}
              </small>
            ) : (
              <small>
                {inspection
                  ? "This adapter supports inspection only."
                  : guidance}
              </small>
            )
          ) : (
            <>
              <small
                role="status"
                className={
                  unavailable || speedWarning ? "blockedHint" : undefined
                }
              >
                {unavailable
                  ? advice
                  : speedWarning ||
                    (full
                      ? reference
                        ? "Each direction must reach 80% of target and 90% of its reference rate."
                        : "Minimum transfer speed: " +
                          target * 0.8 +
                          " Mbps in each direction."
                      : "Checks link, gateway replies and Ethernet errors.")}
              </small>
              <button
                ref={primary}
                type={busy ? "button" : "submit"}
                className={busy ? "primary cancel" : "primary"}
                disabled={!busy && invalid}
                onClick={busy ? cancel : undefined}
                onKeyDown={(e) => {
                  if (e.repeat && e.key === "Enter") e.preventDefault();
                }}
              >
                {busy ? <Square /> : <Play fill="currentColor" />}
                {busy ? "Cancel test" : demo ? "Run simulation" : "Run test"}
              </button>
            </>
          )}
        </form>
        <main>
          {notice && (
            <div className="notice" role="status">
              {notice}
              <button onClick={() => setNotice("")}>Dismiss</button>
            </div>
          )}
          <div
            className="summary"
            aria-live="polite"
            aria-atomic="true"
            data-saved={selected}
          >
            <div>
              <small className="eyebrow">
                {selected
                  ? (isSimulation(row)
                      ? "Saved simulation"
                      : "Saved test" + (row.device ? " · " + row.device : "")) +
                    " · " +
                    date(row.time) +
                    " · " +
                    (row.mode || "Legacy") +
                    (row.target_mbps
                      ? " · Target " + row.target_mbps + " Mbps"
                      : "")
                  : busy
                    ? demo
                      ? "Simulation"
                      : "Live test"
                    : readOnly
                      ? "Current link"
                      : unavailable
                        ? "Waiting for Ethernet"
                        : needsLabel
                          ? "Confirm cable label"
                          : "Ready to test"}
              </small>
              {selected && row.reference_time && (
                <small className="savedDetails">
                  Reference · {date(row.reference_time)}
                </small>
              )}
              <h1 ref={heading} tabIndex={-1} title={row.cable}>
                {row.cable ||
                  (inspection
                    ? device
                    : readOnly
                      ? standby
                      : label.trim() || "New test")}
              </h1>
              <p>
                {busy
                  ? phase
                  : selected
                    ? row.reason
                    : demo
                      ? "Run a sample test to explore the dashboard."
                      : inspection
                        ? "Link details refresh automatically. No test traffic is sent."
                        : readOnly
                          ? linkText
                          : unavailable
                            ? linkText
                            : needsLabel
                              ? "Confirm the cable label before starting another test."
                              : "Start a test on the selected Ethernet adapter."}
              </p>
            </div>
            <div className="resultActions">
              <strong
                className="badge"
                data-state={busy ? undefined : row.status}
              >
                {busy
                  ? "Testing"
                  : row.status ||
                    (readOnly
                      ? "Read only"
                      : unavailable
                        ? "Waiting"
                        : "Ready")}
              </strong>
              {selected && (
                <button
                  type="button"
                  onClick={() => {
                    show({});
                    heading.current?.focus();
                  }}
                >
                  {readOnly ? "Current link" : "Back to setup"}
                </button>
              )}
            </div>
          </div>
          {(canTest || selected) && (
            <Readings
              {...{ row, trace, target, full }}
              phase={busy ? phase : undefined}
              hasReference={!!reference}
              unavailable={unavailable && !selected}
            />
          )}
          <HistoryPanel
            {...{ history, row, query, setQuery, busy, show, file }}
          />
          <div className="credit">
            CopperBench · © 2026 Tyler Pettitt · Apache-2.0
          </div>
        </main>
      </div>
    </div>
  );
}
createRoot(document.getElementById("root")!).render(<App />);

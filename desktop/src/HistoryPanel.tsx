import { RunReport } from "./RunReport";
import { useState } from "react";
import "./compare.css";
import { Pin, PinOff, History, FileDown, FileUp, Search } from "lucide-react";
import { isSimulation } from "./Progress";
import type { Row } from "./Readings";
export function date(s: string) {
  const d = new Date(s);
  return Number.isNaN(d.getTime())
    ? s
    : d.toLocaleString(undefined, {
        month: "short",
        day: "numeric",
        hour: "numeric",
        minute: "2-digit",
        second: "2-digit",
      });
}

function historyDescription(row: Row) {
  const source = isSimulation(row) ? "Simulation" : "Saved test";
  return [
    source,
    row.mode,
    row.mbps && `Link ${row.mbps} Mbps`,
    row.avg_ms && `Average latency ${row.avg_ms} ms`,
    row.upload_mbps && `Upload ${row.upload_mbps} Mbps`,
    row.download_mbps && `Download ${row.download_mbps} Mbps`,
  ]
    .filter(Boolean)
    .join(", ");
}

function reading(value: string | undefined) {
  if (!value || !/^\d+(?:\.\d+)?$/.test(value)) return null;
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

function mismatch(a: Row, b: Row) {
  if (a.id === b.id || !b.id) return "Choose another saved run to compare.";
  if (isSimulation(a) !== isSimulation(b))
    return "Simulations and live tests are separate.";
  if (
    !a.device ||
    a.device !== b.device ||
    !a.adapter ||
    a.adapter !== b.adapter
  )
    return "Choose a run with the same adapter.";
  if (!["Quick", "Full"].includes(a.mode) || a.mode !== b.mode)
    return "Choose a run with the same test mode.";
  for (const key of ["target_mbps", "mbps"]) {
    if (!reading(a[key]) || reading(a[key]) !== reading(b[key]))
      return "Expected and negotiated link speeds must match.";
  }
  if (!a.gateway || a.gateway !== b.gateway)
    return "Choose a run with the same known gateway.";
  if (
    a.mode === "Full" &&
    (!a.server ||
      a.server !== b.server ||
      (a.peer_mbps || "") !== (b.peer_mbps || ""))
  )
    return "Choose a run with the same server and port speed.";
  return "";
}

function delta(a: string, b: string, units: string) {
  const before = reading(a);
  const after = reading(b);
  if (before === null || after === null) return "Unavailable";
  const change = Number((after - before).toFixed(2));
  return `${change > 0 ? "+" : ""}${change} ${units}`;
}

function Comparison({ baseline, selected }: { baseline: Row; selected: Row }) {
  const reason = mismatch(baseline, selected);
  const metrics = [
    ["Avg latency", "avg_ms", "ms"],
    ...(baseline.mode === "Full"
      ? [
          ["Upload", "upload_mbps", "Mbps"],
          ["Download", "download_mbps", "Mbps"],
        ]
      : [
          ["Jitter", "jitter_ms", "ms"],
          ["Peak", "max_ms", "ms"],
        ]),
  ];
  return (
    <div className="comparison" role="status" aria-atomic="true">
      <div>
        <b>Baseline</b> {baseline.cable} · {date(baseline.time)}
      </div>
      {reason ? (
        <p>{reason}</p>
      ) : (
        <>
          <div>
            <b>Change from baseline</b> {selected.cable} · {date(selected.time)}
          </div>
          <dl>
            {metrics.map(([label, key, units]) => (
              <div key={key}>
                <dt>{label}</dt>
                <dd>{delta(baseline[key], selected[key], units)}</dd>
              </div>
            ))}
          </dl>
        </>
      )}
    </div>
  );
}

type Props = {
  history: Row[];
  row: Row;
  query: string;
  setQuery: (value: string) => void;
  busy: boolean;
  show: (row: Row) => void;
  file: (importing: boolean) => void;
};

export function HistoryPanel({
  history,
  row,
  query,
  setQuery,
  busy,
  show,
  file,
}: Props) {
  const [baseline, setBaseline] = useState<Row | null>(null);
  const pinLabel = baseline ? "Unpin baseline" : "Pin baseline";
  const filtered = history.filter((r) =>
    [r.cable, r.status, r.server, r.adapter, r.time, r.mode]
      .join(" ")
      .toLowerCase()
      .includes(query.toLowerCase()),
  );
  return (
    <section className="history" aria-label="Test history">
      <div className="toolbar">
        <h2>
          <History />
          History
        </h2>
        <button
          type="button"
          className="pinRun"
          disabled={busy || (!baseline && !row.id)}
          title={
            baseline
              ? "Stop comparing runs"
              : "Use the selected run as the baseline"
          }
          onClick={() => setBaseline(baseline ? null : row)}
        >
          {baseline ? <PinOff /> : <Pin />}
          {pinLabel}
        </button>
        <RunReport row={row} busy={busy} />
        <label className="search">
          <Search />
          <input
            aria-label="Search history"
            type="search"
            placeholder="Search tests"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </label>
        <button
          onClick={() => file(true)}
          disabled={busy}
          title="Import CSV"
          aria-label="Import CSV"
        >
          <FileUp />
        </button>
        <button
          onClick={() => file(false)}
          disabled={busy || !history.length}
          title="Export CSV"
          aria-label="Export CSV"
        >
          <FileDown />
        </button>
      </div>
      {baseline && <Comparison baseline={baseline} selected={row} />}
      <div className="columns headings">
        <span>Cable</span>
        <span>Link</span>
        <span>Avg ms</span>
        <span>↑ Mbps</span>
        <span>↓ Mbps</span>
        <span>Result</span>
      </div>
      <div className="rows">
        {filtered.map((r) => (
          <button
            key={r.id}
            className="columns"
            disabled={busy}
            aria-description={historyDescription(r)}
            aria-pressed={row.id === r.id}
            onClick={() => show(r)}
          >
            <span title={r.cable}>
              {r.cable}
              <small>
                {isSimulation(r) ? "Sim · " : ""}
                {date(r.time)}
              </small>
            </span>
            {["mbps", "avg_ms", "upload_mbps", "download_mbps"].map((k) => (
              <span key={k}>{r[k] || "—"}</span>
            ))}
            <strong data-state={r.status}>{r.status}</strong>
          </button>
        ))}
        {!filtered.length && (
          <p className="empty">
            {history.length
              ? "No matching tests"
              : "Completed tests will appear here."}
          </p>
        )}
      </div>
    </section>
  );
}

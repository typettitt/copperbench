import { stages, isSimulation, useSamples, type Samples } from "./Progress";
import "./readings.css";
import { ArrowDown, ArrowUp, Activity } from "lucide-react";

export type Row = Record<string, string>;
const point = (ratio: number, r: number) => {
  const angle = ((ratio * 244 - 212) * Math.PI) / 180;
  return [150 + Math.cos(angle) * r, 141 + Math.sin(angle) * r];
};
function Gauge({
  up,
  measuring,
  value,
  limit,
  minimum,
}: {
  up: boolean;
  measuring: boolean;
  value: string;
  limit: number;
  minimum?: number;
}) {
  const ratio = Math.min(1, Math.max(0, (Number(value) || 0) / limit));
  const direction = up ? "Upload" : "Download";
  const threshold = minimum ? minimum / limit : undefined;
  const arrow = up ? <ArrowUp /> : <ArrowDown />;
  const arc = (n: number) =>
    "M" +
    point(0, 110) +
    " A110 110 0 " +
    (n > 180 / 244 ? 1 : 0) +
    " 1 " +
    point(n, 110);
  return (
    <div
      className={up ? "gauge up" : "gauge down"}
      role="group"
      aria-label={direction}
    >
      <svg viewBox="0 0 300 214" aria-hidden="true">
        <path d={arc(1)} stroke="var(--edge)" strokeWidth="7" fill="none" />
        {ratio > 0 && (
          <path
            d={arc(ratio)}
            stroke="currentColor"
            strokeWidth="7"
            fill="none"
          />
        )}
        {Array.from({ length: 81 }, (_, i) => {
          const [x1, y1] = point(i / 80, 99),
            [x2, y2] = point(i / 80, i % 10 ? 93 : 85);
          return (
            <line
              key={i}
              {...{ x1, y1, x2, y2 }}
              stroke={i / 80 <= ratio && ratio > 0 ? "currentColor" : "#506178"}
              strokeWidth={i % 10 ? 1.2 : 2.5}
            />
          );
        })}
        {threshold !== undefined && (
          <g
            className="minimumTick"
            transform={`rotate(${threshold * 244 - 122} 150 141)`}
          >
            <path d="M150 22V42" stroke="var(--bg)" strokeWidth="6" />
            <path d="M150 22V42" stroke="var(--orange)" strokeWidth="3" />
            <path d="M144 16H156L150 24Z" fill="var(--orange)" />
          </g>
        )}
        {ratio > 0 && (
          <circle
            cx={point(ratio, 110)[0]}
            cy={point(ratio, 110)[1]}
            r="5"
            fill="white"
          />
        )}
        <text x="55" y="218" textAnchor="middle">
          0
        </text>
        <text x="244" y="218" textAnchor="middle">
          {limit}
        </text>
      </svg>
      <div>
        <b>
          {arrow}
          {direction}
        </b>
        <strong>{value || "—"}</strong>
        <small>{measuring ? "Measuring…" : "Mbps"}</small>
        {minimum !== undefined && (
          <span className="minimum">
            <span aria-hidden="true" />
            <span>
              <abbr title="Minimum">Min</abbr> {minimum} Mbps
            </span>
          </span>
        )}
      </div>
    </div>
  );
}

export default function Readings({
  row,
  target,
  trace,
  full = true,
  phase,
  hasReference,
  unavailable = false,
}: {
  row: Row;
  target: number;
  trace: Samples;
  full?: boolean;
  phase?: string;
  hasReference?: boolean;
  unavailable?: boolean;
}) {
  // Historical reference runs may have different floors in each direction.
  // Never infer a missing threshold from the current setup for a saved run.
  const preview =
    !row.id && !row.mode && full && !hasReference ? target * 0.8 : undefined;
  function floor(value: string) {
    if (row.mode === "Quick") return undefined;
    const n = Number(value);
    return Number.isFinite(n) && n > 0 ? n : preview;
  }
  const retransmits = (value: string) =>
    /^\d+$/.test(value) ? value : "Unavailable";
  const upload = floor(row.upload_min_mbps);
  const download = floor(row.download_min_mbps);
  const limit = Math.max(
    upload ?? 0,
    download ?? 0,
    Number(row.target_mbps) || target,
    Number(row.mbps) || 0,
    Number(row.upload_mbps) || 0,
    Number(row.download_mbps) || 0,
  );
  return (
    <section className={unavailable ? "instrument unavailable" : "instrument"}>
      <div className="gauges">
        <Gauge
          up
          measuring={phase === stages.upload}
          value={row.upload_mbps}
          minimum={upload}
          limit={limit}
        />
        <Gauge
          up={false}
          measuring={phase === stages.download}
          value={row.download_mbps}
          minimum={download}
          limit={limit}
        />
      </div>
      <div className="latency">
        <Trace store={trace} />
        {Object.entries({
          avg_ms: "Average",
          jitter_ms: "RTT std. dev.",
          max_ms: "Peak",
        }).map(([key, title]) => (
          <div key={key} className="metric">
            {title}
            <strong>
              {row[key] || "—"} <small>ms</small>
            </strong>
          </div>
        ))}
      </div>
      <footer>
        <span>
          Link <b>{row.mbps || "—"} Mbps</b>
        </span>
        <span>
          Replies{" "}
          <b>
            {row.received || "—"} / {row.sent || "—"}
          </b>
        </span>
        <span>
          RX errors <b>{row.rx_errors || "—"}</b>
        </span>
        <span>
          TX errors <b>{row.tx_errors || "—"}</b>
        </span>
      </footer>
      {row.id && row.mode === "Full" && !isSimulation(row) && (
        <div className="tcpCounts">
          <span>TCP retransmissions</span>
          <span>
            Upload <b>{retransmits(row.upload_retransmits)}</b>
          </span>
          <span>
            Download <b>{retransmits(row.download_retransmits)}</b>
          </span>
        </div>
      )}
    </section>
  );
}
// A cumulative reply series only steps up at 1, 2, 5, 10, 20 ... ms.
function scaleFor(peak: number) {
  if (peak <= 1) return 1;
  const power = 10 ** Math.floor(Math.log10(peak));
  return (
    power *
    (peak <= power ? 1 : peak <= 2 * power ? 2 : peak <= 5 * power ? 5 : 10)
  );
}

function Trace({ store }: { store: Samples }) {
  const trace = useSamples(store);
  const peak = Math.max(0, ...trace);
  const scale = scaleFor(peak);
  const last = trace.at(-1);
  // Keep all fifty positions stationary as batches arrive. Longer imported
  // traces keep their full extent. Missing replies have no invented timing.
  const slots = Math.max(49, trace.length - 1);
  const x = (i: number) => (100 * i) / slots;
  const y = (ms: number) => 100 * (1 - ms / scale);
  const points = trace.map((ms, i) => x(i) + "," + y(ms)).join(" ");
  const peakIndex = trace.indexOf(peak);
  const end = x(trace.length - 1);
  return (
    <div className="chart">
      <b>
        <Activity aria-hidden="true" /> Gateway latency
        {last !== undefined && (
          <>
            <span className="traceCount">
              {trace.length} {trace.length === 1 ? "reply" : "replies"}
            </span>
            <span className="last">{last.toFixed(2)} ms</span>
          </>
        )}
      </b>
      <div
        className="micrograph"
        role="img"
        aria-label={
          last !== undefined
            ? `${trace.length} gateway replies, latest ${last.toFixed(2)} milliseconds, peak ${peak.toFixed(2)} milliseconds at reply ${peakIndex + 1}. Scale zero to ${scale} milliseconds.`
            : "No latency samples"
        }
      >
        <span className="traceScale">
          {scale} ms<span>0</span>
        </span>
        <div className="tracePlot">
          {last !== undefined && (
            <>
              <svg
                viewBox="0 0 100 100"
                preserveAspectRatio="none"
                aria-hidden="true"
              >
                <defs>
                  <linearGradient
                    id="fade"
                    x1="0"
                    y1="0"
                    x2="0"
                    y2="1"
                    gradientUnits="objectBoundingBox"
                  >
                    <stop stopColor="currentColor" stopOpacity=".24" />
                    <stop
                      offset="1"
                      stopColor="currentColor"
                      stopOpacity=".015"
                    />
                  </linearGradient>
                </defs>
                <polygon
                  points={`0,100 ${points} ${end},100`}
                  fill="url(#fade)"
                />
                <polyline
                  points={points}
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.8"
                  strokeLinejoin="round"
                  vectorEffect="non-scaling-stroke"
                />
              </svg>
              <span
                className="traceLast"
                style={{ left: end + "%", top: y(last) + "%" }}
              />
              <span
                className="tracePeak"
                title={`Peak ${peak.toFixed(2)} ms · Reply ${peakIndex + 1}`}
                style={{ left: x(peakIndex) + "%", top: y(peak) + "%" }}
              />
            </>
          )}
        </div>
      </div>
    </div>
  );
}

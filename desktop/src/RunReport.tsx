import { Printer } from "lucide-react";
import { useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { isSimulation } from "./Progress";
import type { Row } from "./Readings";
import "./report.css";

// CSV fields are untrusted. Only show normalized values in a redacted report.
function measurement(value: string, unit = "") {
  return /^\d+(?:\.\d+)?$/.test(value) && Number.isFinite(Number(value))
    ? value + unit
    : "—";
}

function Fields({ items }: { items: Record<string, string> }) {
  return (
    <dl>
      {Object.entries(items).map(
        ([name, value]) =>
          value && (
            <div key={name}>
              <dt>{name}</dt>
              <dd>{value}</dd>
            </div>
          ),
      )}
    </dl>
  );
}

function verdict(row: Row) {
  return [
    "PASS",
    "REVIEW",
    "CHECK",
    "LIMITED",
    "INCONCLUSIVE",
    "FAIL",
  ].includes(row.status)
    ? row.status
    : "Unknown result";
}

function Report({ row, includeLabel }: { row: Row; includeLabel: boolean }) {
  const timestamp = new Date(row.time);
  const mode = ["Full", "Quick"].includes(row.mode) ? row.mode : "Unknown mode";
  const status = verdict(row);
  const simulated = isSimulation(row);
  const speed = (value: string) => measurement(value, " Mbps");
  return (
    <article>
      <div className="reportHeading">
        <h2>CopperBench · {mode}</h2>
        <strong data-state={status}>{status}</strong>
      </div>
      {simulated && (
        <strong className="reportStamp">
          Simulation · Synthetic measurements
        </strong>
      )}
      <p>
        {Number.isFinite(timestamp.getTime())
          ? timestamp.toUTCString()
          : "Time unavailable"}{" "}
        · {includeLabel ? "Cable label included" : "Cable label hidden"}
      </p>
      {includeLabel && (
        <p>
          Cable label · <strong>{row.cable}</strong>
        </p>
      )}
      <h3>Link conditions</h3>
      <Fields
        items={{
          Target: speed(row.target_mbps),
          Negotiated: speed(row.mbps),
          ...(mode === "Full"
            ? { "Server port speed": speed(row.peer_mbps) }
            : {}),
          "RX errors": measurement(row.rx_errors),
          "TX errors": measurement(row.tx_errors),
          "Replies / sent":
            measurement(row.received) + " / " + measurement(row.sent),
        }}
      />
      <h3>Gateway latency</h3>
      <Fields
        items={{
          Average: measurement(row.avg_ms, " ms"),
          "RTT std. dev.": measurement(row.jitter_ms, " ms"),
          Peak: measurement(row.max_ms, " ms"),
        }}
      />
      {mode === "Full" && (
        <>
          <h3>LAN throughput</h3>
          <Fields
            items={{
              Upload: speed(row.upload_mbps),
              Download: speed(row.download_mbps),
              "Upload retransmissions": measurement(row.upload_retransmits),
              "Download retransmissions": measurement(row.download_retransmits),
              "Reference run": row.reference_time ? "Used" : "—",
              "Upload minimum": speed(row.upload_min_mbps),
              "Download minimum": speed(row.download_min_mbps),
            }}
          />
        </>
      )}
      <p>
        — means unavailable. This LAN check reflects the entire local path,
        including the adapter and peer. It cannot certify cabling or measure
        internet speed.
      </p>
    </article>
  );
}

export function RunReport({ row, busy }: { row: Row; busy: boolean }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useId();
  const [open, setOpen] = useState(false);
  const [includedId, setIncludedId] = useState<string | null>(null);
  const includeLabel = !!row.id && !!row.cable && includedId === row.id;
  return (
    <>
      <button
        type="button"
        title="Print report"
        aria-label="Print report"
        disabled={busy || !row.id}
        onClick={() => {
          setIncludedId(null);
          setOpen(true);
          dialog.current?.showModal();
        }}
      >
        <Printer aria-hidden="true" />
      </button>
      {createPortal(
        <dialog
          className="runReport"
          ref={dialog}
          aria-labelledby={title}
          onClose={() => {
            setIncludedId(null);
            setOpen(false);
          }}
        >
          <div className="reportActions">
            <h2 id={title}>Print preview</h2>
            <button type="button" onClick={() => dialog.current?.close()}>
              Close
            </button>
            <button
              type="button"
              className="primary"
              disabled={busy || !row.id}
              onClick={() => window.print()}
            >
              Print
            </button>
            {row.cable && (
              <label>
                <input
                  type="checkbox"
                  checked={includeLabel}
                  onChange={(event) =>
                    setIncludedId(event.target.checked ? row.id : null)
                  }
                />
                Include cable label
              </label>
            )}
          </div>
          {open && <Report row={row} includeLabel={includeLabel} />}
        </dialog>,
        document.body,
      )}
    </>
  );
}

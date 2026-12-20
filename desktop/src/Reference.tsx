import { useId } from "react";
import { date } from "./HistoryPanel";
import type { Row } from "./Readings";
import { privateIPv4 } from "./ServerProfiles";

type Props = {
  history: Row[];
  device: string;
  adapter: string;
  target: number;
  server: string;
  peer: number;
  value: string;
  onChange: (id: string) => void;
};

function positiveRate(rate: string, ceiling: number) {
  const n = Number(rate);
  return Number.isFinite(n) && n > 0 && n <= ceiling;
}

export function referenceOptions({
  history,
  device,
  adapter,
  target,
  server,
  peer,
}: Omit<Props, "value" | "onChange">): Row[] {
  if (!device || device === "demo" || !adapter || !privateIPv4(server))
    return [];
  const address = server.trim();
  const link = peer ? String(peer) : "";
  return history.filter(
    (row) =>
      row.status === "PASS" &&
      row.mode === "Full" &&
      row.device === device &&
      row.adapter === adapter &&
      row.target_mbps === String(target) &&
      row.server === address &&
      (row.peer_mbps ?? "") === link &&
      !row.scenario &&
      /^[1-9]\d*$/.test(row.id) &&
      Number.isFinite(Date.parse(row.time)) &&
      Number.isFinite(Number(row.mbps)) &&
      Number(row.mbps) >= target &&
      positiveRate(
        row.upload_mbps,
        Math.min(Number(row.mbps), peer || Infinity),
      ) &&
      positiveRate(
        row.download_mbps,
        Math.min(Number(row.mbps), peer || Infinity),
      ),
  );
}

export function Reference(props: Props) {
  const id = useId();
  const options = referenceOptions(props);
  if (!options.length) return null;
  return (
    <div>
      <label htmlFor={id}>Reference run</label>
      <select
        id={id}
        aria-describedby={id + "-hint"}
        value={props.value}
        onChange={(event) => props.onChange(event.target.value)}
      >
        <option value="">No reference</option>
        {options.map((row) => (
          <option key={row.id} value={row.id}>
            {row.cable} · {date(row.time)} · ↑ {row.upload_mbps} ↓{" "}
            {row.download_mbps} Mbps
          </option>
        ))}
      </select>
      <small id={id + "-hint"}>
        Choose a trusted pass to require at least 90% of its speed in each
        direction.
      </small>
    </div>
  );
}

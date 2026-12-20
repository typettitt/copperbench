import { useSyncExternalStore } from "react";
import { Activity, ArrowDown, ArrowUp, Check, Cable } from "lucide-react";
export const stages = {
  link: "Checking Ethernet link",
  ping: "Measuring gateway latency",
  upload: "Testing upload",
  download: "Testing download",
};

import type { Row } from "./Readings";

// An external store keeps samples out of the form, SVG dials and history tree.
export function sampleStore() {
  let values: number[] = [];
  const listeners = new Set<() => void>();
  return {
    get: () => values,
    subscribe(fn: () => void) {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
    publish(next: number[]) {
      values = next;
      listeners.forEach((fn) => fn());
    },
  };
}
export type Samples = ReturnType<typeof sampleStore>;
export function useSamples(store: Samples) {
  return useSyncExternalStore(store.subscribe, store.get);
}

const steps = [
  { title: "Link", phase: stages.link, Icon: Cable },
  { title: "Ping", phase: stages.ping, Icon: Activity },
  { title: "Upload", phase: stages.upload, Icon: ArrowUp },
  { title: "Download", phase: stages.download, Icon: ArrowDown },
];
function Replies({ store }: { store: Samples }) {
  const values = useSamples(store);
  return <span className="replyCount">{values.length}/50</span>;
}
export function TestPath({
  phase,
  full,
  store,
}: {
  phase: string;
  full: boolean;
  store: Samples;
}) {
  const current = steps.findIndex((s) => s.phase === phase);
  return (
    <ol className="testPath" aria-label="Test progress">
      {steps.slice(0, full ? 4 : 2).map(({ title, Icon }, index) => (
        <li
          key={title}
          aria-current={index === current ? "step" : undefined}
          className={index < current ? "done" : ""}
        >
          <span>{index < current ? <Check /> : <Icon />}</span>
          {title}
          {index === 1 && current === 1 && <Replies store={store} />}
        </li>
      ))}
    </ol>
  );
}

export const isSimulation = (row: Row) =>
  row.device === "demo" || !!row.scenario;

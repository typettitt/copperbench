import "./nextCable.css";

type Props = { label: string; onChoose: (next: string) => void };

export function NextCable({ label, onChoose }: Props) {
  const suffix = label.match(/\d+$/)?.[0];
  if (!suffix) return null;

  // Printed cable IDs can exceed the precision of a JavaScript number.
  const number = (BigInt(suffix) + 1n).toString().padStart(suffix.length, "0");
  const next = label.slice(0, -suffix.length) + number;
  if (next.length > 120) return null;

  return (
    <button
      type="button"
      className="nextCable"
      title={next}
      aria-label={`Next ${number} · ${next}`}
      onClick={() => onChoose(next)}
    >
      Next <span>{number}</span>
    </button>
  );
}

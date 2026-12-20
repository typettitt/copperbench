import { CircleHelp } from "lucide-react";
import { useId, useRef, type ReactNode } from "react";

// The top layer keeps the explanation outside the scrolling setup form.
export function FieldHelp({
  label,
  htmlFor,
  children,
}: {
  label: string;
  htmlFor?: string;
  children: ReactNode;
}) {
  const id = useId();
  const supported = typeof HTMLElement.prototype.showPopover === "function";
  const tip = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  function show() {
    const node = tip.current;
    const anchor = button.current;
    if (!node || !anchor || !node.showPopover) return;
    const box = anchor.getBoundingClientRect();
    node.showPopover();
    node.style.left =
      Math.min(box.right, innerWidth - node.offsetWidth - 12) + "px";
    node.style.top =
      Math.max(
        12,
        Math.min(box.top - 8, innerHeight - node.offsetHeight - 12),
      ) + "px";
  }
  return (
    <div
      className="fieldTitle"
      onMouseLeave={() => {
        if (document.activeElement !== button.current)
          tip.current?.hidePopover?.();
      }}
    >
      {htmlFor ? (
        <label htmlFor={htmlFor}>{label}</label>
      ) : (
        <span>{label}</span>
      )}
      <button
        type="button"
        className="fieldHelp"
        title={supported ? undefined : String(children)}
        ref={button}
        aria-label={"Explain " + label.toLowerCase()}
        aria-describedby={id}
        onMouseEnter={show}
        onFocus={show}
        onClick={show}
        onBlur={() => tip.current?.hidePopover?.()}
      >
        <CircleHelp aria-hidden="true" />
      </button>
      <span
        hidden={!supported}
        id={id}
        ref={tip}
        role="tooltip"
        popover="auto"
        className="fieldTip"
      >
        {children}
      </span>
    </div>
  );
}

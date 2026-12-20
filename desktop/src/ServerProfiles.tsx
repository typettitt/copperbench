import { FieldHelp } from "./FieldHelp";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { rates } from "./useDiagnostics";

type Profile = { name: string; server: string; peer: number };
const key = "copperbench.serverProfiles.v1";
const canonical = (name: string) => name.trim().normalize().toLowerCase();

// Match the native request validator. The Ethernet route is checked separately.
export function privateIPv4(server: string) {
  const parts = server.trim().split(".");
  if (
    parts.length !== 4 ||
    parts.some((s) => !/^(0|[1-9]\d{0,2})$/.test(s) || Number(s) > 255)
  )
    return false;
  const [a, b] = parts.map(Number);
  return (
    a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168)
  );
}

function readProfiles(): Profile[] | null {
  try {
    const data = JSON.parse(localStorage.getItem(key) ?? "[]");
    const names = new Set(["custom"]);
    if (!Array.isArray(data)) return null;
    for (const profile of data) {
      const { name, server, peer } = profile;
      if (
        typeof name !== "string" ||
        !name.trim() ||
        name.length > 48 ||
        names.has(canonical(name)) ||
        typeof server !== "string" ||
        !privateIPv4(server) ||
        (peer !== 0 && !rates.includes(peer))
      )
        return null;
      names.add(canonical(name));
    }
    return data;
  } catch {
    return null;
  }
}

export function ServerLink({
  peer,
  change,
  label = "Server port speed",
}: {
  peer: number;
  change: (speed: number) => void;
  label?: string;
}) {
  const id = useId();
  return (
    <div className="speedField">
      <FieldHelp label={label} htmlFor={id}>
        Use the current Ethernet speed of the iPerf3 server, not its maximum
        rating. A 10 Gbps server can test a 1 Gbps link. A slower server limits
        the result. Leave unknown if unsure.
      </FieldHelp>
      <select id={id} value={peer} onChange={(e) => change(+e.target.value)}>
        <option value={0}>Unknown</option>
        {rates.map((n) => (
          <option key={n} value={n}>
            {n} Mbps
          </option>
        ))}
      </select>
    </div>
  );
}

export function ServerProfiles({
  current,
  choose,
}: {
  current: Profile;
  choose: (value: Profile) => void;
}) {
  const [profiles, setProfiles] = useState(readProfiles);
  const [editing, setEditing] = useState<Profile | null>(null);
  const selected = profiles?.find((p) => p.name === current.name);
  const custom = { name: "", server: "", peer: 0 };
  const picker = useRef<HTMLSelectElement>(null);
  const invalid = !!current.server.trim() && !privateIPv4(current.server);
  return (
    <>
      {profiles ? (
        <div>
          <label htmlFor="profile">Server profile</label>
          <div className="adapter profiles">
            <select
              ref={picker}
              id="profile"
              value={selected?.name ?? ""}
              onChange={(e) =>
                choose(
                  profiles.find((p) => p.name === e.target.value) ?? custom,
                )
              }
            >
              <option value="">Custom</option>
              {profiles.map(({ name }) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </select>
            {selected && (
              <button
                type="button"
                aria-label="Edit profile"
                title="Edit profile"
                onClick={() => setEditing(selected)}
              >
                <Pencil />
              </button>
            )}
            <button
              type="button"
              aria-label="Add profile"
              title="Add profile"
              onClick={() => setEditing(selected ? custom : current)}
            >
              <Plus />
            </button>
          </div>
        </div>
      ) : (
        <small role="alert">
          Saved profiles unavailable. Enter a custom address.
        </small>
      )}
      <label>
        iPerf3 server
        <input
          placeholder="Private IPv4 address"
          value={current.server}
          aria-invalid={invalid}
          aria-describedby={invalid ? "serverHint" : undefined}
          onChange={(e) => choose({ ...custom, server: e.target.value })}
        />
        {invalid && (
          <small id="serverHint">Enter a private IPv4 address.</small>
        )}
      </label>
      <ServerLink
        peer={current.peer}
        change={(peer) => choose({ ...current, name: "", peer })}
      />
      {editing &&
        profiles &&
        createPortal(
          <ProfileDialog
            initial={editing}
            profiles={profiles}
            close={() => setEditing(null)}
            apply={(list, next) => {
              setProfiles(list);
              choose(next ?? custom);
              picker.current?.focus();
            }}
          />,
          document.body,
        )}
    </>
  );
}

function ProfileDialog({
  initial,
  profiles,
  close,
  apply,
}: {
  initial: Profile;
  profiles: Profile[];
  close: () => void;
  apply: (list: Profile[], next?: Profile) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [name, setName] = useState(initial.name);
  const [server, setServer] = useState(initial.server);
  const [peer, setPeer] = useState(initial.peer);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    dialog.current?.showModal();
  }, []);
  useEffect(() => {
    if (deleting) cancelButton.current?.focus();
  }, [deleting]);
  function save() {
    const next = deleting
      ? undefined
      : { name: name.trim(), server: server.trim(), peer };
    if (next) {
      if (!next.name) return setError("Enter a profile name.");
      if (canonical(next.name) === "custom")
        return setError("Choose a name other than Custom.");
      if (
        profiles.some(
          (p) => p !== initial && canonical(p.name) === canonical(next.name),
        )
      )
        return setError("A profile with this name already exists.");
      if (!privateIPv4(server))
        return setError("Enter a private IPv4 address.");
    }
    const list = profiles.filter((p) => p !== initial);
    if (next) list.push(next);
    try {
      localStorage.setItem(key, JSON.stringify(list));
    } catch {
      return setError(
        "Could not save changes on this device. Your profiles are unchanged.",
      );
    }
    dialog.current?.close();
    apply(list, next);
  }

  return (
    <dialog ref={dialog} aria-labelledby="profileTitle" onClose={close}>
      <form
        className="profileEditor"
        onSubmit={(e) => {
          // Portal events bubble to the test form. Saving must never start a test.
          e.preventDefault();
          e.stopPropagation();
          save();
        }}
      >
        <h2 id="profileTitle">
          {deleting
            ? "Delete profile?"
            : initial.name
              ? "Edit profile"
              : "Add profile"}
        </h2>
        {deleting ? (
          <p>
            Remove <b>{initial.name}</b> from this device? Test history will
            stay intact.
          </p>
        ) : (
          <>
            <small>Profiles are stored on this device.</small>
            <label>
              Profile name
              <input
                maxLength={48}
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </label>
            <label>
              Private IPv4 address
              <input
                value={server}
                onChange={(e) => {
                  setServer(e.target.value);
                  setPeer(0);
                }}
              />
            </label>
            <ServerLink
              label="Profile link speed"
              peer={peer}
              change={setPeer}
            />
          </>
        )}
        {error && <small role="alert">{error}</small>}
        <div className="profileActions">
          {initial.name && !deleting && (
            <button
              type="button"
              title="Delete profile"
              aria-label="Delete profile"
              onClick={() => {
                setError("");
                setDeleting(true);
              }}
            >
              <Trash2 />
            </button>
          )}
          <button
            type="button"
            ref={cancelButton}
            onClick={() => dialog.current?.close()}
          >
            Cancel
          </button>
          <button className={deleting ? "cancel" : "saveProfile"} type="submit">
            {deleting ? "Confirm deletion" : "Save profile"}
          </button>
        </div>
      </form>
    </dialog>
  );
}

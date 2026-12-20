"""Interactive macOS Ethernet screening. Uses only local tools and the LAN gateway."""
import argparse
import csv
import datetime
import ipaddress
import json
import math
import os
import signal
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time

if __package__:
    from . import cable_speed
else:
    import cable_speed


def run(*args):
    try:
        p = subprocess.run(args, capture_output=True, text=True, timeout=5)
        return p.stdout if p.returncode == 0 else ""
    except (OSError, subprocess.TimeoutExpired):
        return ""


def adapters():
    ports = run("networksetup", "-listallhardwareports")
    for name, dev in re.findall(r"Hardware Port: (.+)\nDevice: (en\d+)", ports):
        media = run("networksetup", "-listvalidmedia", dev)
        if re.search(r"base-?t", media, re.I) and "Current: none" not in run("networksetup", "-getMedia", dev):
            yield dev, name


def link(dev):
    info = run("ifconfig", dev)
    if not info:
        return (0, None, "", 0)
    if "status: active" not in info:
        return None
    line = next((s for s in info.splitlines() if "media:" in s), "")
    match = re.search(r"(\d+(?:\.\d+)?)(G?)base-?T", line, re.I)
    rate = int(float(match[1]) * (1000 if match[2] else 1)) if match else 0
    addr = re.search(r"\binet ([\d.]+)", info)
    mtu = re.search(r"mtu (\d+)", info)
    duplex = True if "full-duplex" in line else False if "half-duplex" in line else None
    return rate, duplex, addr[1] if addr else "", int(mtu[1]) if mtu else 0


def counters(dev):
    for line in run("netstat", "-I", dev, "-bn").splitlines():
        cells = line.split()
        if len(cells) >= 10 and cells[0] == dev and cells[2].startswith("<Link"):
            try:
                return tuple(int(cells[i]) for i in (4, 5, 7, 8))
            except ValueError:
                return None
    return None


def gateway(dev):
    route = run("route", "-n", "get", "-ifscope", dev, "default")
    match = re.search(r"gateway: ([\d.]+)", route)
    if match and re.search(r"interface: " + dev + r"\b", route):
        return match[1]
    return ""


def reply_times(output):
    """Only complete latency fields, with one reading per ICMP sequence."""
    if isinstance(output, bytes):
        output = output.decode("ascii", errors="ignore")
    replies = {}
    for line in output.splitlines():
        match = re.search(r"\bicmp_seq=(\d+)\b.*?\btime=(\d+(?:\.\d+)?)\s+ms\b", line)
        if match and "DUP!" not in line:
            replies.setdefault(match[1], float(match[2]))
    return list(replies.values())


def check(dev, target, count, progress=lambda *args: None):
    """Return the result and the exact link state a Full transfer must retain."""
    row = dict(mbps="", gateway="", sent="", received="", avg_ms="", max_ms="",
               rx_errors="", tx_errors="")
    def finish(status, reason):
        return dict(row, status=status, reason=reason), state if status == "PASS" else None

    print("Waiting up to 25 seconds for Ethernet and DHCP...", flush=True)
    deadline = time.monotonic() + 25
    while True:
        state = link(dev)
        if state:
            rate, full, addr, mtu = state
            row["mbps"] = rate or ""
            if not rate:
                return finish("INCONCLUSIVE", "Cannot read negotiated speed")
            if rate < target:
                return finish("CHECK", f"Negotiated {rate} Mbps, expected at least {target} Mbps")
            if full is None:
                return finish("INCONCLUSIVE", "Cannot read link duplex")
            if not full:
                return finish("CHECK", "Full duplex required")
            if addr and not ipaddress.ip_address(addr).is_link_local:
                row["gateway"] = gateway(dev)
                if row["gateway"]:
                    break
        if time.monotonic() >= deadline:
            if not state:
                row["mbps"] = ""
                return finish("CHECK", "No Ethernet link. Check both ends and port")
            return finish("INCONCLUSIVE", "No usable IPv4 address or Ethernet gateway")
        time.sleep(0.5)

    if not cable_speed.direct_source(row["gateway"], run, dev, addr, scoped=True):
        return finish("INCONCLUSIVE", "Gateway must be on this private Ethernet subnet")
    if mtu < 576:
        return finish("INCONCLUSIVE", "Cannot determine usable MTU")
    size = min(1500, mtu) - 28
    print(f"{rate} Mbps full duplex | {dev} → {row['gateway']} | "
          f"{count} pings, {size} bytes each (~{count/5:g}s). Gently wiggle each plug.", flush=True)
    progress("ping", row)
    start = counters(dev)
    cmd = ["ping", "-n", "-b", dev, "-S", addr, "-D", "-s", str(size),
           "-i", "0.2", "-W", "1000", "-c", str(count), row["gateway"]]
    try:
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    except OSError as exc:
        return finish("INCONCLUSIVE", f"Cannot start ping — {exc}")
    deadline = time.monotonic() + count * .2 + 12
    try:
        while True:
            try:
                out, _ = proc.communicate(timeout=.5)
                break
            except subprocess.TimeoutExpired as e:
                if e.output:
                    progress("samples", dict(values=reply_times(e.output)))
                if link(dev) != state:
                    return finish("CHECK", "Ethernet link changed during ping")
                elif time.monotonic() > deadline:
                    return finish("INCONCLUSIVE", "Ping timed out")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.communicate()
    end = counters(dev)
    if link(dev) != state:
        return finish("CHECK", "Link or address changed during test")
    if gateway(dev) != row["gateway"]:
        return finish("INCONCLUSIVE", "Ethernet gateway changed or became unavailable")
    if "permission denied" in out.lower() or "operation not permitted" in out.lower():
        return finish("INCONCLUSIVE", "Check local network permissions")
    stats = re.search(r"(\d+) packets transmitted, (\d+) packets received", out)
    times = re.search(r"min/avg/max/stddev = [\d.]+/([\d.]+)/([\d.]+)/", out)
    samples = reply_times(out)
    progress("samples", dict(values=samples))
    if times:
        row["jitter_ms"] = out.split("stddev = ")[-1].split()[0].split("/")[-1]
        row.update(avg_ms=times[1], max_ms=times[2])
    if stats:
        row.update(sent=int(stats[1]), received=int(stats[2]))
    if start and end:
        rx, re_err, tx, te_err = (b-a for a,b in zip(start,end))
        if min(rx, re_err, tx, te_err) < 0:
            return finish("INCONCLUSIVE", "Adapter counters reset")
        row.update(rx_errors=re_err, tx_errors=te_err)
        if re_err or te_err:
            return finish("CHECK", "Interface errors increased")
    if not stats or row["sent"] != count or not row["received"]:
        return finish("INCONCLUSIVE", "Gateway did not respond or ping failed")
    if row["received"] != count:
        return finish("CHECK", "Packet loss. Repeat with a known-good cable")
    if not start or not end or min(rx, tx) < count:
        return finish("INCONCLUSIVE", "Could not verify Ethernet packet counters")
    return finish("PASS", "Stable link, all replies, no new reported errors")


HOME = Path.home()
LOG = HOME / "CopperBench.csv"


TRACES = HOME / "Library" / "Application Support" / "CopperBench" / "traces.json"


def trace_id(row):
    return json.dumps([row[k] for k in ("time", "device", "cable")])


def read_traces():
    try:
        data = json.loads(TRACES.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def save_trace(row, values):
    """Keep actual ping samples for the latest 50 runs without changing the CSV."""
    if not values:
        return
    data = read_traces()
    data[trace_id(row)] = ",".join(map(str, values))
    TRACES.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(mode="w", dir=TRACES.parent, delete=False) as tmp:
        json.dump(dict(list(data.items())[-50:]), tmp)
    os.replace(tmp.name, TRACES)


RATES = (100, 1000, 2500, 5000, 10000)
FIELDS = """time device adapter cable mode started_at target_mbps mbps gateway sent received
            avg_ms max_ms jitter_ms rx_errors tx_errors status reason server peer_mbps
            upload_mbps download_mbps upload_min_mbps download_min_mbps reference_time
            schema_version""".split()


def record(row):
    """CSV and final events use strings. Empty means unavailable, including legacy fields."""
    return {key: str(row.get(key, "")) for key in FIELDS}


def save_result(path, row):
    fields = FIELDS
    if path.exists() and path.stat().st_size:
        with path.open(newline="", encoding="utf-8-sig") as src:
            reader = csv.DictReader(src, strict=True)
            existing = reader.fieldnames or []
            if not {"time", "device", "cable"} <= set(existing) or len(set(existing)) != len(existing):
                raise ValueError("Unrecognized results header")
            fields = existing + [key for key in FIELDS if key not in existing]
            if fields != existing:
                # Extend old headers once, retaining custom columns and quoted labels.
                with tempfile.NamedTemporaryFile(mode="w", newline="", encoding="utf-8",
                                                 dir=path.parent, delete=False) as tmp:
                    try:
                        writer = csv.DictWriter(tmp, fields)
                        writer.writeheader()
                        for old in reader:
                            if None in old or None in old.values():
                                raise ValueError("Malformed results row")
                            writer.writerow(old)
                        writer.writerow(row)
                        tmp.close()
                        os.replace(tmp.name, path)
                    finally:
                        Path(tmp.name).unlink(missing_ok=True)
                return
    with path.open("a", newline="", encoding="utf-8") as file:
        writer = csv.DictWriter(file, fields)
        if file.tell() == 0:
            writer.writeheader()
        writer.writerow(row)


def find_reference(path, timestamp, row):
    with path.open(newline="", encoding="utf-8-sig") as file:
        matches = [r for r in csv.DictReader(file) if r.get("time") == timestamp
                   and r.get("status") == "PASS" and r.get("server")
                   and all(r.get(k) == str(row[k]) for k in
                           ("device", "adapter", "target_mbps", "server", "peer_mbps"))]
    if len(matches) != 1:
        raise ValueError("Select one matching Full pass from this log")
    ref = matches[0]
    for direction in ("upload_mbps", "download_mbps"):
        value = float(ref.get(direction) or 0)
        if not math.isfinite(value) or value <= 0:
            raise ValueError("Invalid reference speed")
    return ref


def history(path=None):
    rows = []
    path = path or LOG
    if path.exists():
        with path.open(newline="", encoding="utf-8-sig") as f:
            rows.extend(csv.DictReader(f))
    recent = sorted(rows, key=lambda r: r.get("time") or "", reverse=True)[:50]
    traces = read_traces()
    result = []
    for row in recent:
        if None in row or None in row.values() or not all(row.get(k) for k in ("time", "device", "cable")):
            continue
        row = record(row)
        trace = traces.get(trace_id(row))
        if isinstance(trace, str):
            row["trace"] = trace
        result.append(row)
    return result


def main():
    os.environ["PATH"] += ":/opt/homebrew/bin:/usr/local/bin:/sbin:/usr/sbin"
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--interface")
    parser.add_argument("--target", type=int, choices=RATES, default=1000)
    parser.add_argument("--peer-mbps", type=int, choices=RATES, help="Known server link rate")
    parser.add_argument("--reference", metavar="TIME", help="Timestamp of a matching Full pass")
    parser.add_argument("--count", type=int, default=50)
    parser.add_argument("--once", metavar="LABEL")
    parser.add_argument("--log", type=Path, default=LOG)
    parser.add_argument("--server", type=ipaddress.IPv4Address, help="Local iPerf3 server IP")
    parser.add_argument("--probe", action="store_true")
    parser.add_argument("--history", action="store_true")
    parser.add_argument("--events", action="store_true")
    args = parser.parse_args()
    if args.history:
        print(json.dumps(history(args.log)))
        return 0
    if (args.peer_mbps or args.reference) and not args.server:
        parser.error("Peer and reference settings require --server")
    if not 1 <= args.count <= 3000:
        parser.error("Use a positive speed and 1–3000 pings")
    ports = dict(adapters())
    if args.probe:
        readings = []
        for device, name in ports.items():
            state = link(device)
            readings.append(dict(dev=device, name=name, speed=state[0] if state else 0,
                                 active=bool(state and (state[0] or state[3]))))
        print(json.dumps(readings))
        return 0
    if not ports:
        parser.error("No Ethernet adapter found. Connect the dock first.")
    for dev, name in ports.items():
        print(f"  {dev}  {name}  {'active' if link(dev) else 'no link'}")
    dev = args.interface
    if not dev and len(ports) > 1 and args.once is not None:
        parser.error("Multiple Ethernet adapters. Specify --interface")
    if not dev:
        dev = next(iter(ports)) if len(ports) == 1 else input("Choose device (e.g. en7): ").strip()
    if dev not in ports:
        parser.error("Choose a listed Ethernet device")
    print(f"Using {dev} | target ≥{args.target} Mbps | results: {args.log}")
    print("Start with a known-good cable. Keep the same adapter and switch port.")

    def progress(step, data):
        if step == "samples":
            samples[:] = data["values"]
        if args.events:
            if step in ("ping", "upload", "download"):
                # Keep measured zeros, thresholds and the row type consistent.
                # A successful ping phase is not a final Full verdict.
                data = {key: str(value) for key, value in {**row, **data}.items()
                        if key not in ("status", "reason")}
            print(json.dumps(dict(event=step, data=data)), flush=True)
        elif step in ("upload", "download"):
            print(f"Testing {step} to {args.server}...", flush=True)

    while True:
        label = args.once
        if label is None:
            label = input("\nConnect cable, then enter its label (blank to quit): ").strip()
        if not label:
            return 0
        if label.lstrip().startswith(("=", "+", "-", "@")):
            label = "'" + label
        samples = []
        row = dict(schema_version=1, mode="Full" if args.server else "Quick",
                   started_at=datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
                   cable=label, device=dev, adapter=ports[dev], target_mbps=args.target,
                   server=str(args.server or ""), peer_mbps=args.peer_mbps or "",
                   reference_time=args.reference or "")
        if args.server:
            try:
                ref = find_reference(args.log, args.reference, row) if args.reference else None
            except (OSError, ValueError, csv.Error) as exc:
                parser.error(str(exc))
            cable_speed.set_thresholds(row, ref)
        result, ping_state = check(dev, args.target, args.count, progress)
        row.update(result)
        if args.server and row["status"] == "PASS":
            status, reason = cable_speed.measure(
                row, dev, str(args.server), ping_state, link, counters, run, progress, gateway)
            row.update(status=status, reason=reason)
        row["time"] = datetime.datetime.now().astimezone().isoformat(timespec="seconds")
        # Keep optional sender statistics in the desktop event, outside the v1 CSV.
        retransmits = {key: row[key] for key in ("upload_retransmits", "download_retransmits")
                       if key in row}
        row = record(row)
        color = {"PASS":32,"CHECK":31}.get(row["status"], 33)
        status = row["status"]
        if sys.stdout.isatty():
            status = f"\033[1;{color}m{status}\033[0m"
        display = {k: v or "—" for k, v in row.items()}
        print(f"{status} | {label} | {display['mbps']} Mbps | {row['reason']}")
        if row["sent"]:
            print("Replies {received}/{sent} | avg/max {avg_ms}/{max_ms} ms | "
                  "RX/TX errors {rx_errors}/{tx_errors}".format(**display))
        if args.server:
            print("Upload {upload_mbps} / Download {download_mbps} Mbps".format(**display))
        try:
            save_result(args.log, row)
        except (ValueError, OSError, csv.Error) as exc:
            parser.error(f"Could not save results — {exc}")
        if args.log == LOG:
            try:
                save_trace(row, samples)
            except OSError as exc:
                print(f"CSV saved, but could not save the latency trace: {exc}", file=sys.stderr)
        progress("done", {**row, **retransmits})
        if args.once is not None:
            return 0 if row["status"] == "PASS" else 1


if __name__ == "__main__":
    def cancel(*_):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, cancel)
    try:
        raise SystemExit(main())
    except (KeyboardInterrupt, EOFError):
        print("\nStopped.")
        raise SystemExit(130)

"""Run over SSH on the operator's Linux peer, without root or a Docker socket."""
import ipaddress
import json
from pathlib import Path
import subprocess
import sys
import time


def wired_speed(address):
    links = json.loads(subprocess.check_output(["/usr/sbin/ip", "-j", "-4", "addr", "show", "up"]))
    matches = [link["ifname"] for link in links if any(
        info["local"] == address for info in link["addr_info"])]
    if len(matches) != 1:
        raise ValueError("Expected one interface owning the peer address")
    interface = Path("/sys/class/net") / matches[0]
    if (not (interface / "device").exists() or (interface / "wireless").exists()
            or (interface / "type").read_text().strip() != "1"
            or (interface / "carrier").read_text().strip() != "1"):
        raise ValueError("An active wired interface is required")
    speed = int((interface / "speed").read_text())
    return speed if speed in (100, 1000, 2500, 5000, 10000) else 0


def listening(address):
    lines = subprocess.check_output(["/usr/bin/ss", "-H", "-lnt", "sport = :5201"], text=True)
    return any(line.split()[3] == address + ":5201" for line in lines.splitlines())


def prepare(address, start):
    ip = ipaddress.IPv4Address(address)
    if not any(ip in ipaddress.ip_network(block) for block in
               ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")):
        raise ValueError("Private IPv4 required")
    speed = wired_speed(address)
    if listening(address):
        return dict(state="existing", speed=speed)
    if not start:
        raise ValueError("No listener on the configured address")
    # A Full run uses two TCP sessions. A one-shot server would exit after upload.
    proc = subprocess.Popen(
        ["/usr/bin/timeout", "-k", "5s", "600s", "/usr/bin/iperf3", "-s", "-4", "-B", address],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        start_new_session=True, env={"PATH": "/usr/bin:/bin"})
    try:
        for _ in range(30):
            time.sleep(0.1)
            if proc.poll() is not None:
                raise RuntimeError("iPerf3 failed to start")
            if listening(address):
                return dict(state="started", speed=speed)
        raise TimeoutError("No iPerf3 listener")
    except BaseException:
        if proc.poll() is None:
            proc.terminate()
        raise


if __name__ == "__main__":
    print(json.dumps(prepare(sys.argv[1], sys.argv[2] == "start")))

#!/usr/bin/python3
"""macOS command doubles. Each invocation is a separate child process."""
import json
import os
from pathlib import Path
import sys
import time

tool = Path(sys.argv[0]).name
args = sys.argv[1:]
scenario = json.loads(Path("scenario.json").read_text())
with open("calls.jsonl", "a") as stream:
    print(json.dumps([tool, *args]), file=stream)


def tick(key):
    path = Path(key)
    count = int(path.read_text()) + 1 if path.exists() else 1
    path.write_text(str(count))
    return count


def phase(name):
    if scenario.get("unplug") == name:
        Path("disconnected").touch()
    if scenario.get("hold") == name:
        Path("holding.tmp").write_text(str(os.getpid()))
        Path("holding.tmp").rename("holding")
        time.sleep(30)
        sys.exit(1)


if tool == "networksetup":
    if args == ["-listallhardwareports"]:
        print("Hardware Port: Wi-Fi\nDevice: en0")
        for dev in scenario.get("ports", ["en7"]):
            print(f"Hardware Port: Test USB {dev}\nDevice: {dev}")
    elif args[0] == "-listvalidmedia":
        print("802.11" if args[1] == "en0" else "1000baseT")
    elif args[0] == "-getMedia":
        print("Current: autoselect")
    else:
        sys.exit(2)
elif tool == "ifconfig":
    if Path("disconnected").exists() or args[0] in scenario.get("inactive", []):
        print("media: autoselect (none)\nstatus: inactive")
    else:
        after_ping = Path("ping-finished").exists()
        mtu = scenario.get("new_mtu", 1500) if after_ping else 1500
        address = scenario.get("new_ip", "10.42.0.3") if after_ping else "10.42.0.3"
        print(f"{args[0]}: flags=1 mtu {mtu}")
        if tick("links") > scenario.get("dhcp_wait", 0):
            print(f"inet {address} netmask 0xffffff00")
        print("media: autoselect ({} <{}-duplex>)".format(
            scenario.get("media", "1000baseT"), scenario.get("duplex", "full")))
        print("status: active")
elif tool == "route":
    if args[-1] == "default":
        if not scenario.get("no_gateway"):
            gateways = scenario.get("gateways", ["10.42.0.1"])
            check = tick("gateways")
            gateway = gateways[min(check - 1, len(gateways) - 1)]
            print(f"gateway: {gateway}\ninterface:", args[-2])
            if check == 2:
                # The ping phase has completed its final link and gateway reads.
                Path("ping-finished").touch()
    else:
        print("flags: <UP,HOST>")
        if "-ifscope" in args:
            print("interface:", args[-2])
            sys.exit(0)
        routes = scenario.get("routes", ["en7"])
        print("interface:", routes[min(tick("routes") - 1, len(routes)-1)])
elif tool == "netstat":
    n = tick("counters")
    count = n * 100 if n != scenario.get("reset") else 0
    errors = scenario.get("errors", 0) if n > 1 else 0
    print("Name Mtu Network Address Ipkts Ierrs Ibytes Opkts Oerrs Obytes Coll")
    print(f"{args[1]} 1500 <Link#7> 02:00:00:00:00:07 {count} {errors} 0 {count} 0 0 0")
elif tool == "ping":
    if scenario.get("denied"):
        sys.exit("ping: Operation not permitted")
    sent = int(args[args.index("-c") + 1])
    received = scenario.get("received", sent)
    for i in range(received):
        print(f"64 bytes from 10.42.0.1: icmp_seq={i} ttl=64 time={1 + i % 2}.0 ms", flush=True)
    phase("ping")
    print(f"{sent} packets transmitted, {received} packets received")
    if received:
        print("round-trip min/avg/max/stddev = 1.000/1.500/2.000/0.500 ms")
elif tool == "iperf3":
    direction = "download" if "-R" in args else "upload"
    phase(direction)
    value = scenario.get(direction, 940)
    if value == "busy":
        print(json.dumps({"error": "server is busy running a test"}))
        sys.exit(1)
    if value == "partial":
        print('{"end":')
        sys.exit(0)
    print(json.dumps({"end": {"sum_received": {"bits_per_second": value * 1000000,
                                                "seconds": scenario.get("seconds", 5)}}}))
else:
    sys.exit("Unexpected tool " + tool)

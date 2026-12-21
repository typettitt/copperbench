# Set up a wired iPerf3 peer

**Quick** needs a supported Ethernet adapter and a gateway that answers pings. **Full** adds a second wired machine running iPerf3 on the same IPv4 subnet. The client can run macOS, [Linux](LINUX_TESTING.md#live-checks) or [Windows 11](WINDOWS_TESTING.md#live-checks). Linux and Windows client support is experimental. Both clients have been tested on a wired gigabit path. Simulation needs neither machine.

Use a trusted test LAN. Start with a known-good lead and keep both switch ports fixed while comparing cables. Schedule Full checks when a busy link will not interrupt calls, backups or games. Each run can fill the link for five seconds in each direction.

## Local addresses

Use a wired IPv4 subnet within `10.0.0.0/8`, `172.16.0.0/12` or `192.168.0.0/16`. For example, a Mac at `10.42.0.3/24` can ping the router at `10.42.0.1` and test a peer at `10.42.0.2`. A peer at `10.42.1.2` is outside that subnet, even though its address is private.

Before sending packets, CopperBench checks the selected interface, its subnet mask and the route to the destination. It skips a measurement if it cannot confirm a direct path. An IPv6-only network cannot run live tests. Dual-stack networks work over IPv4.

A route check describes the current host configuration. It cannot control a router, VPN, proxy, network change or the peer itself. For isolation, use a test LAN with local DHCP and a pingable gateway, block forwarding to other networks for both IP versions and disconnect other uplinks. Keep exported reports and printing destinations local.

## Start the peer on Linux

Use an existing trusted iPerf3 server on TCP 5201 or follow these steps once per testing session. The [Compose file](../server/compose.yaml) requires Docker Compose v2 with inline Dockerfile support. The first build downloads Alpine and iPerf3.

1. On the Linux peer, run `ip -br -4 address`. Find the active wired interface's IPv4 address. For example, if the wired interface shows `10.42.0.2/24`, use `10.42.0.2`. Skip loopback, Wi-Fi and Docker bridge addresses.
2. From the repository root on the peer, replace the example with that machine's wired address. Use the same shell for startup and shutdown.

```sh
export COPPERBENCH_BIND_IP=10.42.0.2
docker compose -f server/compose.yaml config --quiet
docker compose -f server/compose.yaml up -d --build
docker compose -f server/compose.yaml ps
```

3. Confirm the service is running and the published port shows the intended address and TCP 5201. The server has no authentication. Keep it off the public internet, avoid wildcard binds and router port forwarding, and limit inbound TCP 5201 to the wired client. If you cannot restrict access, use an isolated test LAN.

## Run the client check

1. Grant local network access when prompted. Select the wired adapter, optionally enter a cable label and choose the expected link rate. Run **Quick** first. Resolve link, gateway or counter errors before testing throughput.
2. For **Full**, check `iperf3 --version` on the client. On macOS, install it with `brew install iperf3` if needed. On Linux, verify support for `--bind-dev`. On Windows, make sure the app can find a trusted `iperf3.exe` on `PATH`. Select **Custom** and enter the peer's private IPv4 address without a port, or add a named profile. Set **Server port speed** to the peer's negotiated speed if known. Leave it **Unknown** otherwise.
3. Run **Full**. Compare both directions with a known-good run on the same path. A slow peer, switch or busy host can limit throughput. A low reading alone cannot identify a faulty cable.

## Troubleshoot the first run

| Symptom | What to check |
| --- | --- |
| No Ethernet link | Check both connectors, the dock and switch port. Refresh adapters. A working Wi-Fi connection cannot substitute for the selected Ethernet link. |
| No usable IPv4 address or Ethernet gateway | The Mac check waits up to 25 seconds for link and DHCP. A missing address or `169.254.*` address calls for checking the DHCP lease and switch VLAN. A direct cable between two hosts without a gateway cannot pass Quick. |
| Different route, or “Choose another machine on this Ethernet LAN” | On the Mac, match the adapter to its device with `networksetup -listallhardwareports`. Run `route -n get 10.42.0.2` using the actual peer address. The interface must match the selected wired device and the flags must exclude GATEWAY and BROADCAST. Check for overlapping Wi-Fi, VPN or second Ethernet routes. Choose a directly attached subnet. |
| Gateway did not respond or ping failed | Check local network permission for CopperBench or the terminal running the CLI. Confirm the gateway allows ICMP echo from this subnet. An ICMP block can leave the result inconclusive even with a healthy cable. |
| Server timed out, connection refused or server busy | Check the peer address again after DHCP changes. Inspect `docker compose -f server/compose.yaml logs --tail 20 iperf3`. Verify the published address, firewall rule and that another test is not using the server. Avoid disabling the firewall. |
| Compose reports a bind error | The address must belong to the peer. Check for an existing server on TCP 5201 before starting another. |

## Finish the session

The Compose service restarts with Docker unless stopped. If you started this stack, remove it from the peer after testing. In a new shell, first export the same bind address again.

```sh
docker compose -f server/compose.yaml down
unset COPPERBENCH_BIND_IP
```

Profiles are stored locally. Deleting a profile leaves past results intact. Review addresses, adapter names and labels in exports, logs and screenshots before sharing.

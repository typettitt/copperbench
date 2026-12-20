"""Local TCP checks for the Ethernet tester. Never use an internet speed test."""
import ipaddress
import json
import math
import re
import shutil
import subprocess
import time


class LinkChanged(Exception):
    pass


def transfer_metrics(output, seconds):
    """Return receiver Mbps and optional sender TCP retransmissions for one direction."""
    report = json.loads(output)
    if not isinstance(report, dict):
        raise ValueError('Invalid iPerf3 report')
    if report.get('error'):
        raise ValueError(report['error'])
    summary = report['end']['sum_received']
    for key in ('seconds', 'bits_per_second'):
        value = summary[key]
        if type(value) not in (int, float) or not math.isfinite(value) or value < 0:
            raise ValueError('Invalid transfer metrics')
    if summary['seconds'] < seconds * 0.8:
        raise ValueError('Transfer ended early')
    # In reverse mode sum_sent is the remote sender, despite sender=false
    # on the client report. Missing TCP statistics are not a measured zero.
    sender = report['end'].get('sum_sent')
    count = sender.get('retransmits') if isinstance(sender, dict) else None
    if type(count) is not int or count < 0:
        count = None
    return round(summary['bits_per_second'] / 1_000_000, 1), count


def receiver_mbps(output, seconds):
    return transfer_metrics(output, seconds)[0]


# Python's is_private includes non-global special ranges beyond RFC 1918.
LAN_RANGES = tuple(map(ipaddress.IPv4Network, ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")))


def direct_source(host, run, device=None, source=None, scoped=False):
    """Return the on-link source and device, or None without sending any probes."""
    try:
        peer = ipaddress.IPv4Address(host)
    except ValueError:
        return None
    if not any(peer in block for block in LAN_RANGES):
        return None
    scope = ("-ifscope", device) if scoped else ()
    route = run("route", "-n", "get", *scope, str(peer))
    match = re.search(r"^\s*interface:\s*(en[0-9]+)\s*$", route, re.M)
    flags = re.search(r"flags:\s*<([^>]+)>", route)
    if not match or not flags or (device and match[1] != device):
        return None
    names = set(flags[1].split(","))
    if "UP" not in names or names & {"GATEWAY", "BROADCAST", "REJECT", "BLACKHOLE", "LOCAL"}:
        return None
    dev = match[1]
    info = run("ifconfig", dev)
    for addr, mask in re.findall(r"\binet ([0-9.]+) netmask (0x[0-9a-fA-F]+)\b", info):
        if source and addr != source:
            continue
        try:
            local = ipaddress.IPv4Address(addr)
            netmask = ipaddress.IPv4Address(int(mask, 16))
            network = ipaddress.IPv4Network((addr, str(netmask)), strict=False)
        except ValueError:
            continue
        if (peer in network and peer != local and
                any(network.subnet_of(block) for block in LAN_RANGES) and
                (network.prefixlen == 31 or peer not in (network.network_address, network.broadcast_address))):
            return addr, dev
    return None


def local_peer(host, dev, addr, run):
    return direct_source(host, run, dev, addr) is not None


def transfer(exe, host, dev, addr, reverse, valid, seconds=5):
    cmd = [exe, '-4', '-c', host, '-B', addr + '%' + dev, '-t', str(seconds),
           '-J', '--connect-timeout', '2200']
    if reverse:
        cmd.extend(['-R','--rcv-timeout','6000'])
    with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as proc:
        deadline = time.monotonic() + seconds + 10
        try:
            while True:
                try:
                    output, err = proc.communicate(timeout=.5)
                    break
                except subprocess.TimeoutExpired:
                    if not valid():
                        raise LinkChanged('Ethernet link changed')
                    if time.monotonic() > deadline:
                        raise TimeoutError('Server timed out')
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.communicate()
        if not output:
            raise ValueError(err.strip()[:120] or 'No server response')
        metrics = transfer_metrics(output, seconds)
        if proc.returncode:
            raise ValueError(err.strip()[:120] or 'iPerf3 failed')
        return metrics


def measure(row, dev, host, state, link, counters, run, progress, gateway):
    exe = shutil.which('iperf3')
    if not exe:
        return 'INCONCLUSIVE', 'Install iPerf3 on the Mac'
    addr = state[2]
    def valid():
        return link(dev) == state
    for direction in ('upload', 'download'):
        progress(direction, row)
        start = counters(dev)
        if not valid():
            return 'CHECK', 'Ethernet link or address changed before transfer'
        if gateway(dev) != row['gateway']:
            return 'INCONCLUSIVE', 'Ethernet gateway changed before transfer'
        if not local_peer(host, dev, addr, run):
            return 'INCONCLUSIVE', 'Choose another machine on this Ethernet LAN'
        try:
            speed, retransmits = transfer(exe, host, dev, addr, direction == 'download', valid)
        except LinkChanged:
            return 'CHECK', 'Ethernet link changed during transfer'
        except (KeyError, ValueError, TypeError, OSError) as exc:
            if not valid():
                return 'CHECK', 'Ethernet disconnected during transfer'
            return 'INCONCLUSIVE', f'iPerf3 {direction} unavailable at {host} — {exc}'
        if not valid():
            return 'CHECK', 'Ethernet link changed during transfer'
        if gateway(dev) != row['gateway']:
            return 'INCONCLUSIVE', 'Ethernet gateway changed during transfer'
        if not local_peer(host, dev, addr, run):
            return 'INCONCLUSIVE', 'Route to the server changed'
        end = counters(dev)
        if not start or not end or any(b < a for a,b in zip(start,end)):
            return 'INCONCLUSIVE', 'Could not verify transfer counters'
        row['rx_errors'] += end[1] - start[1]
        row['tx_errors'] += end[3] - start[3]
        if row['rx_errors'] or row['tx_errors']:
            return 'CHECK', 'New interface errors during transfer'
        index = 0 if direction == 'download' else 2
        if end[index] <= start[index]:
            return 'INCONCLUSIVE', 'Transfer not confirmed on Ethernet'
        row[direction + '_mbps'] = speed
        if retransmits is not None:
            row[direction + '_retransmits'] = str(retransmits)
    return assess(row)


def set_thresholds(row, reference=None):
    for direction in ('upload', 'download'):
        floor = row['target_mbps'] * .8
        if reference:
            floor = max(floor, float(reference[direction + '_mbps']) * .9)
        row[direction + '_min_mbps'] = round(floor, 1)


def assess(row):
    target = row['target_mbps']
    peer = row.get('peer_mbps')
    if peer and peer < target:
        return 'LIMITED', f'{peer} Mbps peer cannot verify {target} Mbps. Repeat with a faster peer.'
    limits = f"{row['upload_min_mbps']:g} up / {row['download_min_mbps']:g} down (Mbps)"
    if any(row[d + '_mbps'] < row[d + '_min_mbps'] for d in ('upload', 'download')):
        return 'REVIEW', f'Below {limits}. Compare on an idle, capable peer with a known-good cable.'
    return 'PASS', f'Met {target} Mbps link target and TCP minimums of {limits}.'

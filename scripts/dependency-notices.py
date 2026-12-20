"""Generate a deterministic offline dependency review inventory, not a license grant."""
import argparse
import functools
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import tarfile

if sys.version_info < (3, 11):
    sys.exit("Use Python 3.11 or later for built-in TOML support.")
import tomllib

ROOT = Path(__file__).resolve().parents[1]
CACHE = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/cache"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
# Recognize observed identifiers only. Never silently approve an unfamiliar token.
KNOWN = {
    "0BSD", "Apache-2.0", "BSD-3-Clause", "BSL-1.0", "CC0-1.0", "ISC",
    "LLVM-exception", "MIT", "MIT-0", "MPL-2.0", "OFL-1.1", "Unicode-3.0",
    "Unlicense", "Zlib", "AND", "OR", "WITH",
}


def entry(scope, name, version, expression, problem=None):
    if not isinstance(expression, str) or not expression.strip():
        expression = None
        problem = problem or "missing license expression"
    elif "/" in expression:
        problem = "legacy or nonstandard slash expression"
    elif set(expression.replace("(", " ").replace(")", " ").split()) - KNOWN:
        problem = "unrecognized license token"
    return dict(scope=scope, name=name, version=version, license=expression, review=problem)


def npm_packages():
    lock = json.loads((ROOT / "desktop/package-lock.json").read_text(encoding="utf-8"))
    if lock["lockfileVersion"] != 3:
        raise ValueError("Expected npm lockfile version 3")
    for path, package in lock["packages"].items():
        if not path or package.get("dev"):
            continue
        name = package.get("name") or path.split("node_modules/")[-1]
        yield entry("desktop-npm", name, package["version"], package.get("license"))


@functools.lru_cache(maxsize=None)
def crate_license(name, version, checksum):
    stem = f"{name}-{version}"
    if not re.fullmatch(r"[A-Za-z0-9_+.-]+", stem) or not checksum:
        return None, "unsupported crate identity or missing checksum"
    issue = "archive missing from Cargo cache"
    for archive in sorted(CACHE.glob(f"*/{stem}.crate")):
        with archive.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != checksum:
                issue = "cached archive checksum mismatch"
                continue
            stream.seek(0)
            with tarfile.open(fileobj=stream, mode="r:gz") as tar:
                # Read a single regular manifest in memory. Never extract or run a crate.
                member = tar.getmember(f"{stem}/Cargo.toml")
                if not member.isfile() or member.size > 2**20:
                    return None, "invalid manifest entry"
                package = tomllib.load(tar.extractfile(member))["package"]
                if (package["name"], package["version"]) != (name, version):
                    return None, "archive package identity mismatch"
                if "license-file" in package:
                    return package.get("license"), "inspect declared license file"
                return package.get("license"), None
    return None, issue


def rust_packages(scope, directory):
    manifest = tomllib.loads((directory / "Cargo.toml").read_text(encoding="utf-8"))["package"]
    lock = tomllib.loads((directory / "Cargo.lock").read_text(encoding="utf-8"))
    for package in lock["package"]:
        name, version = package["name"], package["version"]
        if "source" not in package and (name, version) == (manifest["name"], manifest["version"]):
            continue
        if package.get("source") != REGISTRY:
            yield entry(scope, name, version, None, "inspect non-crates.io source")
            continue
        expression, problem = crate_license(name, version, package.get("checksum"))
        yield entry(scope, name, version, expression, problem)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--strict", action="store_true",
                        help="Exit 1 after writing the report if any metadata needs review")
    args = parser.parse_args()
    rows = [
        *npm_packages(),
        *rust_packages("desktop-cargo", ROOT / "desktop/src-tauri"),
        *rust_packages("mcp-cargo", ROOT / "mcp"),
    ]
    rows.sort(key=lambda r: (r["scope"], r["name"], r["version"]))
    count = sum(r["review"] is not None for r in rows)
    print(json.dumps({"entries": len(rows), "review_count": count, "packages": rows}, indent=2))
    print(f"{len(rows)} dependency entries, {count} require metadata review.", file=sys.stderr)
    return int(args.strict and count > 0)


if __name__ == "__main__":
    sys.exit(main())

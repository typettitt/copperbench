"""Inspect a local CopperBench x64 MSI without installing or launching anything."""
import argparse
from contextlib import contextmanager
import ctypes as c
import hashlib
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]


def inspect_msi(path):
    # Use msi.dll directly. Python 3.13 removed the old msilib module.
    msi = c.WinDLL("msi.dll", winmode=0x800)  # LOAD_LIBRARY_SEARCH_SYSTEM32
    uint = c.c_uint
    ptr = c.POINTER(uint)

    def bind(name, *params):
        fn = getattr(msi, name)
        fn.argtypes = params
        fn.restype = uint

        def checked(*args):
            result = fn(*args)
            if result:
                raise OSError(f"{name} failed with Windows Installer error {result}")

        return checked

    open_db = bind("MsiOpenDatabaseW", c.c_wchar_p, c.c_void_p, ptr)
    summary = bind("MsiGetSummaryInformationW", uint, c.c_wchar_p, uint, ptr)
    get_property = bind("MsiSummaryInfoGetPropertyW", uint, uint, ptr, c.c_void_p,
                        c.c_void_p, c.c_wchar_p, ptr)
    open_view = bind("MsiDatabaseOpenViewW", uint, c.c_wchar_p, ptr)
    execute = bind("MsiViewExecute", uint, uint)
    get_string = bind("MsiRecordGetStringW", uint, uint, c.c_wchar_p, ptr)
    close = bind("MsiCloseHandle", uint)
    fetch = msi.MsiViewFetch
    fetch.argtypes = [uint, ptr]
    fetch.restype = uint

    @contextmanager
    def handle(create, *args):
        value = uint()
        create(*args, c.byref(value))
        try:
            yield value
        finally:
            close(value)

    def text(reader, *args):
        buf = c.create_unicode_buffer(65536)
        size = uint(len(buf))
        reader(*args, buf, c.byref(size))
        return buf.value

    def rows(query, columns):
        result = []
        with handle(open_view, db, query) as view:
            execute(view, 0)
            record = uint()
            while True:
                code = fetch(view, c.byref(record))
                if code == 259:  # ERROR_NO_MORE_ITEMS
                    return result
                if code:
                    raise OSError(f"MsiViewFetch failed with Windows Installer error {code}")
                try:
                    result.append([text(get_string, record, i) for i in range(1, columns + 1)])
                finally:
                    close(record)

    # MSIDBOPEN_READONLY is NULL. No installer session or custom action runs.
    with handle(open_db, str(path), None) as db:
        with handle(summary, db, None, 0) as info:
            # PID_TEMPLATE is a string. Allocate all documented output buffers.
            template = text(get_property, info, 7, c.byref(uint()), c.byref(c.c_int()),
                            c.byref(c.c_uint64()))
        props = dict(rows("SELECT `Property`, `Value` FROM `Property`", 2))
        files = rows("SELECT `FileName`, `FileSize` FROM `File`", 2)
        cabinets = [row[0] for row in rows("SELECT `Cabinet` FROM `Media`", 1)]
        return template, props, files, cabinets


def validate(config, template, props, files, cabinets):
    if template.split(";")[0].lower() != "x64":
        raise ValueError("Expected an x64 installer")
    if props.get("ProductName") != config["productName"]:
        raise ValueError("Unexpected installer product name")
    version = config["version"]
    if props.get("ProductVersion") not in (version, version + ".0"):
        raise ValueError(f"Expected product version {version}")
    if not cabinets or any(not name.startswith("#") or len(name) < 2 for name in cabinets):
        raise ValueError("Expected embedded cabinet references")
    # WiX can encode short and long names as SHORT|LongName.
    payload = [(name.split("|")[-1].casefold(), int(size)) for name, size in files]
    required = {"copperbench.exe": None}
    for source, destination in config["bundle"]["resources"].items():
        required[Path(destination).name.casefold()] = (ROOT / "desktop/src-tauri" / source).stat().st_size
    for name, size in required.items():
        matches = [n for filename, n in payload if filename == name]
        if len(matches) != 1 or matches[0] <= 0 or (size is not None and matches[0] != size):
            raise ValueError(f"Missing, duplicated or incorrectly sized MSI payload entry: {name}")


def self_test(config):
    props = {"ProductName": config["productName"], "ProductVersion": config["version"]}
    files = [("COPPER~1.EXE|CopperBench.exe", "12345")]
    for source, dest in config["bundle"]["resources"].items():
        files.append((Path(dest).name, str((ROOT / "desktop/src-tauri" / source).stat().st_size)))
    valid = dict(template="x64;1033", props=props, files=files, cabinets=["#cab1.cab"])
    validate(config, **valid)
    for change in (
        dict(template="Intel;1033"), dict(props=dict(props, ProductVersion="0.0.9999")),
        dict(props=dict(props, ProductName="Other")), dict(cabinets=["external.cab"]),
        dict(files=files[1:]), dict(files=files[:-1]), dict(files=files + files[:1]),
        dict(files=files[:-1] + [(files[-1][0], "0")]),
    ):
        try:
            validate(config, **(valid | change))
        except ValueError:
            continue
        raise AssertionError(f"Unexpected acceptance of {change}")
    print("MSI validation policy passed 9 synthetic checks. No Windows APIs exercised.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--self-test", action="store_true", help="Run portable fixture checks")
    mode.add_argument("--msi", type=Path, help="Existing trusted local x64 MSI")
    args = parser.parse_args()
    config = json.loads((ROOT / "desktop/src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    if args.self_test:
        return self_test(config)
    if sys.platform != "win32":
        parser.error("MSI inspection requires Windows")
    if args.msi.suffix.lower() != ".msi" or str(args.msi).startswith("\\\\"):
        parser.error("Choose a local .msi artifact")
    drive_type = c.WinDLL("kernel32.dll", winmode=0x800).GetDriveTypeW
    drive_type.argtypes = [c.c_wchar_p]
    drive_type.restype = c.c_uint
    if drive_type(args.msi.absolute().anchor) != 3:  # DRIVE_FIXED
        parser.error("Copy the MSI to a local fixed disk first")
    path = args.msi.resolve(strict=True)
    if not path.is_file() or str(path).startswith("\\\\"):
        parser.error("Choose a local .msi artifact")
    validate(config, *inspect_msi(path))
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    print(f"{config['productName']} {config['version']} x64 MSI metadata verified.")
    print(f"{digest}  {path.name}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(str(error))

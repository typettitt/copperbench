# CopperBench on Windows 11

## Launch the demo

On x64 Windows 11, install Node.js 24, stable Rust for MSVC and the [Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/), including the C++ build tools, Windows SDK and WebView2. Get the [source](../README.md#quick-start) and open PowerShell in the repository root.

```powershell
cd desktop
npm.cmd ci
npm.cmd run tauri dev
```

Select **Demo adapter**, choose **Full** and click **Run simulation**. The app saves a simulated result in **History**. You can try this on Wi-Fi. Live checks are experimental. The Windows x64 measurement backend passed Quick and Full against a wired Linux peer on a gigabit path. This headless check did not exercise the Windows desktop UI.

## Check link status

Close the demo. In the same `desktop` directory, build and launch the release executable to see Ethernet and Wi-Fi availability.

```powershell
npm.cmd run tauri -- build --no-bundle
if ($LASTEXITCODE -eq 0) { .\src-tauri\target\release\copperbench.exe }
```

Choose **Refresh adapters** to check again. The release build omits the demo controls.

Select a supported physical Ethernet adapter. CopperBench reads the Windows IP Helper interface table locally. Some drivers omit physical connector information and will only contribute to the connection summary. Packet and error totals can include earlier cables. Idle inspection leaves duplex unknown. Live tests query it separately. Speed is hidden when disconnected, when link state is uncertain or when the two directions disagree.

To verify the display on hardware, leave Wi-Fi on and select a gigabit adapter. Compare its speed with PowerShell `Get-NetAdapter`. With **Target link speed** set to 1000 Mbps, a port limited to 100 Mbps should trigger a warning. Select 100 Mbps to clear it. Unplug the cable and check that the speed clears without switching to another adapter. Reconnect and confirm that the link updates. These checks send no test traffic.

## Live checks

Select a supported physical Ethernet adapter in the development or release build. Open **Link details** to inspect the link. Use a unique private IPv4 address and a single gateway on the selected subnet. The Windows backend binds traffic to the Ethernet source address and checks direct routes. It rejects weak-host sending or receiving on any IPv4 interface to avoid fallback through another adapter.

- **Quick** uses Windows IP Helper for gateway pings and Windows PowerShell `Get-NetAdapter` to verify full duplex. If the driver cannot report duplex, the test cannot confirm a pass.
- **Full** also needs a trusted `iperf3.exe` in an absolute directory on `PATH` and a [wired iPerf3 peer](PEER.md) on the same subnet. Each direction can saturate the LAN for five seconds.

Follow [Test a cable](../README.md#test-a-cable). If the route or host configuration cannot be verified, review the network configuration before retrying. Keep existing security policies in place.

## Run the Windows test suite

Contributors need PowerShell 7.4 or newer for the test script. Close the development server to free port 1420. Use a standard user account.

From the repository root, check tool paths and the shared rate fixture without starting a build or downloading packages.

```powershell
pwsh -NoProfile -File .\scripts\test-windows.ps1
```

When the PC is idle, run the frontend build, mocked Chromium tests and Rust tests.

```powershell
pwsh -NoProfile -File .\scripts\test-windows.ps1 -Run
```

Add `-Native` in a signed-in desktop session to include the hidden Tauri WebView2 smoke test with in-memory history. The runner rejects this option in session 0 or a non-interactive environment before creating a workspace. WebView2 can return `0x80070578` (invalid window handle) without a signed-in desktop. Use `-Run` alone for SSH. See [Microsoft's guidance on WebView2 and session 0](https://learn.microsoft.com/en-us/troubleshoot/microsoft-edge/development/webview2-fails-as-system-user).

Record the Windows build, WebView2 version and each suite's outcome. Installer behavior, visible scaling and physical disconnects during a test still require separate validation.

The script requests below-normal priority and uses one Cargo job, one Rust test thread and one Playwright worker. It omits Rust debug symbols to reduce temporary disk use. These settings do not cap total CPU or memory. A cold build can consume several GB. Package and browser downloads require internet access. The simulated browser suite starts Vite on loopback port 1420. Leave the port free.

The temporary workspace contains the source copy, Chromium, binaries and screenshots. Cleanup runs on normal completion and test failure, so capture console output for debugging. After a hard interruption, inspect the printed temporary directory before removing it. Standard npm and Cargo caches can persist. The runner installs no services and performs no live cable tests.

## Offline x64 MSI inspection

Use Python 3.11 or newer. The portable self-test exercises nine synthetic cases, including incorrect architecture, product, version, external cabinet references and missing or duplicated payload files.

```sh
python3 -I scripts/test-windows-msi.py --self-test
```

On Windows, use an existing trusted Tauri MSI and the exact checkout that produced it, including the same line endings. From the repository root, select one local artifact and run the explicit check.

```powershell
$bundle = '.\desktop\src-tauri\target\release\bundle\msi'
$packages = @(Get-ChildItem -LiteralPath $bundle -Filter '*.msi' -File -ErrorAction Stop)
if ($packages.Count -ne 1) { throw 'Select exactly one x64 MSI.' }
py -3 -I .\scripts\test-windows-msi.py --msi $packages[0].FullName
if ($LASTEXITCODE -ne 0) { throw 'MSI inspection failed.' }
```

This uses the [Windows Installer read-only database API](https://learn.microsoft.com/en-us/windows/win32/api/msiquery/nf-msiquery-msiopendatabasew). It checks the x64 template, product name and version, embedded cabinet references, one nonempty CopperBench executable entry, and the filenames and sizes of the configured resources including LICENSE and NOTICE. Record the SHA-256 printed on success. The inspector makes no downloads and never invokes the installer.

Metadata alone cannot establish publisher identity or payload integrity. Verify signing separately. Use a disposable Windows 11 guest to test installation, first launch, a saved simulation after restart, and uninstall. Record the artifact hash and OS build with those results.

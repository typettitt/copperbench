import { spawnSync } from "node:child_process";
const exe =
  "src-tauri/target/debug/copperbench" +
  (process.platform === "win32" ? ".exe" : "");
const result = spawnSync(exe, [], { stdio: "inherit", timeout: 50000 });
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;

#!/usr/bin/env node
// Builds the console executable (MCP over stdio) and leaves it where Tauri bundles it.
//   node scripts/build-engine.mjs      (Tauri sets the target of a cross build)
import { spawnSync } from "node:child_process";
import { copyFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const host = { win32: "windows", darwin: "darwin", linux: "linux" }[process.platform];
// `tauri build` describes its target in these variables, also when it is the host.
const platform = process.env.TAURI_ENV_PLATFORM ?? host;
const triple = process.env.TAURI_ENV_TARGET_TRIPLE;
const cross = platform !== host && triple;

const args = ["build", "--release", "-p", "backaxis-server", "--bin", "backaxis-engine"];
if (cross) args.push("--target", triple);
const { status } = spawnSync("cargo", args, { cwd: root, stdio: "inherit" });
if (status !== 0) process.exit(status ?? 1);

const file = platform === "windows" ? "backaxis-engine.exe" : "backaxis-engine";
const built = join(root, "target", ...(cross ? [triple] : []), "release", file);
copyFileSync(built, join(root, "src-tauri", "engine", file));
console.log(`Copied ${built} to src-tauri/engine`);

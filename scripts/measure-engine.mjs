#!/usr/bin/env node
// Measures an engine executable, of this version or of the Python ones: start-up, idle memory and a
// grid search of 441 combinations over the demo data.
//   node scripts/measure-engine.mjs "%LOCALAPPDATA%\BackAxis\engine\backaxis-engine.exe"
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const exe = process.argv[2];
if (!exe) {
  console.error("Usage: node scripts/measure-engine.mjs <path of backaxis-engine>");
  process.exit(1);
}
const port = 18765;
const url = `http://127.0.0.1:${port}`;
const dir = mkdtempSync(join(tmpdir(), "backaxis-"));
const median = (v) => v.toSorted((a, b) => a - b)[Math.floor(v.length / 2)];

async function start() {
  const begin = performance.now();
  const child = spawn(exe, ["--port", port, "--data-dir", dir], { stdio: "ignore", windowsHide: true });
  let failure;
  child.on("error", (e) => (failure = e));
  child.on("exit", (code) => (failure ??= new Error(`The engine ended with code ${code}`)));
  for (;;) {
    if (failure) throw failure;
    try {
      await fetch(`${url}/api/ping`);
      return { child, ms: performance.now() - begin };
    } catch {
      await sleep(5);
    }
  }
}

async function stop(child) {
  const ended = new Promise((resolve) => child.on("exit", resolve));
  child.kill();
  await ended;
}

/** Memory of the process in MB: working set on Windows, proportional share on Linux. */
function memory(pid) {
  if (process.platform === "win32") {
    const row = execFileSync("tasklist", ["/FI", `PID eq ${pid}`, "/FO", "CSV", "/NH"], { encoding: "utf8" });
    return Number(row.trim().split('","').at(-1).replace(/\D/g, "")) / 1024;
  }
  return Number(readFileSync(`/proc/${pid}/smaps_rollup`, "utf8").match(/^Pss:\s+(\d+)/m)[1]) / 1024;
}

async function optimize() {
  const base = { symbol: "DEMO:INDEX", timeframe: "1d", strategy: "ma_cross", start: "2010-01-01" };
  const x = { key: "fast", start: 5, stop: 45, step: 2 };
  const y = { key: "slow", start: 50, stop: 250, step: 10 };
  const begin = performance.now();
  const answer = await fetch(`${url}/api/optimize`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ base, x, y }),
  });
  if (!answer.ok) throw new Error(await answer.text());
  await answer.json();
  return performance.now() - begin;
}

try {
  const starts = [];
  for (let i = 0; i < 5; i++) {
    const { child, ms } = await start();
    starts.push(ms);
    await stop(child);
  }
  const { child } = await start();
  await sleep(3000);
  const idle = memory(child.pid);
  const searches = [];
  for (let i = 0; i < 5; i++) searches.push(await optimize());
  await stop(child);
  console.log(`Start-up     ${median(starts).toFixed(0)} ms (first ${starts[0].toFixed(0)} ms)`);
  console.log(`Idle memory  ${idle.toFixed(1)} MB`);
  console.log(`Grid search  ${median(searches).toFixed(0)} ms`);
} finally {
  rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
}

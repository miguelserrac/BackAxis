#!/usr/bin/env node
// Sync the application version across every manifest.
//   node scripts/set-version.mjs 1.2.3      (a leading "v" is accepted)
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const raw = process.argv[2];
if (!raw) {
  console.error("Usage: node scripts/set-version.mjs <version>");
  process.exit(1);
}
const version = raw.replace(/^refs\/tags\//, "").replace(/^v/, "");
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) {
  console.error(`Invalid semver: ${version}`);
  process.exit(1);
}

const edit = (rel, fn) => {
  const p = join(root, rel);
  const before = readFileSync(p, "utf8");
  const after = fn(before);
  writeFileSync(p, after);
  console.log(`${before === after ? "unchanged" : "updated  "} ${rel}`);
};

const json = (rel) =>
  edit(rel, (s) => {
    const o = JSON.parse(s);
    o.version = version;
    return JSON.stringify(o, null, 2) + "\n";
  });

json("package.json");
json("frontend/package.json");
json("src-tauri/tauri.conf.json");
edit("src-tauri/Cargo.toml", (s) => s.replace(/^version = ".*"$/m, `version = "${version}"`));
edit("backend/pyproject.toml", (s) => s.replace(/^version = ".*"$/m, `version = "${version}"`));
edit("backend/backaxis/__init__.py", (s) => s.replace(/__version__ = ".*"/, `__version__ = "${version}"`));
console.log(`Version set to ${version}`);

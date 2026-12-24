# Console executable

`node scripts/build-engine.mjs` leaves `backaxis-engine` here before each installer build, and
Tauri bundles this folder. MCP clients start that executable with `--mcp`.

Versions up to 0.7 installed the Python engine at this same path, so the clients configured
then keep working.

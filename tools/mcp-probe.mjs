// Probes MCP servers with a real initialize + tools/list handshake.
// Usage: node mcp-probe.mjs [name,name,...]
// Project path is derived from this file's location, never from the shell,
// because bash on Windows hands over MSYS paths (/c/Users/...) that Node
// cannot resolve.
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const PROJECT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const only = (process.argv[2] || "").split(",").filter(Boolean);

const init = JSON.stringify({
  jsonrpc: "2.0",
  id: 1,
  method: "initialize",
  params: {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "probe", version: "1.0.0" },
  },
});
const initialized = JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" });
const list = JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list", params: {} });

const servers = [
  { name: "filesystem", cmd: "npx", args: ["-y", "@modelcontextprotocol/server-filesystem", PROJECT] },
  { name: "sequential-thinking", cmd: "npx", args: ["-y", "@modelcontextprotocol/server-sequential-thinking"] },
  { name: "playwright", cmd: "npx", args: ["-y", "@playwright/mcp@latest"] },
  { name: "context7", cmd: "npx", args: ["-y", "@upstash/context7-mcp"] },
  { name: "design-inspiration", cmd: "node", args: [path.join(PROJECT, "tools/design-inspiration-mcp-server/dist/index.js")], env: { SERPER_API_KEY: "probe-placeholder" } },
  { name: "git", cmd: "uvx", args: ["mcp-server-git", "--repository", PROJECT] },
  { name: "exa", cmd: "npx", args: ["-y", "exa-mcp-server"], env: { EXA_API_KEY: "probe-placeholder" } },
  { name: "sentry", cmd: "npx", args: ["-y", "@sentry/mcp-server@latest"] },
  { name: "firecrawl", cmd: "npx", args: ["-y", "firecrawl-mcp"], env: { FIRECRAWL_API_KEY: "probe-placeholder" } },
  { name: "dribbble", cmd: "npx", args: ["-y", "dribbblemcp"] },
].filter((s) => only.length === 0 || only.includes(s.name));

function probe({ name, cmd, args, env }) {
  return new Promise((resolve) => {
    const started = Date.now();
    let child;
    // Windows needs the .cmd shim; shell:false keeps each arg as its own argv
    // entry so "NANOBEATS 2.0" is not split on the space.
    const realCmd = process.platform === "win32" && cmd === "npx" ? "npx.cmd" : cmd;

    const finish = (result) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try { child?.kill("SIGKILL"); } catch {}
      resolve({ name, ms: Date.now() - started, ...result });
    };
    let done = false;
    let timer;

    try {
      child = spawn(realCmd, args, {
        cwd: PROJECT,
        shell: false,
        env: { ...process.env, ...(env || {}) },
        windowsHide: true,
      });
    } catch (e) {
      return resolve({ name, ms: Date.now() - started, ok: false, reason: `spawn threw: ${e.message}`, tools: [] });
    }

    let out = "";
    let err = "";
    timer = setTimeout(() => finish({ ok: false, reason: "timeout 60s", tools: [], err: err.slice(-400) }), 60_000);

    child.stdout.on("data", (d) => {
      out += d.toString();
      if (out.includes('"id":2') || out.includes('"result"')) {
        const tools = [...out.matchAll(/"name"\s*:\s*"([a-z0-9_\-]+)"/gi)].map((m) => m[1]);
        finish({ ok: true, tools: [...new Set(tools)].slice(0, 40) });
      }
    });
    child.stderr.on("data", (d) => { err += d.toString(); });
    child.on("error", (e) => finish({ ok: false, reason: `spawn error: ${e.message}`, tools: [] }));
    child.on("exit", (code) => finish({ ok: false, reason: `exited with code ${code}`, tools: [], err: err.slice(-500) }));

    child.stdin.on("error", () => {});
    try { child.stdin.write(init + "\n"); } catch {}
    setTimeout(() => { try { child.stdin.write(initialized + "\n" + list + "\n"); } catch {} }, 2000);
  });
}

process.on("unhandledRejection", (e) => console.error("unhandled:", e));
console.log(`project: ${PROJECT}\nprobing: ${servers.map((s) => s.name).join(", ")}\n`);

const results = [];
for (const s of servers) {
  const r = await probe(s);
  results.push(r);
  const tools = r.ok ? r.tools.join(", ") : `${r.reason}${r.err ? " | " + r.err.replace(/\s+/g, " ").slice(0, 300) : ""}`;
  console.log(`${r.ok ? "OK  " : "FAIL"} ${s.name.padEnd(22)} ${String(r.ms).padStart(6)}ms  ${tools}`);
}
const ok = results.filter((r) => r.ok).map((r) => r.name);
console.log(`\nWORKING (${ok.length}/${servers.length}): ${ok.join(", ") || "none"}`);

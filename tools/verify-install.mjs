// Verifies the install: mcp.json parses, every stdio server in it answers a
// tools/list handshake, every skill has valid frontmatter.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const PROJECT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const only = (process.argv[2] || "").split(",").filter(Boolean);

// ---- mcp.json ---------------------------------------------------------------
const cfg = JSON.parse(fs.readFileSync(path.join(PROJECT, "mcp.json"), "utf8"));
const servers = Object.entries(cfg.mcpServers);
console.log(`mcp.json parsed: ${servers.length} servers -> ${servers.map(([k]) => k).join(", ")}\n`);

const init = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "verify", version: "1" } } });
const inited = JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" });
const list = JSON.stringify({ jsonrpc: "2.0", id: 2, method: "tools/list", params: {} });

function probeStdio(name, def) {
  return new Promise((resolve) => {
    const started = Date.now();
    let child, done = false, timer;
    const finish = (r) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try { child?.kill("SIGKILL"); } catch {}
      resolve({ name, ms: Date.now() - started, ...r });
    };
    try {
      child = spawn(def.command, def.args || [], {
        cwd: PROJECT,
        // NO_SHELL=1 probes with exact argv (shell:false). Clients that launch
        // shell-style concatenate args and split "NANOBEATS 2.0" on the space.
        shell: process.platform === "win32" && process.env.NO_SHELL !== "1",
        env: { ...process.env, ...(def.env || {}) },
        windowsHide: true,
      });
    } catch (e) {
      return resolve({ name, ms: 0, ok: false, reason: e.message });
    }
    let out = "", err = "";
    timer = setTimeout(() => finish({ ok: false, reason: "timeout 75s", err: err.slice(-300) }), 75_000);
    child.stdout.on("data", (d) => {
      out += d;
      if (out.includes('"id":2') || out.includes('"result"')) {
        const names = [...out.matchAll(/"name"\s*:\s*"([a-zA-Z0-9_\-]+)"/g)].map((m) => m[1]);
        finish({ ok: true, tools: [...new Set(names)].slice(0, 50) });
      }
    });
    child.stderr.on("data", (d) => { err += d; });
    child.on("error", (e) => finish({ ok: false, reason: e.message }));
    child.on("exit", (c) => finish({ ok: false, reason: `exit ${c}`, err: err.slice(-300) }));
    child.stdin.on("error", () => {});
    child.stdin.write(init + "\n");
    setTimeout(() => { try { child.stdin.write(inited + "\n" + list + "\n"); } catch {} }, 2500);
  });
}

const results = [];
for (const [name, def] of servers) {
  if (only.length && !only.includes(name)) continue;
  if (def.url) {
    results.push({ name, ok: null, ms: 0, reason: "remote (not probed here)" });
    console.log(`REMOTE ${name.padEnd(22)} ${def.url}`);
    continue;
  }
  const r = await probeStdio(name, def);
  results.push(r);
  console.log(`${r.ok ? "OK    " : "FAIL  "} ${name.padEnd(22)} ${String(r.ms).padStart(6)}ms  ${r.ok ? r.tools.join(", ") : r.reason + (r.err ? " | " + r.err.replace(/\s+/g, " ").slice(0, 200) : "")}`);
}

// ---- skills -----------------------------------------------------------------
const skillsDir = path.join(PROJECT, ".agents/skills");
let bad = 0;
for (const entry of fs.readdirSync(skillsDir)) {
  const file = path.join(skillsDir, entry, "SKILL.md");
  if (!fs.existsSync(file)) { console.log(`SKILL FAIL ${entry}: no SKILL.md`); bad++; continue; }
  const src = fs.readFileSync(file, "utf8");
  const fm = src.match(/^---\r?\n([\s\S]*?)\r?\n---/);
  const name = fm && /\bname:\s*(.+)/.exec(fm[1])?.[1]?.trim();
  const desc = fm && /\bdescription:\s*(.+)/.exec(fm[1])?.[1]?.trim();
  const ok = Boolean(fm && name && desc && name === entry && desc.length > 40);
  if (!ok) bad++;
  console.log(`${ok ? "OK    " : "FAIL  "} skill ${entry.padEnd(24)} name="${name || "?"}" desc=${desc ? desc.length : 0}ch`);
}
console.log(`\nservers ok: ${results.filter((r) => r.ok).length}/${results.filter((r) => r.ok !== null).length} stdio probed, ${results.filter((r) => r.ok === null).length} remote`);
console.log(`skills: ${fs.readdirSync(skillsDir).length - bad}/${fs.readdirSync(skillsDir).length} valid`);

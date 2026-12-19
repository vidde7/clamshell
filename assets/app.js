const state = {
  token: new URLSearchParams(location.search).get("token") || "",
  history: [], // { cpu, mem, swap, rx, tx, cores, ts }
  maxSamples: 60,
  hoverIdx: null,
  term: null,
  termWs: null,
  currentDir: "",
  loadedProfile: null,
};

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

function esc(v) {
  return String(v ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function toast(msg) {
  const el = $("#toast");
  el.textContent = msg;
  el.classList.remove("hidden");
  clearTimeout(toast._t);
  toast._t = setTimeout(() => el.classList.add("hidden"), 3200);
}

async function api(path, opts = {}) {
  const headers = Object.assign({ "Content-Type": "application/json" }, opts.headers || {});
  if (state.token) headers["Authorization"] = `Bearer ${state.token}`;
  const res = await fetch(path, Object.assign({}, opts, { headers }));
  if (res.status === 401) {
    $("#login-overlay").classList.remove("hidden");
    throw new Error("Unauthorized");
  }
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.message || `HTTP ${res.status}`);
  return data;
}

function fmtBytes(b) {
  if (!b) return "0 B";
  const u = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(u.length - 1, Math.floor(Math.log(b) / Math.log(1024)));
  return `${(b / Math.pow(1024, i)).toFixed(1)} ${u[i]}`;
}

function updateModeUi(modeStatus) {
  $("#btn-mode-user").classList.toggle("active-user", modeStatus.mode === "user");
  $("#btn-mode-server").classList.toggle("active-server", modeStatus.mode === "server");
  const elev = $("#elev-badge");
  if (modeStatus.elevated) {
    elev.textContent = "Admin";
    elev.className = "tag ok";
    elev.onclick = null;
    elev.style.cursor = "default";
  } else {
    elev.textContent = window.ipc ? "Limited · Click to Elevate" : "Limited (Non-Admin)";
    elev.className = "tag warn";
    elev.style.cursor = window.ipc ? "pointer" : "default";
    elev.onclick = window.ipc ? () => window.ipc.postMessage("elevate") : null;
  }
}

function prepCanvas(canvas) {
  if (!canvas) return null;
  const dpr = window.devicePixelRatio || 1;
  const rect = canvas.getBoundingClientRect();
  if (!rect.width || !rect.height) return null;
  const w = Math.floor(rect.width * dpr);
  const h = Math.floor(rect.height * dpr);
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return { ctx, w: rect.width, h: rect.height };
}

function drawSmoothLine(ctx, pts, color, fillAlpha) {
  if (pts.length < 2) return;
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(pts[0].x, pts[0].y);
  for (let i = 1; i < pts.length; i++) {
    const xc = (pts[i - 1].x + pts[i].x) / 2;
    const yc = (pts[i - 1].y + pts[i].y) / 2;
    ctx.quadraticCurveTo(pts[i - 1].x, pts[i - 1].y, xc, yc);
  }
  ctx.lineTo(pts[pts.length - 1].x, pts[pts.length - 1].y);
  ctx.strokeStyle = color;
  ctx.lineWidth = 1.75;
  ctx.stroke();

  if (fillAlpha > 0) {
    const last = pts[pts.length - 1];
    const base = ctx.canvas.height / (window.devicePixelRatio || 1) - 20;
    ctx.lineTo(last.x, base);
    ctx.lineTo(pts[0].x, base);
    ctx.closePath();
    ctx.globalAlpha = fillAlpha;
    ctx.fillStyle = color;
    ctx.fill();
  }
  ctx.restore();
}

function drawSysChart() {
  const c = prepCanvas($("#canvas-sys"));
  if (!c) return;
  const { ctx, w, h } = c;
  const padL = 36, padR = 10, padT = 8, padB = 20;
  const pw = w - padL - padR, ph = h - padT - padB;
  ctx.clearRect(0, 0, w, h);

  ctx.font = "10.5px 'Cascadia Code', monospace";
  ctx.textAlign = "right";
  ctx.textBaseline = "middle";
  for (let p = 0; p <= 100; p += 25) {
    const y = padT + ph - (p / 100) * ph;
    ctx.strokeStyle = "#1c1c20";
    ctx.lineWidth = 1;
    ctx.beginPath(); ctx.moveTo(padL, y); ctx.lineTo(w - padR, y); ctx.stroke();
    ctx.fillStyle = "#71717a";
    ctx.fillText(`${p}%`, padL - 6, y);
  }

  const data = state.history;
  if (data.length < 2) return;
  const xFor = (i) => padL + (i / (state.maxSamples - 1)) * pw;
  const offset = state.maxSamples - data.length;
  const mapSeries = (key) => data.map((d, i) => ({
    x: xFor(offset + i),
    y: padT + ph - (Math.min(100, Math.max(0, d[key])) / 100) * ph,
  }));

  drawSmoothLine(ctx, mapSeries("swap"), "#a855f7", 0.05);
  drawSmoothLine(ctx, mapSeries("mem"), "#10b981", 0.08);
  drawSmoothLine(ctx, mapSeries("cpu"), "#3b82f6", 0.14);

  ctx.textAlign = "center";
  ctx.fillStyle = "#52525b";
  for (let s = 0; s <= 60; s += 15) {
    const x = padL + ((60 - s) / 60) * pw;
    ctx.fillText(s === 0 ? "now" : `-${s}s`, x, h - 7);
  }

  if (state.hoverIdx != null && state.hoverIdx >= 0 && state.hoverIdx < data.length) {
    const i = state.hoverIdx;
    const x = xFor(offset + i);
    ctx.strokeStyle = "rgba(255,255,255,0.22)";
    ctx.setLineDash([3, 3]);
    ctx.beginPath(); ctx.moveTo(x, padT); ctx.lineTo(x, padT + ph); ctx.stroke();
    ctx.setLineDash([]);
    const d = data[i];
    const tip = $("#tooltip-sys");
    tip.innerHTML = `CPU ${d.cpu.toFixed(1)}% · MEM ${d.mem.toFixed(1)}% · SWAP ${d.swap.toFixed(1)}%`;
    tip.style.left = `${Math.min(w - 220, Math.max(padL, x + 8))}px`;
    tip.style.top = `8px`;
    tip.classList.remove("hidden");
  }
}

function drawNetChart() {
  const c = prepCanvas($("#canvas-net"));
  if (!c) return;
  const { ctx, w, h } = c;
  const padL = 54, padR = 10, padT = 8, padB = 18;
  const pw = w - padL - padR, ph = h - padT - padB;
  ctx.clearRect(0, 0, w, h);

  const data = state.history;
  const maxVal = Math.max(1024 * 64, ...data.flatMap((d) => [d.rx, d.tx])) * 1.15;
  ctx.font = "10px 'Cascadia Code', monospace";
  ctx.textAlign = "right";
  ctx.textBaseline = "middle";
  for (let k = 0; k <= 4; k++) {
    const v = (maxVal * k) / 4;
    const y = padT + ph - (k / 4) * ph;
    ctx.strokeStyle = "#1c1c20";
    ctx.beginPath(); ctx.moveTo(padL, y); ctx.lineTo(w - padR, y); ctx.stroke();
    ctx.fillStyle = "#71717a";
    ctx.fillText(fmtBytes(v), padL - 6, y);
  }
  if (data.length < 2) return;
  const offset = state.maxSamples - data.length;
  const mapNet = (key) => data.map((d, i) => ({
    x: padL + ((offset + i) / (state.maxSamples - 1)) * pw,
    y: padT + ph - (d[key] / maxVal) * ph,
  }));
  drawSmoothLine(ctx, mapNet("tx"), "#f59e0b", 0.08);
  drawSmoothLine(ctx, mapNet("rx"), "#3b82f6", 0.14);
}

function drawHeatmap() {
  const c = prepCanvas($("#canvas-heatmap"));
  if (!c) return;
  const { ctx, w, h } = c;
  ctx.clearRect(0, 0, w, h);
  const data = state.history;
  if (!data.length || !data[0].cores?.length) return;
  const nCores = data[0].cores.length;
  const padL = 28, padT = 4, padB = 4;
  const cw = (w - padL) / state.maxSamples;
  const ch = (h - padT - padB) / nCores;
  const offset = state.maxSamples - data.length;

  ctx.font = "9.5px 'Cascadia Code', monospace";
  ctx.textAlign = "right";
  ctx.textBaseline = "middle";
  for (let row = 0; row < nCores; row++) {
    ctx.fillStyle = "#71717a";
    ctx.fillText(`C${row}`, padL - 5, padT + row * ch + ch / 2);
    for (let col = 0; col < data.length; col++) {
      const v = Math.min(100, data[col].cores[row] || 0);
      let color = "#16161a";
      if (v > 80) color = "#ef4444";
      else if (v > 55) color = "#f59e0b";
      else if (v > 25) color = "#3b82f6";
      else if (v > 5) color = "#1e3a5f";
      ctx.fillStyle = color;
      ctx.fillRect(padL + (offset + col) * cw + 0.5, padT + row * ch + 0.5, Math.max(1, cw - 1), Math.max(1, ch - 1));
    }
  }
}

function renderTelemetry(t) {
  $("#host-badge").textContent = t.hostname;
  $("#stat-cpu").textContent = `${t.cpu_total_pct.toFixed(1)}%`;
  const memPct = t.total_memory_bytes ? (t.used_memory_bytes / t.total_memory_bytes) * 100 : 0;
  const swapPct = t.total_swap_bytes ? (t.used_swap_bytes / t.total_swap_bytes) * 100 : 0;
  $("#stat-mem").textContent = `${(t.used_memory_bytes / 1e9).toFixed(1)} / ${(t.total_memory_bytes / 1e9).toFixed(1)} GB`;
  $("#stat-net").textContent = `↓${fmtBytes(t.net_rx_bytes_per_sec)}/s ↑${fmtBytes(t.net_tx_bytes_per_sec)}/s`;
  $("#stat-uptime").textContent = `Uptime ${Math.floor(t.uptime_secs / 3600)}h ${Math.floor((t.uptime_secs % 3600) / 60)}m`;
  $("#stat-os").textContent = t.os_version;
  if (t.battery) {
    const pct = t.battery.charge_pct != null ? `${t.battery.charge_pct}%` : "AC";
    $("#stat-power").textContent = `${t.battery.ac_online ? "AC" : "Battery"} · ${pct}`;
  }

  state.history.push({
    cpu: t.cpu_total_pct,
    mem: memPct,
    swap: swapPct,
    rx: t.net_rx_bytes_per_sec,
    tx: t.net_tx_bytes_per_sec,
    cores: t.cpu_cores_pct,
  });
  if (state.history.length > state.maxSamples) state.history.shift();

  drawSysChart();
  drawNetChart();
  drawHeatmap();

  $("#cores-grid").innerHTML = t.cpu_cores_pct
    .map((c, i) => `<div class="core-card"><div class="core-row"><span>C${i}</span><span>${c.toFixed(0)}%</span></div><div class="mini-bar"><div class="mini-fill" style="width:${Math.min(100, c).toFixed(0)}%"></div></div></div>`)
    .join("");
  $("#overview-disks").innerHTML = t.disks
    .map((d) => {
      const used = Math.max(0, d.total_bytes - d.available_bytes);
      const pct = d.total_bytes ? Math.min(100, (used / d.total_bytes) * 100) : 0;
      return `<div class="disk-item"><div class="disk-meta"><span>${esc(d.mount_point)}</span><span>${fmtBytes(d.available_bytes)} free / ${fmtBytes(d.total_bytes)}</span></div><div class="mini-bar"><div class="mini-fill" style="width:${pct.toFixed(0)}%"></div></div></div>`;
    })
    .join("");
}

$("#canvas-sys").addEventListener("mousemove", (ev) => {
  const rect = ev.target.getBoundingClientRect();
  const rel = (ev.clientX - rect.left - 36) / Math.max(1, rect.width - 46);
  const slot = Math.round(rel * (state.maxSamples - 1));
  const offset = state.maxSamples - state.history.length;
  const idx = slot - offset;
  state.hoverIdx = idx >= 0 && idx < state.history.length ? idx : null;
  drawSysChart();
});
$("#canvas-sys").addEventListener("mouseleave", () => {
  state.hoverIdx = null;
  $("#tooltip-sys").classList.add("hidden");
  drawSysChart();
});

function connectTelemetryWs() {
  const proto = location.protocol === "https:" ? "wss" : "ws";
  const q = state.token ? `?token=${encodeURIComponent(state.token)}` : "";
  const ws = new WebSocket(`${proto}://${location.host}/ws/telemetry${q}`);
  ws.onmessage = (ev) => {
    const msg = JSON.parse(ev.data);
    if (msg.telemetry) renderTelemetry(msg.telemetry);
    if (msg.mode) updateModeUi(msg.mode);
  };
  ws.onclose = () => setTimeout(connectTelemetryWs, 2500);
}

async function initSession() {
  if (state.token) {
    const loginRes = await fetch("/api/auth/login", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ token: state.token }),
    });
    if (!loginRes.ok) {
      const errData = await loginRes.json().catch(() => ({}));
      throw new Error(errData.message || "Invalid token");
    }
    if (location.search.includes("token=")) {
      history.replaceState(null, "", location.pathname);
    }
  }
  const st = await api("/api/status");
  $("#login-overlay").classList.add("hidden");
  updateModeUi(st.mode);
  const port = (st.bind_addr || "127.0.0.1:8420").split(":").pop() || "8420";
  const isLocalOnly = st.bind_addr.startsWith("127.0.0.1");
  const remoteUrls = (st.local_ips || [])
    .filter((ip) => !ip.includes(":"))
    .map((ip) => `http://${ip}:${port}/mcp`);
  const primaryRemote = remoteUrls[0] || `http://<LAPTOP-IP>:${port}/mcp`;

  $("#mcp-bind").textContent = isLocalOnly ? `${st.bind_addr} (local only — change to 0.0.0.0:${port} for remote)` : st.bind_addr;
  $("#mcp-policy").textContent = st.ai_policy;
  $("#mcp-token").textContent = st.mcp_token || "--";
  $("#mcp-http-url").textContent = `${location.origin}/mcp`;
  $("#mcp-remote-urls").textContent = remoteUrls.length ? remoteUrls.join("  |  ") : "No non-loopback IPv4 detected";

  $("#mcp-remote-steps").textContent =
`# 1. Edit %APPDATA%\\clamshell\\config.toml:
bind_addr = "0.0.0.0:${port}"
# Optional: set ai_policy = "full_admin" if AI should run commands/edit files/reboot (default: "safe_actions")

# 2. Allow port ${port} in Windows Firewall (Admin PowerShell):
New-NetFirewallRule -DisplayName "Clamshell" -Direction Inbound -Protocol TCP -LocalPort ${port} -Action Allow

# 3. Restart Clamshell, then test from another device:
curl -X POST ${primaryRemote} -H "Authorization: Bearer ${st.mcp_token}" -H "Content-Type: application/json" -d "{\\"jsonrpc\\":\\"2.0\\",\\"id\\":1,\\"method\\":\\"tools/list\\"}"`;

  $("#mcp-remote-snippet").textContent = JSON.stringify({
    mcpServers: {
      "clamshell-remote": {
        url: primaryRemote,
        headers: {
          Authorization: `Bearer ${st.mcp_token}`,
        },
      },
    },
  }, null, 2);

  $("#mcp-snippet").textContent = JSON.stringify({
    mcpServers: {
      clamshell: { command: "clamshell.exe", args: ["mcp"] },
    },
  }, null, 2);
  if (st.allowed_roots?.length) state.currentDir = st.allowed_roots[0];
  connectTelemetryWs();
}

async function loadProfile() {
  const p = await api("/api/config/profile");
  state.loadedProfile = p;
  $("#prof-trim").value = p.apps_to_trim.join(", ");
  $("#prof-allow").value = p.apps_allowlist.join(", ");
  $("#prof-cpu").value = p.max_cpu_pct_ac ?? "";
  $("#prof-suspend").checked = p.suspend_instead_of_kill;
  $("#prof-never-sleep").checked = p.never_sleep_ac;
  $("#prof-lid").checked = p.lid_close_do_nothing_ac;
  $("#prof-screen-off").checked = p.screen_off_on_enter;
}

async function loadProcesses() {
  const list = await api("/api/processes");
  const q = $("#proc-search").value.toLowerCase();
  $("#proc-table tbody").innerHTML = list
    .filter((p) => !q || p.name.toLowerCase().includes(q) || String(p.pid).includes(q))
    .slice(0, 120)
    .map((p) => `<tr>
      <td>${p.pid}</td><td>${esc(p.name)}</td><td>${p.cpu_pct.toFixed(1)}%</td><td>${fmtBytes(p.memory_bytes)}</td><td>${esc(p.status)}</td>
      <td>
        <button class="btn btn-ghost" data-proc-act="suspend" data-pid="${p.pid}">Suspend</button>
        <button class="btn btn-ghost" data-proc-act="resume" data-pid="${p.pid}">Resume</button>
        <button class="btn btn-danger" data-proc-act="kill" data-pid="${p.pid}">Kill</button>
      </td></tr>`).join("");
}

$("#proc-table tbody").addEventListener("click", async (ev) => {
  const btn = ev.target.closest("[data-proc-act]");
  if (!btn) return;
  try {
    await api(`/api/processes/${btn.dataset.pid}/${btn.dataset.procAct}`, { method: "POST" });
    toast(`${btn.dataset.procAct} PID ${btn.dataset.pid}`);
    loadProcesses();
  } catch (e) { toast(e.message); }
});

async function loadServices() {
  const [svcs, tasks] = await Promise.all([api("/api/services"), api("/api/tasks")]);
  const q = $("#svc-search").value.toLowerCase();
  $("#svc-table tbody").innerHTML = svcs
    .filter((s) => !q || s.name.toLowerCase().includes(q) || s.display_name.toLowerCase().includes(q))
    .slice(0, 150)
    .map((s) => `<tr><td>${esc(s.name)}</td><td>${esc(s.display_name)}</td><td>${esc(s.state)}</td>
      <td>
        <button class="btn btn-ghost" data-svc-act="start" data-svc="${esc(s.name)}">Start</button>
        <button class="btn btn-ghost" data-svc-act="stop" data-svc="${esc(s.name)}">Stop</button>
        <button class="btn btn-ghost" data-svc-act="restart" data-svc="${esc(s.name)}">Restart</button>
      </td></tr>`).join("");
  $("#task-table tbody").innerHTML = tasks
    .map((t) => `<tr><td>${esc(t.name)}</td><td>${esc(t.state)}</td><td><button class="btn btn-ghost" data-task-run="${esc(t.name)}">Run</button></td></tr>`)
    .join("");
}

$("#svc-table tbody").addEventListener("click", async (ev) => {
  const btn = ev.target.closest("[data-svc-act]");
  if (!btn) return;
  try {
    await api(`/api/services/${encodeURIComponent(btn.dataset.svc)}/control`, {
      method: "POST",
      body: JSON.stringify({ action: btn.dataset.svcAct }),
    });
    toast(`${btn.dataset.svcAct} ${btn.dataset.svc}`);
    loadServices();
  } catch (e) { toast(e.message); }
});

$("#task-table tbody").addEventListener("click", async (ev) => {
  const btn = ev.target.closest("[data-task-run]");
  if (!btn) return;
  try {
    await api(`/api/tasks/${encodeURIComponent(btn.dataset.taskRun)}/run`, { method: "POST" });
    toast(`Triggered ${btn.dataset.taskRun}`);
  } catch (e) { toast(e.message); }
});

async function loadContainers() {
  const [d, w] = await Promise.all([api("/api/docker"), api("/api/wsl")]);
  $("#docker-list").innerHTML = !d.available
    ? `<p class="muted">Docker CLI not detected.</p>`
    : d.containers.map((c) => `<div class="core-pill" style="margin-bottom:8px;display:flex;justify-content:space-between;align-items:center">
        <span><strong>${esc(c.name)}</strong> (${esc(c.state)})</span>
        <span>
          <button class="btn btn-ghost" data-doc-act="start" data-doc="${esc(c.id)}">Start</button>
          <button class="btn btn-ghost" data-doc-act="stop" data-doc="${esc(c.id)}">Stop</button>
          <button class="btn btn-ghost" data-doc-logs="${esc(c.id)}">Logs</button>
        </span></div>`).join("");
  $("#wsl-list").innerHTML = !w.available
    ? `<p class="muted">WSL2 not detected.</p>`
    : w.distros.map((x) => `<div class="core-pill" style="margin-bottom:8px;display:flex;justify-content:space-between;align-items:center">
        <span><strong>${esc(x.name)}</strong> (${esc(x.state)})</span>
        <span>
          <button class="btn btn-ghost" data-wsl-act="start" data-wsl="${esc(x.name)}">Start</button>
          <button class="btn btn-ghost" data-wsl-act="terminate" data-wsl="${esc(x.name)}">Stop</button>
        </span></div>`).join("");
}

$("#docker-list").addEventListener("click", async (ev) => {
  const actBtn = ev.target.closest("[data-doc-act]");
  if (actBtn) {
    try {
      await api(`/api/docker/${encodeURIComponent(actBtn.dataset.doc)}/control`, {
        method: "POST",
        body: JSON.stringify({ action: actBtn.dataset.docAct }),
      });
      loadContainers();
    } catch (e) { toast(e.message); }
    return;
  }
  const logBtn = ev.target.closest("[data-doc-logs]");
  if (logBtn) {
    try {
      const r = await api(`/api/docker/${encodeURIComponent(logBtn.dataset.docLogs)}/logs?tail=80`);
      const box = $("#docker-logs-box");
      box.textContent = r.logs || "(empty)";
      box.classList.remove("hidden");
    } catch (e) { toast(e.message); }
  }
});

$("#wsl-list").addEventListener("click", async (ev) => {
  const btn = ev.target.closest("[data-wsl-act]");
  if (!btn) return;
  try {
    await api("/api/wsl/control", {
      method: "POST",
      body: JSON.stringify({ name: btn.dataset.wsl, action: btn.dataset.wslAct }),
    });
    loadContainers();
  } catch (e) { toast(e.message); }
});

async function loadDir(path) {
  const target = path || state.currentDir;
  const r = await api(`/api/files/list?path=${encodeURIComponent(target)}`);
  state.currentDir = r.path;
  $("#file-path").value = r.path;
  $("#file-table tbody").innerHTML = r.entries.map((e) => `<tr>
    <td>${e.is_dir ? "📁" : "📄"} <a href="#" data-file-open="${esc(e.path)}" data-is-dir="${e.is_dir}">${esc(e.name)}</a></td>
    <td>${e.is_dir ? "-" : fmtBytes(e.size_bytes)}</td>
    <td><button class="btn btn-danger" data-file-del="${esc(e.path)}">Del</button></td></tr>`).join("");
}

$("#file-table tbody").addEventListener("click", async (ev) => {
  const openEl = ev.target.closest("[data-file-open]");
  if (openEl) {
    ev.preventDefault();
    const p = openEl.dataset.fileOpen;
    if (openEl.dataset.isDir === "true") {
      try { await loadDir(p); } catch (e) { toast(e.message); }
    } else {
      try {
        const r = await api(`/api/files/read?path=${encodeURIComponent(p)}`);
        $("#editor-path").textContent = p;
        $("#editor-content").value = r.content;
      } catch (e) { toast(e.message); }
    }
    return;
  }
  const delEl = ev.target.closest("[data-file-del]");
  if (delEl) {
    const p = delEl.dataset.fileDel;
    if (!confirm(`Delete ${p}?`)) return;
    try {
      await api("/api/files/delete", { method: "POST", body: JSON.stringify({ path: p }) });
      loadDir(state.currentDir);
    } catch (e) { toast(e.message); }
  }
});

async function loadNetwork() {
  const [net, fw] = await Promise.all([api("/api/network"), api("/api/firewall")]);
  $("#net-adapters").innerHTML = net.adapters
    .map((a) => `<div class="core-pill" style="margin-bottom:6px">${esc(a.name)}: ${esc(a.ips.join(", ") || "no IP")}</div>`)
    .join("");
  $("#port-table tbody").innerHTML = net.listening_ports
    .map((p) => `<tr><td>${esc(p.protocol)}</td><td>${esc(p.local_addr)}</td><td>${esc(p.state)}</td><td>${p.pid}</td></tr>`)
    .join("");
  $("#fw-table tbody").innerHTML = fw
    .map((r) => `<tr><td>${esc(r.name)}</td><td>${esc(r.direction)}</td><td>${r.enabled}</td>
      <td><button class="btn btn-ghost" data-fw-name="${esc(r.name)}" data-fw-next="${!r.enabled}">${r.enabled ? "Disable" : "Enable"}</button></td></tr>`)
    .join("");
}

$("#fw-table tbody").addEventListener("click", async (ev) => {
  const btn = ev.target.closest("[data-fw-name]");
  if (!btn) return;
  try {
    await api("/api/firewall/toggle", {
      method: "POST",
      body: JSON.stringify({ name: btn.dataset.fwName, enabled: btn.dataset.fwNext === "true" }),
    });
    loadNetwork();
  } catch (e) { toast(e.message); }
});

async function loadLogs() {
  const ch = $("#log-channel").value;
  const [ev, aud] = await Promise.all([api(`/api/logs/events?channel=${ch}&limit=40`), api("/api/logs/audit?limit=60")]);
  $("#event-logs").innerHTML = ev
    .map((e) => `<div class="log-item">[${esc(e.level)}] ${esc(e.provider)}: ${esc(e.message.slice(0, 220))}</div>`)
    .join("");
  $("#audit-logs").innerHTML = aud
    .reverse()
    .map((a) => `<div class="log-item">${esc(a.timestamp)} · ${esc(a.actor)} · ${esc(a.action)} (${esc(a.detail)}) [${a.ok ? "OK" : "ERR"}]</div>`)
    .join("");
}

function sendResize() {
  if (state.term && state.termWs?.readyState === 1) {
    state.termWs.send(JSON.stringify({ type: "resize", cols: state.term.cols, rows: state.term.rows }));
  }
}

function connectTerminal() {
  if (state.termWs) state.termWs.close();
  if (!state.term) {
    state.term = new window.Terminal({ cursorBlink: true, fontSize: 13, theme: { background: "#000000" } });
    const fit = new window.FitAddon.FitAddon();
    state.term.loadAddon(fit);
    state.term.open($("#xterm-container"));
    fit.fit();
    state.term._fit = fit;
    state.term.onData((d) => state.termWs?.readyState === 1 && state.termWs.send(d));
    window.addEventListener("resize", () => {
      state.term?._fit?.fit();
      sendResize();
    });
  }
  state.term.clear();
  const proto = location.protocol === "https:" ? "wss" : "ws";
  const shell = $("#term-shell").value;
  const q = `shell=${shell}${state.token ? `&token=${encodeURIComponent(state.token)}` : ""}`;
  state.termWs = new WebSocket(`${proto}://${location.host}/ws/terminal?${q}`);
  state.termWs.onopen = () => {
    state.term?._fit?.fit();
    sendResize();
  };
  state.termWs.onmessage = (ev) => state.term.write(ev.data);
  state.termWs.onclose = () => { state.termWs = null; };
}

$$(".nav-item").forEach((btn) => {
  btn.addEventListener("click", () => {
    $$(".nav-item").forEach((b) => b.classList.remove("active"));
    $$(".tab-panel").forEach((p) => p.classList.remove("active"));
    btn.classList.add("active");
    $(`#tab-${btn.dataset.tab}`).classList.add("active");
    const t = btn.dataset.tab;
    if (t === "profiles") loadProfile().catch((e) => toast(e.message));
    if (t === "processes") loadProcesses().catch((e) => toast(e.message));
    if (t === "services") loadServices().catch((e) => toast(e.message));
    if (t === "containers") loadContainers().catch((e) => toast(e.message));
    if (t === "storage") loadDir().catch((e) => toast(e.message));
    if (t === "network") loadNetwork().catch((e) => toast(e.message));
    if (t === "logs") loadLogs().catch((e) => toast(e.message));
    if (t === "terminal" && !state.termWs) connectTerminal();
  });
});

$("#btn-mode-server").onclick = async () => {
  try { updateModeUi(await api("/api/mode", { method: "POST", body: JSON.stringify({ mode: "server" }) })); toast("Switched to SERVER MODE"); }
  catch (e) { toast(e.message); }
};
$("#btn-mode-user").onclick = async () => {
  try { updateModeUi(await api("/api/mode", { method: "POST", body: JSON.stringify({ mode: "user" }) })); toast("Switched to USER MODE"); }
  catch (e) { toast(e.message); }
};
$$("[data-power]").forEach((b) => {
  b.onclick = async () => {
    const act = b.dataset.power;
    if ((act === "reboot" || act === "shutdown") && !confirm(`Confirm ${act}?`)) return;
    try { await api(`/api/power/${act}`, { method: "POST" }); toast(`Triggered ${act}`); }
    catch (e) { toast(e.message); }
  };
});
function toggleFullscreen() {
  if (window.ipc) {
    window.ipc.postMessage("fullscreen");
  } else if (!document.fullscreenElement) {
    document.documentElement.requestFullscreen();
  } else {
    document.exitFullscreen();
  }
}
$("#btn-fullscreen").onclick = toggleFullscreen;
window.addEventListener("keydown", (ev) => {
  if (ev.key === "F11" && window.ipc) {
    ev.preventDefault();
    window.ipc.postMessage("fullscreen");
  }
});
$("#login-btn").onclick = async () => {
  state.token = $("#login-token").value.trim();
  try { await initSession(); }
  catch (e) { $("#login-error").textContent = e.message; }
};
$("#btn-save-profile").onclick = async () => {
  try {
    const splitCsv = (v) => v.split(",").map((s) => s.trim()).filter(Boolean);
    const cpu = $("#prof-cpu").value ? Number($("#prof-cpu").value) : null;
    await api("/api/config/profile", {
      method: "POST",
      body: JSON.stringify({
        apps_to_trim: splitCsv($("#prof-trim").value),
        apps_allowlist: splitCsv($("#prof-allow").value),
        suspend_instead_of_kill: $("#prof-suspend").checked,
        services_to_start: state.loadedProfile?.services_to_start || [],
        containers_to_start: state.loadedProfile?.containers_to_start || [],
        screen_off_on_enter: $("#prof-screen-off").checked,
        never_sleep_ac: $("#prof-never-sleep").checked,
        lid_close_do_nothing_ac: $("#prof-lid").checked,
        max_cpu_pct_ac: cpu,
      }),
    });
    toast("Profile saved");
  } catch (e) { toast(e.message); }
};
$("#btn-trim-now").onclick = async () => {
  try {
    const r = await api("/api/processes/trim", { method: "POST" });
    toast(`Trimmed ${r.targeted_pids.length} apps`);
    loadProcesses();
  } catch (e) { toast(e.message); }
};
$("#btn-refresh-procs").onclick = () => loadProcesses().catch((e) => toast(e.message));
$("#proc-search").oninput = () => loadProcesses().catch((e) => toast(e.message));
$("#btn-refresh-svcs").onclick = () => loadServices().catch((e) => toast(e.message));
$("#svc-search").oninput = () => loadServices().catch((e) => toast(e.message));
$("#btn-refresh-cw").onclick = () => loadContainers().catch((e) => toast(e.message));
$("#btn-wsl-shutdown").onclick = async () => {
  try {
    await api("/api/wsl/control", { method: "POST", body: JSON.stringify({ name: "", action: "shutdown_all" }) });
    loadContainers();
  } catch (e) { toast(e.message); }
};
$("#btn-file-go").onclick = () => loadDir($("#file-path").value).catch((e) => toast(e.message));
$("#btn-file-up").onclick = () => {
  const parts = state.currentDir.replace(/[\\/]+$/, "").split(/[\\/]/);
  if (parts.length > 1) { parts.pop(); loadDir(parts.join("\\") || "\\").catch((e) => toast(e.message)); }
};
$("#btn-file-save").onclick = async () => {
  try {
    const p = $("#editor-path").textContent;
    await api("/api/files/write", { method: "POST", body: JSON.stringify({ path: p, content: $("#editor-content").value }) });
    toast("File saved");
  } catch (e) { toast(e.message); }
};
$("#btn-refresh-net").onclick = () => loadNetwork().catch((e) => toast(e.message));
$("#btn-refresh-logs").onclick = () => loadLogs().catch((e) => toast(e.message));
$("#btn-term-connect").onclick = connectTerminal;

initSession().catch(() => {});

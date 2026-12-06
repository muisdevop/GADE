import { useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import { call } from "./lib/core";

export const SETTINGS_NAV = [
  { group: "Account", items: ["Profile", "General", "My Attention", "Keyboard shortcuts", "Appearance", "Voice", "Desktop pet", "Data import"] },
  { group: "Management", items: ["Task runtime", "Models", "Memory", "Computer use", "Built-in browser", "Network"] },
  { group: "Extensions", items: ["Extension management", "Agent", "Agent Team", "Hooks"] },
  { group: "Devices", items: ["Mobile", "SSH servers", "Remote devices", "Cloud"] },
  { group: "Coding", items: ["Git", "Worktrees", "Workspace index", "Code security"] },
  { group: "Other", items: ["Archived", "Experiments"] },
] as const;

export type SettingsPageId = (typeof SETTINGS_NAV)[number]["items"][number];

type Toggle = { id: string; label: string; hint: string; defaultOn: boolean };

const COMPUTER_USE_TOGGLES: Toggle[] = [
  { id: "cu-screen", label: "Screen perception", hint: "Let the agent read the front window before it acts.", defaultOn: false },
  { id: "cu-click", label: "Mouse and keyboard", hint: "Allow clicks and typing in desktop apps. Asks first unless Full access.", defaultOn: false },
  { id: "cu-browser", label: "Prefer built-in browser", hint: "Open http links in the task browser instead of the system browser.", defaultOn: true },
  { id: "cu-confirm", label: "Confirm every desktop action", hint: "Show an in-app Acknowledge before each click or keystroke outside GADE.", defaultOn: true },
];

const GENERAL_TOGGLES: Toggle[] = [
  { id: "nt-done", label: "Turn completion notifications", hint: "Alert when an agent finishes a turn.", defaultOn: true },
  { id: "nt-perm", label: "Permission request notifications", hint: "Alert when an agent needs permission to continue.", defaultOn: true },
  { id: "nt-wait", label: "Waiting for answer notifications", hint: "Alert when an agent is waiting for your answer.", defaultOn: true },
];

function loadBool(id: string, fallback: boolean): boolean {
  try {
    const raw = localStorage.getItem(`gade.set.${id}`);
    if (raw === "1") return true;
    if (raw === "0") return false;
  } catch {
    /* ignore */
  }
  return fallback;
}

function ToggleRow({ item }: { item: Toggle }) {
  const [on, setOn] = useState(() => loadBool(item.id, item.defaultOn));
  return (
    <label className="set-row">
      <span>
        <strong>{item.label}</strong>
        <span className="meta">{item.hint}</span>
      </span>
      <input
        type="checkbox"
        checked={on}
        onChange={(e) => {
          setOn(e.target.checked);
          localStorage.setItem(`gade.set.${item.id}`, e.target.checked ? "1" : "0");
        }}
      />
    </label>
  );
}

function GitPanel() {
  const [info, setInfo] = useState<{ repo?: boolean; branch?: string; files?: { xy: string; path: string }[] } | null>(null);
  const [message, setMessage] = useState("");
  const [note, setNote] = useState("");
  const load = () => {
    void call<typeof info>("git.status")
      .then((res) => setInfo(res))
      .catch((e) => setNote(String(e)));
  };
  useEffect(load, []);
  return (
    <div className="set-card">
      <p className="muted">{info?.repo ? info.branch || "git" : "Not a git repo"} · {info?.files?.length ?? 0} change(s)</p>
      {(info?.files ?? []).slice(0, 30).map((f) => (
        <div key={f.path} className="insp-row"><code>{f.xy}</code> {f.path}</div>
      ))}
      <input value={message} onChange={(e) => setMessage(e.target.value)} placeholder="Commit message" />
      <div className="mode-gate-actions">
        <button type="button" onClick={() => void call("git.stage", { paths: (info?.files ?? []).map((f) => f.path.replace(/^\?\? /, "")) }).then(load).catch((e) => setNote(String(e)))}>Stage all</button>
        <button type="button" className="primary" disabled={!message.trim()} onClick={() => void call("git.commit", { message: message.trim() }).then(() => { setMessage(""); load(); }).catch((e) => setNote(String(e)))}>Commit</button>
        <button type="button" onClick={() => void call("git.fetch").then(() => setNote("Fetched")).catch((e) => setNote(String(e)))}>Fetch</button>
        <button type="button" onClick={() => void call("git.pull").then(() => setNote("Pulled")).catch((e) => setNote(String(e)))}>Pull</button>
        <button type="button" onClick={() => void call("git.push").then(() => setNote("Pushed")).catch((e) => setNote(String(e)))}>Push</button>
      </div>
      {note && <p className="muted">{note}</p>}
    </div>
  );
}

function MemoryPanel() {
  const [text, setText] = useState("");
  const [note, setNote] = useState("");
  useEffect(() => {
    void call<{ content?: string }>("memory.get")
      .then((res) => setText(res.content ?? ""))
      .catch((e) => setNote(String(e)));
  }, []);
  return (
    <div className="set-card">
      <p className="muted">Project memory is `.gade/memory.md`. The agent can read it.</p>
      <textarea rows={10} value={text} onChange={(e) => setText(e.target.value)} />
      <button type="button" className="primary" onClick={() => void call("memory.set", { content: text }).then(() => setNote("Saved")).catch((e) => setNote(String(e)))}>Save memory</button>
      {note && <p className="muted">{note}</p>}
    </div>
  );
}

function IndexPanel() {
  const [status, setStatus] = useState("");
  const load = () => {
    void call<Record<string, unknown>>("index.status")
      .then((res) => setStatus(JSON.stringify(res, null, 2)))
      .catch((e) => setStatus(String(e)));
  };
  useEffect(load, []);
  return (
    <div className="set-card">
      <pre className="approval-body">{status || "Loading…"}</pre>
      <button type="button" className="primary" onClick={() => void call("index.rebuild").then(() => setTimeout(load, 400)).catch((e) => setStatus(String(e)))}>Rebuild index</button>
    </div>
  );
}

function WorktreePanel() {
  const [rows, setRows] = useState<{ path: string; branch?: string }[]>([]);
  const [name, setName] = useState("");
  const [note, setNote] = useState("");
  const load = () => {
    void call<{ worktrees?: { path: string; branch?: string }[] }>("git.worktree.list")
      .then((res) => setRows(res.worktrees ?? []))
      .catch((e) => setNote(String(e)));
  };
  useEffect(load, []);
  return (
    <div className="set-card">
      <p className="muted">Worktrees isolate an agent task from the checkout you have open.</p>
      {rows.map((row) => (
        <div key={row.path} className="insp-row">{row.branch || row.path}</div>
      ))}
      <input value={name} onChange={(e) => setName(e.target.value)} placeholder="worktree name" />
      <button type="button" className="primary" disabled={!name.trim()} onClick={() => void call("git.worktree.add", { name: name.trim() }).then(() => { setName(""); load(); }).catch((e) => setNote(String(e)))}>Add worktree</button>
      {note && <p className="muted">{note}</p>}
    </div>
  );
}

function ShortcutPanel() {
  const rows = [
    ["Enter", "Send the composer message"],
    ["Shift+Enter", "New line in the composer"],
    ["Ctrl+O", "Open a workspace"],
  ];
  return (
    <div className="set-card">
      {rows.map(([key, what]) => (
        <div key={key} className="insp-row"><code>{key}</code> {what}</div>
      ))}
    </div>
  );
}

export type Automation = { id: string; title: string; prompt: string; everyMin: number; enabled: boolean; lastRun: number };

const AUTO_KEY = "gade.automations.v1";

export function loadAutomations(): Automation[] {
  try {
    const raw = localStorage.getItem(AUTO_KEY);
    const parsed = raw ? (JSON.parse(raw) as Automation[]) : [];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export function saveAutomations(rows: Automation[]) {
  localStorage.setItem(AUTO_KEY, JSON.stringify(rows));
}

export function AutomationsView({ onRun }: { onRun: (prompt: string) => void }) {
  const [rows, setRows] = useState<Automation[]>(() => loadAutomations());
  const [title, setTitle] = useState("");
  const [prompt, setPrompt] = useState("");
  const [everyMin, setEveryMin] = useState(30);
  const write = (next: Automation[]) => {
    setRows(next);
    saveAutomations(next);
  };
  return (
    <div className="area-pane">
      <h1 className="area-title">Automations</h1>
      <p className="home-sub">While GADE is open, an enabled automation sends its prompt on the interval.</p>
      <label className="field">Title<input value={title} onChange={(e) => setTitle(e.target.value)} /></label>
      <label className="field">Prompt<textarea rows={3} value={prompt} onChange={(e) => setPrompt(e.target.value)} /></label>
      <label className="field">Every minutes<input type="number" min={1} value={everyMin} onChange={(e) => setEveryMin(Number(e.target.value) || 1)} /></label>
      <button type="button" className="primary" disabled={!title.trim() || !prompt.trim()} onClick={() => { write([{ id: `auto-${Date.now()}`, title: title.trim(), prompt: prompt.trim(), everyMin, enabled: true, lastRun: 0 }, ...rows]); setTitle(""); setPrompt(""); }}>Save automation</button>
      {rows.length === 0 ? <div className="empty">No automations</div> : rows.map((row) => (
        <div key={row.id} className="change-card">
          <strong>{row.title}</strong>
          <span className="meta">every {row.everyMin} min · {row.enabled ? "on" : "paused"}</span>
          <div className="approval-actions">
            <button type="button" onClick={() => onRun(row.prompt)}>Run now</button>
            <button type="button" onClick={() => write(rows.map((r) => r.id === row.id ? { ...r, enabled: !r.enabled } : r))}>{row.enabled ? "Pause" : "Resume"}</button>
            <button type="button" onClick={() => write(rows.filter((r) => r.id !== row.id))}>Delete</button>
          </div>
        </div>
      ))}
    </div>
  );
}

export function SettingsShell({
  onBack,
  models,
  childrenModels,
  appearance,
}: {
  onBack: () => void;
  models: ReactNode;
  childrenModels?: ReactNode;
  appearance?: ReactNode;
}) {
  const [page, setPage] = useState<string>("General");
  const [query, setQuery] = useState("");
  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return SETTINGS_NAV;
    return SETTINGS_NAV.map((g) => ({
      ...g,
      items: g.items.filter((item) => item.toLowerCase().includes(q)),
    })).filter((g) => g.items.length > 0);
  }, [query]);

  return (
    <div className="settings-shell">
      <aside className="settings-nav">
        <button type="button" className="linkish" onClick={onBack}>
          ← Back to app
        </button>
        <input
          className="area-search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search settings…"
        />
        {filtered.map((group) => (
          <div key={group.group}>
            <div className="nav-section">{group.group}</div>
            {group.items.map((item) => (
              <button
                key={item}
                type="button"
                className={`nav-item${page === item ? " active" : ""}`}
                onClick={() => setPage(item)}
              >
                {item}
                {(item === "Agent" || item === "Agent Team") && <span className="beta">Beta</span>}
                {item === "Remote devices" && <span className="beta new">New</span>}
              </button>
            ))}
          </div>
        ))}
      </aside>
      <section className="settings-body">
        <h1 className="area-title">{page}</h1>
        {page === "General" && (
          <div className="set-card">
            {GENERAL_TOGGLES.map((t) => (
              <ToggleRow key={t.id} item={t} />
            ))}
          </div>
        )}
        {page === "Models" && (
          <div className="set-card">
            <p className="muted">Token Plan keys stay in the OS keystore. Pick a preset, then return to the composer.</p>
            {models}
            {childrenModels}
          </div>
        )}
        {page === "Computer use" && (
          <div className="set-card">
            <p className="muted">
              Desktop control for this machine: screenshot, click, type, and allowlisted keys. Chat blocks them. Ask every time uses Acknowledge. Full access runs them. GADE does not use a browser prompt or a typed sentence.
            </p>
            {COMPUTER_USE_TOGGLES.map((t) => (
              <ToggleRow key={t.id} item={t} />
            ))}
          </div>
        )}
        {page === "Built-in browser" && (
          <div className="set-card">
            <p className="muted">The task browser loads http(s) and localhost inside the right pane. File URLs stay blocked.</p>
            <ToggleRow
              item={{
                id: "br-localhost",
                label: "Allow localhost",
                hint: "Permit http://127.0.0.1 and http://localhost in the task browser.",
                defaultOn: true,
              }}
            />
          </div>
        )}
        {page === "Worktrees" && <WorktreePanel />}
        {page === "Workspace index" && <IndexPanel />}
        {page === "Git" && <GitPanel />}
        {page === "Memory" && <MemoryPanel />}
        {page === "Appearance" && <div className="set-card">{appearance}</div>}
        {page === "Keyboard shortcuts" && <ShortcutPanel />}
        {!["General", "Models", "Computer use", "Built-in browser", "Worktrees", "Workspace index", "Git", "Memory", "Appearance", "Keyboard shortcuts"].includes(page) && (
          <div className="set-card">
            <p className="muted">{page} is in the shell. It uses the tools already on this machine; cloud accounts and phone pairing are not connected.</p>
          </div>
        )}
      </section>
    </div>
  );
}

const ICONS = ["folder", "code", "bug", "book", "globe", "terminal", "spark", "box"];
const COLORS = ["#3dd68c", "#5b8cff", "#e6c07b", "#e05c5c", "#c084fc", "#22d3ee", "#f472b6", "#a3e635"];

export function WorkspaceModal({
  onClose,
  onCreate,
}: {
  onClose: () => void;
  onCreate: (name: string) => void;
}) {
  const [name, setName] = useState("");
  const [icon, setIcon] = useState(ICONS[0]);
  const [color, setColor] = useState(COLORS[0]);
  const [indexOn, setIndexOn] = useState(true);
  return (
    <div className="mode-gate" role="dialog" aria-labelledby="ws-title">
      <div className="mode-gate-card wide">
        <div className="mode-gate-title" id="ws-title">
          New workspace
          <button type="button" className="icon-btn" onClick={onClose} aria-label="Close">
            ×
          </button>
        </div>
        <label className="field">
          File location
          <select defaultValue="local">
            <option value="local">This computer</option>
          </select>
        </label>
        <button type="button" className="tool-tile" onClick={() => onCreate(name.trim() || "Workspace")}>
          Click to add a readable and editable folder
        </button>
        <label className="field">
          Workspace name
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="Enter a name…" />
        </label>
        <div className="field">
          Workspace icon
          <div className="swatches">
            {ICONS.map((id) => (
              <button key={id} type="button" className={icon === id ? "active" : ""} onClick={() => setIcon(id)}>
                {id.slice(0, 1).toUpperCase()}
              </button>
            ))}
          </div>
        </div>
        <div className="field">
          Workspace color
          <div className="swatches">
            {COLORS.map((c) => (
              <button
                key={c}
                type="button"
                className={color === c ? "active" : ""}
                style={{ background: c }}
                aria-label={c}
                onClick={() => setColor(c)}
              />
            ))}
          </div>
        </div>
        <label className="set-row">
          <span>
            <strong>Workspace index</strong>
            <span className="meta">Building an index gives the agent more context.</span>
          </span>
          <input type="checkbox" checked={indexOn} onChange={(e) => setIndexOn(e.target.checked)} />
        </label>
        <div className="mode-gate-actions">
          <button type="button" className="secondary" onClick={onClose}>
            Cancel
          </button>
          <button type="button" className="primary" onClick={() => onCreate(name.trim() || "Workspace")}>
            Create
          </button>
        </div>
      </div>
    </div>
  );
}

export type QuickAction = { id: string; name: string; command: string; icon: string };

export function loadActions(): QuickAction[] {
  try {
    const raw = localStorage.getItem("gade.actions.v1");
    const parsed = raw ? (JSON.parse(raw) as QuickAction[]) : [];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export function saveActions(actions: QuickAction[]) {
  localStorage.setItem("gade.actions.v1", JSON.stringify(actions));
}

export function AddActionModal({
  onClose,
  onSave,
}: {
  onClose: () => void;
  onSave: (action: QuickAction) => void;
}) {
  const [name, setName] = useState("");
  const [command, setCommand] = useState("");
  const [icon, setIcon] = useState("play");
  return (
    <div className="mode-gate" role="dialog" aria-labelledby="act-title">
      <div className="mode-gate-card">
        <div className="mode-gate-title" id="act-title">
          Add Action
          <button type="button" className="icon-btn" onClick={onClose} aria-label="Close">
            ×
          </button>
        </div>
        <p className="muted">Save common commands as quick actions and run them in this workspace terminal.</p>
        <label className="field">
          Name
          <input value={name} onChange={(e) => setName(e.target.value)} placeholder="Test" />
        </label>
        <div className="field">
          Icon
          <div className="swatches">
            {["play", "bug", "build", "test", "git", "lint"].map((id) => (
              <button key={id} type="button" className={icon === id ? "active" : ""} onClick={() => setIcon(id)}>
                {id.slice(0, 1).toUpperCase()}
              </button>
            ))}
          </div>
        </div>
        <label className="field">
          Command
          <textarea value={command} onChange={(e) => setCommand(e.target.value)} rows={3} placeholder="npm test" />
        </label>
        <div className="mode-gate-actions">
          <button type="button" className="secondary" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="primary"
            disabled={!name.trim() || !command.trim()}
            onClick={() =>
              onSave({ id: `act-${Date.now()}`, name: name.trim(), command: command.trim(), icon })
            }
          >
            Save Action
          </button>
        </div>
      </div>
    </div>
  );
}

export function Inspector({
  skills,
  reads,
  sources,
}: {
  skills: string[];
  reads: string[];
  sources: string[];
}) {
  return (
    <aside className="inspector">
      <div className="nav-section">Skills & MCP</div>
      {skills.length === 0 ? <div className="empty">None attached</div> : skills.map((s) => <div key={s} className="insp-row">{s}</div>)}
      <div className="nav-section">Artifact</div>
      <div className="empty">No artifact yet</div>
      <div className="nav-section">Web reading</div>
      {reads.length === 0 ? <div className="empty">No pages</div> : reads.slice(-6).map((s) => <div key={s} className="insp-row">{s}</div>)}
      <div className="nav-section">Source</div>
      {sources.length === 0 ? <div className="empty">No sources</div> : sources.slice(-6).map((s) => <div key={s} className="insp-row">{s}</div>)}
    </aside>
  );
}

export function TaskBrowser() {
  const [url, setUrl] = useState("");
  const [loaded, setLoaded] = useState("");
  const safe = (value: string) => {
    const trimmed = value.trim();
    if (!trimmed) return "";
    try {
      const withProto = /^https?:\/\//i.test(trimmed) ? trimmed : `http://${trimmed}`;
      const parsed = new URL(withProto);
      const host = parsed.hostname;
      const local = host === "localhost" || host === "127.0.0.1" || host.endsWith(".localhost");
      const ok = parsed.protocol === "https:" || (parsed.protocol === "http:" && local);
      return ok ? parsed.toString() : "";
    } catch {
      return "";
    }
  };
  return (
    <div className="browser-pane">
      <form
        className="search-bar"
        onSubmit={(e) => {
          e.preventDefault();
          const next = safe(url);
          setLoaded(next);
        }}
      >
        <input
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="Enter a URL, for example localhost:3000"
        />
        <button type="submit" className="primary">
          Go
        </button>
      </form>
      {loaded ? (
        <iframe title="Task browser" src={loaded} className="browser-frame" />
      ) : (
        <div className="empty-state">
          <span className="empty-title">Browse the web in this task</span>
          <p>http and https only. Localhost is allowed. Other hosts stay in https.</p>
        </div>
      )}
    </div>
  );
}

export function AccessMenu({
  mode,
  onPick,
}: {
  mode: string;
  onPick: (mode: "chat" | "review" | "semi" | "full") => void;
}) {
  const [open, setOpen] = useState(false);
  const label =
    mode === "full" ? "Full access" : mode === "semi" ? "Auto approve" : mode === "chat" ? "Chat only" : "Ask every time";
  return (
    <div className="pop">
      <button
        type="button"
        className={`composer-chip access-chip${mode === "full" ? " full" : ""}`}
        onClick={() => setOpen((v) => !v)}
      >
        {label}
      </button>
      {open && (
        <div className="pop-menu" role="menu">
          <button type="button" onClick={() => { onPick("review"); setOpen(false); }}>
            <strong>Ask every time</strong>
            <span>Always ask before commands, external edits, and internet use.</span>
          </button>
          <button type="button" onClick={() => { onPick("semi"); setOpen(false); }}>
            <strong>Auto approve</strong>
            <span>Only ask when a potential risk is detected.</span>
          </button>
          <button type="button" onClick={() => { onPick("full"); setOpen(false); }}>
            <strong>Full access</strong>
            <span>Never ask, with full access to files, terminal, and the internet.</span>
          </button>
        </div>
      )}
    </div>
  );
}

export function ContextMeter({ pct, chatChars, systemGuess }: { pct: number; chatChars: number; systemGuess: number }) {
  const [open, setOpen] = useState(false);
  const msg = Math.max(0, pct - systemGuess);
  return (
    <div className="pop">
      <button type="button" className="context-meter" onClick={() => setOpen((v) => !v)}>
        {pct}%
        <span className="bar">
          <span style={{ width: `${pct}%` }} />
        </span>
      </button>
      {open && (
        <div className="pop-menu context-pop">
          <div className="mode-gate-title">Context window {pct}%</div>
          <div className="insp-row">System prompt · {systemGuess}%</div>
          <div className="insp-row">Messages · {msg}% · {chatChars} chars</div>
          <div className="insp-row">Tools · 1%</div>
          <button type="button" className="secondary" onClick={() => setOpen(false)}>
            Compress context
          </button>
        </div>
      )}
    </div>
  );
}

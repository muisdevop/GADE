import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  call,
  CoreFault,
  faultText,
  onCoreEvent,
  openNewWindow,
  restartCore,
  type Entry,
  type EventEnvelope,
  type Opened,
  type ReadFile,
  type Written,
} from "./lib/core";
import { disposeModel, type ViewState } from "./lib/editor";
import type { KeymapMode } from "./lib/keymaps";
import { VirtualList } from "./lib/virtualList";
import {
  bumpHeatmap,
  heatmapDays,
  archiveTask,
  loadTasks,
  upsertTask,
  type SavedTask,
} from "./taskStore";
import {
  IconAttention,
  IconAuto,
  IconExt,
  IconFiles,
  IconHome,
  IconMic,
  IconPaperclip,
  IconPlus,
  IconReview,
  IconSearch,
  IconSend,
  IconSettings,
} from "./icons";
import {
  AccessMenu,
  AddActionModal,
  AutomationsView,
  ContextMeter,
  Inspector,
  MessageBody,
  ModelMenu,
  SettingsShell,
  TaskBrowser,
  WorkspaceModal,
  loadActions,
  loadAutomations,
  saveActions,
  saveAutomations,
  type QuickAction,
} from "./qoderPanels";

const CodeEditor = lazy(() => import("./lib/editor"));

type ShellArea =
  | "home"
  | "task"
  | "search"
  | "attention"
  | "automations"
  | "extensions"
  | "settings"
  | "rewards"
  | "invite";

type Status = { kind: "idle" | "ok" | "error" | "busy"; text: string };

type Tab = {
  path: string;
  content: string;
  hash: string;
  dirty: boolean;
  viewState?: ViewState;
};

type Conflict = { path: string; mine: string; disk: string; diskHash: string };

type FlatRow = { entry: Entry; depth: number };

type SearchHit = { path: string; line: number; column: number; preview: string };
type AutonomyMode = "chat" | "review" | "semi" | "full";
type Proposal = {
  id: string;
  path: string;
  base_hash: string;
  content: string;
  status: string;
};
type Hunk = {
  index: number;
  old_start: number;
  old_count: number;
  new_start: number;
  new_count: number;
  old_text: string;
  new_text: string;
};
type ChatLink = { kind: string; path?: string; line?: number; tool?: string; id?: string };
type ChatMsg = {
  role: string;
  content: string;
  meta?: { links?: ChatLink[] };
};
type Approval = {
  id: string;
  tool: string;
  risk: string;
  payload: { command?: string; [k: string]: unknown };
  status: string;
};
const DIRECT_ACK = "I understand commands run unsandboxed";
type Problem = { path: string; line: number; col: number; kind: string; message: string };
type Jump = { path: string; line: number; column: number; nonce: number };
type SymbolHit = { path: string; name: string; kind: string; start_line: number; end_line: number };
type Preset = {
  id: string;
  label: string;
  family: string;
  default_endpoint: string;
  default_model: string;
  auth?: string;
  secret_name?: string;
};

/** Shown before providers.list returns, and if that call fails. Matches core builtins. */
const QWEN_FALLBACK: Preset[] = [
  {
    id: "qwencloud",
    label: "Qwen",
    family: "openai",
    default_endpoint: "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
    default_model: "qwen3.7-plus",
    auth: "bearer",
    secret_name: "provider-qwencloud",
  },
  {
    id: "qwencloud-anthropic",
    label: "Qwen Anthropic",
    family: "anthropic",
    default_endpoint: "https://token-plan.maas.qwencloudapi.com/apps/anthropic",
    default_model: "qwen3.7-plus",
    auth: "x-api-key",
    secret_name: "provider-qwencloud",
  },
];

function RewardsPanel() {
  const [text, setText] = useState("Loading rewards…");
  useEffect(() => {
    void call<{ points?: number; turns?: number }>("rewards.status")
      .then((res) => setText(`${res.points ?? 0} points from ${res.turns ?? 0} turns. 10 points per message you send.`))
      .catch((e) => setText(faultText(e)));
  }, []);
  return (
    <div className="area-pane">
      <h1 className="area-title">Rewards</h1>
      <p className="home-sub">{text}</p>
    </div>
  );
}

function InvitePanel() {
  const [rows, setRows] = useState<{ code?: string }[]>([]);
  const [note, setNote] = useState("");
  const load = () => {
    void call<{ invites?: { code?: string }[] }>("invite.list")
      .then((res) => setRows(res.invites ?? []))
      .catch((e) => setNote(faultText(e)));
  };
  useEffect(load, []);
  return (
    <div className="area-pane">
      <h1 className="area-title">Invite friends</h1>
      <p className="home-sub">A code is written into this workspace at .gade/invites.json. Share the code. It does not create an account.</p>
      <button
        type="button"
        className="primary"
        onClick={() => {
          void call<{ code?: string }>("invite.create")
            .then(async (res) => {
              if (res.code) await navigator.clipboard.writeText(res.code).catch(() => undefined);
              setNote(res.code ? `Created ${res.code}` : "Created");
              load();
            })
            .catch((e) => setNote(faultText(e)));
        }}
      >
        Create invite
      </button>
      {rows.map((row) => (
        <div key={row.code} className="insp-row">{row.code}</div>
      ))}
      {note && <p className="muted">{note}</p>}
    </div>
  );
}

function presetActionLabel(preset: Preset): string {
  if (preset.id === "qwencloud") return "Save Qwen";
  if (preset.id === "qwencloud-anthropic") return "Save Qwen (Anthropic)";
  return preset.label;
}

/** Keep in step with `secrets::looks_like_error_secret`. */
const BAD_API_KEY_MESSAGE =
  "This text is an error message from a previous failed save. Paste the real Qwen Token Plan key and click Save Qwen.";

function apiKeyLooksLikeError(key: string): boolean {
  const value = key.trim();
  if (!value) return false;
  const upper = value.toUpperCase();
  const markers = [
    "NO_IPC",
    "TAURI IPC",
    "PROVIDER:",
    "INVALID HEADER",
    "BAD HEADER",
    "PROVIDER HTTP ERROR",
    "CORE CALL FAILED",
    "IS NOT AVAILABLE",
  ];
  if (markers.some((marker) => upper.includes(marker))) return true;
  const prefixes = [
    "SECRETS:",
    "SECRETS/",
    "BAD_KEY:",
    "NO_SECRET:",
    "NO_PROVIDER:",
    "BAD_PARAMS:",
    "BAD_RESPONSE:",
    "UNKNOWN:",
  ];
  if (prefixes.some((prefix) => upper.startsWith(prefix))) return true;
  return !/^[\x21-\x7e]+$/.test(value);
}

function providerKeyAttention(status: Status): boolean {
  if (status.kind !== "error") return false;
  return (
    status.text.includes("BAD_KEY") ||
    status.text.includes("Save Qwen") ||
    status.text.includes("API key") ||
    status.text.includes("Qwen key")
  );
}

type DockTab = "review" | "problems" | "terminal" | "git";
type AgentPhase = "idle" | "running" | "paused" | "waiting";

function appendStatus(prev: ChatMsg[], content: string): ChatMsg[] {
  const last = prev[prev.length - 1];
  if (last?.role === "status" && last.content === content) return prev;
  return [...prev, { role: "status", content }];
}

function baseName(path: string): string {
  const parts = path.split(/[/\\]/);
  return parts[parts.length - 1] || path;
}

function approvalCommand(approval: Approval): string {
  const command = approval.payload?.command;
  if (typeof command === "string" && command.trim()) return command;
  return JSON.stringify(approval.payload ?? {}, null, 2);
}

function hunkLines(text: string): string[] {
  if (!text) return [];
  const parts = text.split("\n");
  if (parts.length > 0 && parts[parts.length - 1] === "") parts.pop();
  return parts;
}

function ProviderChrome({
  configured,
  providerId,
  forceOpen,
  children,
}: {
  configured: boolean;
  providerId: string | null;
  forceOpen: boolean;
  children: ReactNode;
}) {
  if (!configured) {
    return (
      <div className="provider-box">
        <div className="provider-head">Qwen API key</div>
        {children}
      </div>
    );
  }
  return (
    <details className="provider-box" open={forceOpen ? true : undefined}>
      <summary>Provider · {providerId}</summary>
      {children}
    </details>
  );
}

function flattenTree(
  tree: Record<string, Entry[]>,
  path: string,
  depth: number,
  out: FlatRow[],
): void {
  for (const entry of tree[path] ?? []) {
    out.push({ entry, depth });
    if (entry.is_dir && tree[entry.path]) {
      flattenTree(tree, entry.path, depth + 1, out);
    }
  }
}

export default function App() {
  const [root, setRoot] = useState<string | null>(null);
  const [tree, setTree] = useState<Record<string, Entry[]>>({});
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [active, setActive] = useState<string | null>(null);
  const [status, setStatus] = useState<Status>({ kind: "idle", text: "Ready" });
  const [recent, setRecent] = useState<string[]>([]);
  const [keymap, setKeymap] = useState<KeymapMode>("default");
  const [minimap, setMinimap] = useState(true);
  const [events, setEvents] = useState<EventEnvelope[]>([]);
  const [lastSeq, setLastSeq] = useState(0);
  const [searchQuery, setSearchQuery] = useState("");
  const [searchHits, setSearchHits] = useState<SearchHit[]>([]);
  const [searchOpen, setSearchOpen] = useState(false);
  const [conflict, setConflict] = useState<Conflict | null>(null);
  const [tooLarge, setTooLarge] = useState<string | null>(null);
  const [mode, setMode] = useState<AutonomyMode>("chat");
  const [chat, setChat] = useState<ChatMsg[]>([]);
  const [chatInput, setChatInput] = useState("");
  const [proposals, setProposals] = useState<Proposal[]>([]);
  const [proposalHunks, setProposalHunks] = useState<Record<string, Hunk[]>>({});
  const [approvals, setApprovals] = useState<Approval[]>([]);
  const [agentOpen, setAgentOpen] = useState(true);
  const [rightPane, setRightPane] = useState<
    "review" | "files" | "editor" | "tools" | "browser" | "computer" | null
  >(null);
  const [shot, setShot] = useState<string | null>(null);
  const [clickX, setClickX] = useState("200");
  const [clickY, setClickY] = useState("200");
  const [typeText, setTypeText] = useState("");
  const [fileFilter, setFileFilter] = useState("");
  const [commitMsg, setCommitMsg] = useState("");
  const [forceHome, setForceHome] = useState(false);
  const [shellArea, setShellArea] = useState<ShellArea>("home");
  const [savedTasks, setSavedTasks] = useState<SavedTask[]>(() => loadTasks());
  const [profileName, setProfileName] = useState(() => localStorage.getItem("gade.profile.name") ?? "");
  const [petOn, setPetOn] = useState(() => localStorage.getItem("gade.set.desktop-pet") === "1");
  const [activeTaskId, setActiveTaskId] = useState<string | null>(null);
  const [heatCells, setHeatCells] = useState(() => heatmapDays());
  const [taskSearch, setTaskSearch] = useState("");
  const [modeGate, setModeGate] = useState<AutonomyMode | null>(null);
  const [wsModal, setWsModal] = useState(false);
  const [actionModal, setActionModal] = useState(false);
  const [actions, setActions] = useState<QuickAction[]>(() => loadActions());
  const [accountOpen, setAccountOpen] = useState(false);
  const [settingsPage, setSettingsPage] = useState("General");
  const [openWith, setOpenWith] = useState(false);
  const [moreTools, setMoreTools] = useState(false);
  const [coreDown, setCoreDown] = useState(false);
  const [execTier, setExecTier] = useState("direct");
  const [worktrees, setWorktrees] = useState<{ path: string; branch?: string }[]>([]);
  const [boundWorktree, setBoundWorktree] = useState("");
  const [agentSession, setAgentSession] = useState("");
  const [wtName, setWtName] = useState("");
  const [termInput, setTermInput] = useState("");
  const [termOut, setTermOut] = useState("");
  const [dock, setDock] = useState<DockTab | null>(null);
  const [agentPhase, setAgentPhase] = useState<AgentPhase>("idle");
  const [reviewPick, setReviewPick] = useState<{ id: string; hunk: number } | null>(null);
  const [treeHeight, setTreeHeight] = useState(240);
  const [blamePreview, setBlamePreview] = useState<string | null>(null);
  const [providerDefault, setProviderDefault] = useState<string | null>(null);
  // Only the password input writes this. Status and fault text never go here.
  const [providerKey, setProviderKey] = useState("");
  const [providerBusy, setProviderBusy] = useState<string | null>(null);
  const [keyFault, setKeyFault] = useState<string | null>(null);
  const [gitInfo, setGitInfo] = useState<{
    repo: boolean;
    branch?: string;
    files?: { xy: string; path: string }[];
  } | null>(null);
  const [journal, setJournal] = useState<
    { id: string; path: string; actor: string; after_hash: string }[]
  >([]);
  const [problems, setProblems] = useState<Problem[]>([]);
  const [jump, setJump] = useState<Jump | null>(null);
  const [outline, setOutline] = useState<SymbolHit[]>([]);
  const [pickedSymbol, setPickedSymbol] = useState<string | null>(null);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [refs, setRefs] = useState<{ path: string; line: number; kind: string; name: string }[]>([]);

  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const activeRef = useRef(active);
  activeRef.current = active;
  const draftTimers = useRef<Record<string, number>>({});
  const treeRef = useRef<HTMLDivElement>(null);
  const denyRef = useRef<HTMLButtonElement>(null);
  const proposalCountRef = useRef(0);
  const agentPhaseRef = useRef<AgentPhase>("idle");

  const report = useCallback((e: unknown) => {
    setStatus({ kind: "error", text: faultText(e) });
  }, []);

  const saveProvider = useCallback(
    async (preset: Preset) => {
      if (providerBusy) return;
      const key = providerKey.trim();
      if (preset.auth !== "none" && !key) {
        setProviderKey("");
        setStatus({ kind: "error", text: "Paste an API key, then save." });
        return;
      }
      if (key && apiKeyLooksLikeError(key)) {
        setProviderKey("");
        setStatus({ kind: "error", text: BAD_API_KEY_MESSAGE });
        return;
      }
      const qwen = preset.id.startsWith("qwencloud");
      setProviderBusy(preset.id);
      setStatus({
        kind: "busy",
        text: qwen ? "Saving Qwen key to OS keystore…" : `Saving ${preset.label}…`,
      });
      try {
        await call("providers.configure", {
          id: preset.id,
          family: preset.family,
          endpoint: preset.default_endpoint,
          model: preset.default_model,
          ...(key ? { api_key: key } : {}),
          secret_name: preset.secret_name ?? `provider-${preset.id}`,
        });
        await call("providers.set_default", { id: preset.id });
        setProviderDefault(preset.id);
        setKeyFault(null);
        setStatus({
          kind: "ok",
          text:
            preset.id === "qwencloud-anthropic"
              ? "Qwen (Anthropic) key saved to OS keystore"
              : qwen
                ? "Qwen key saved to OS keystore"
                : `${preset.label} saved to OS keystore`,
        });
      } catch (e) {
        report(e);
      } finally {
        setProviderKey("");
        setProviderBusy(null);
      }
    },
    [providerBusy, providerKey, report],
  );

  const clearQwenKey = useCallback(async () => {
    if (providerBusy) return;
    const names = new Set<string>(["provider-qwencloud"]);
    for (const preset of presets) {
      if (preset.id.startsWith("qwencloud") && preset.secret_name) {
        names.add(preset.secret_name);
      }
    }
    setProviderBusy("clear-qwen");
    setProviderKey("");
    setStatus({ kind: "busy", text: "Removing Qwen key from OS keystore…" });
    try {
      let deleted = false;
      for (const name of names) {
        const res = await call<{ deleted: boolean }>("secrets.delete", { name });
        deleted = deleted || Boolean(res.deleted);
      }
      setKeyFault(null);
      setStatus({
        kind: "ok",
        text: deleted
          ? "Qwen key removed. Paste the Token Plan key and click Save Qwen."
          : "No Qwen key was stored. Paste the Token Plan key and click Save Qwen.",
      });
    } catch (e) {
      report(e);
    } finally {
      setProviderKey("");
      setProviderBusy(null);
    }
  }, [presets, providerBusy, report]);

  const activeTab = tabs.find((t) => t.path === active) ?? null;

  useEffect(() => {
    if (!root || !active) {
      setOutline([]);
      return;
    }
    let cancelled = false;
    void call<{ symbols: SymbolHit[] }>("index.symbols", { path: active })
      .then((res) => {
        if (!cancelled) setOutline(res.symbols ?? []);
      })
      .catch(() => {
        if (!cancelled) setOutline([]);
      });
    return () => {
      cancelled = true;
    };
  }, [root, active]);

  const flatRows = useMemo(() => {
    const out: FlatRow[] = [];
    flattenTree(tree, "", 0, out);
    return out;
  }, [tree]);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    let reported = false;
    const fail = (e: unknown) => {
      if (cancelled || reported) return;
      reported = true;
      report(e);
    };
    (async () => {
      // Each call is independent. A failed hello used to skip providers.list, so the
      // agent column had a key field and no Save Qwen button.
      try {
        const info = await call<{ name: string; version: string; protocol: number }>("hello");
        if (!cancelled) {
          setStatus({ kind: "ok", text: `${info.name} ${info.version} · protocol ${info.protocol}` });
        }
      } catch (e) {
        fail(e);
      }
      if (cancelled) return;
      try {
        const km = await call<{ mode: KeymapMode }>("keymap.get");
        if (!cancelled) setKeymap(km.mode);
      } catch (e) {
        fail(e);
      }
      if (cancelled) return;
      try {
        const rec = await call<{ workspaces: string[] }>("workspace.recent");
        if (!cancelled) setRecent(rec.workspaces ?? []);
      } catch (e) {
        fail(e);
      }
      if (cancelled) return;
      try {
        const providers = await call<{ builtins?: Preset[]; default?: string | null }>("providers.list");
        if (!cancelled) {
          setPresets(providers.builtins ?? []);
          setProviderDefault(providers.default ?? null);
          const id = providers.default ?? "qwencloud";
          try {
            const key = await call<{ present?: boolean; usable?: boolean; fault?: string }>(
              "providers.key_status",
              { id },
            );
            if (!cancelled && key.present && key.usable === false) {
              setKeyFault(key.fault ?? "error text");
              setStatus({
                kind: "error",
                text: "Stored Qwen key looks like an error. Clear it, then paste the real key.",
              });
            }
          } catch {
            /* key status is optional on older cores */
          }
        }
      } catch (e) {
        fail(e);
      }
      if (cancelled) return;
      try {
        const stop = await onCoreEvent((ev) => {
          setEvents((prev) => [...prev.slice(-200), ev]);
          setLastSeq((s) => Math.max(s, ev.seq));
          if (ev.type === "search.hit") {
            const p = ev.payload as SearchHit;
            setSearchHits((prev) => [...prev, p]);
          }
          if (ev.type === "file.changed") {
            const p = ev.payload as { path: string; hash: string; actor?: string };
            void handleExternalChange(p.path, p.hash);
          }
          if (
            ev.type === "proposal.created" ||
            ev.type === "proposal.accepted" ||
            ev.type === "proposal.rejected" ||
            ev.type === "proposal.hunk_accepted" ||
            ev.type === "proposal.hunk_rejected"
          ) {
            void refreshProposals();
          }
          if (ev.type === "approval.required" || ev.type === "approval.resolved") {
            void refreshApprovals();
            if (ev.type === "approval.required") {
              agentPhaseRef.current = "waiting";
              setAgentPhase("waiting");
              setChat((prev) => appendStatus(prev, "Waiting for approval."));
            } else {
              setAgentPhase((phase) => {
                if (phase !== "waiting") return phase;
                agentPhaseRef.current = "idle";
                return "idle";
              });
            }
          }
          if (ev.type === "core.disconnected") {
            setCoreDown(true);
            setStatus({
              kind: "error",
              text: "Core disconnected — window survived. Resume to continue.",
            });
          }
          if (ev.type === "agent.paused") {
            agentPhaseRef.current = "paused";
            setAgentPhase("paused");
            setStatus({ kind: "ok", text: "Agent paused." });
            setChat((prev) => appendStatus(prev, "Paused."));
          }
          if (ev.type === "agent.cancelled") {
            agentPhaseRef.current = "idle";
            setAgentPhase("idle");
            setStatus({ kind: "ok", text: "Agent stopped." });
            setChat((prev) => appendStatus(prev, "Stopped."));
          }
          if (ev.type === "context.compacted") {
            const p = ev.payload as { dropped?: number; stage?: string; tool_bodies_dropped?: number };
            const line =
              p.stage === "tool_bodies"
                ? `Context compacted (${p.tool_bodies_dropped ?? p.dropped ?? 0} old tool outputs dropped).`
                : `Context compacted (${p.dropped ?? 0} earlier turns summarized).`;
            setChat((prev) => appendStatus(prev, line));
          }
          if (ev.type === "diagnostics.updated") {
            const p = ev.payload as { count?: number };
            setStatus({ kind: "ok", text: `Problems · ${p.count ?? 0}` });
          }
          if (ev.type === "error.raised") {
            const p = ev.payload as { code?: string; message?: string };
            setStatus({ kind: "error", text: `${p.code ?? "error"}: ${p.message ?? ""}` });
          }
          if (ev.type === "index.ready") {
            const p = ev.payload as { symbols?: number; error?: string };
            if (p.error) setStatus({ kind: "error", text: `Index: ${p.error}` });
            else setStatus({ kind: "ok", text: `Index ready · ${p.symbols ?? 0} symbols` });
          }
          if (ev.type === "mode.changed") {
            const p = ev.payload as { to: AutonomyMode; exec_tier?: string };
            setMode(p.to);
            if (p.exec_tier) setExecTier(p.exec_tier);
          }
          if (ev.type === "agent.thinking") {
            const p = ev.payload as { delta?: string };
            const delta = p.delta;
            if (delta) {
              setChat((prev) => {
                const next = [...prev];
                const last = next[next.length - 1];
                if (last?.role === "assistant") {
                  next[next.length - 1] = { ...last, content: last.content + delta };
                } else {
                  next.push({ role: "assistant", content: delta });
                }
                return next;
              });
            }
          }
        });
        if (cancelled) stop();
        else unlisten = stop;
      } catch (e) {
        fail(e);
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [report]);

  const refreshProposals = useCallback(async () => {
    try {
      const res = await call<{ proposals: Proposal[] }>("proposal.list", { status: "pending" });
      const list = res.proposals ?? [];
      setProposals(list);
      const hunkMap: Record<string, Hunk[]> = {};
      await Promise.all(
        list.map(async (p) => {
          try {
            const h = await call<{ hunks: Hunk[] }>("proposal.hunks", { id: p.id });
            hunkMap[p.id] = h.hunks ?? [];
          } catch {
            hunkMap[p.id] = [];
          }
        }),
      );
      setProposalHunks(hunkMap);
    } catch {
      /* no workspace yet */
    }
  }, []);

  const refreshApprovals = useCallback(async () => {
    try {
      const res = await call<{ approvals: Approval[] }>("approval.list", { status: "pending" });
      setApprovals(res.approvals ?? []);
    } catch {
      /* no workspace yet */
    }
  }, []);

  const handleExternalChange = useCallback(async (path: string, hash: string) => {
    const tab = tabsRef.current.find((t) => t.path === path);
    if (!tab) return;
    if (!tab.dirty) {
      try {
        const file = await call<ReadFile>("file.read", { path });
        setTabs((prev) =>
          prev.map((t) =>
            t.path === path ? { ...t, content: file.content, hash: file.hash, dirty: false } : t,
          ),
        );
      } catch (e) {
        report(e);
      }
      return;
    }
    if (tab.hash !== hash) {
      try {
        const file = await call<ReadFile>("file.read", { path });
        setConflict({ path, mine: tab.content, disk: file.content, diskHash: file.hash });
      } catch (e) {
        report(e);
      }
    }
  }, [report]);

  const openWorkspace = useCallback(
    async (picked: string) => {
      try {
        setStatus({ kind: "busy", text: "Opening workspace" });
        const opened = await call<Opened>("workspace.open", { path: picked });
        setRoot(opened.root);
        setTree({ "": opened.entries });
        setTabs([]);
        setActive(null);
        setStatus({ kind: "ok", text: `${opened.root} · indexing in background` });
        setLastSeq(0);
        await call("events.subscribe", { last_seq: 0 });
        try {
          const m = await call<{ mode: AutonomyMode }>("mode.get");
          setMode(m.mode);
        } catch {
          setMode("chat");
        }
        const hist = await call<{ messages: ChatMsg[] }>("agent.history");
        setChat(
          (hist.messages ?? []).map((m) => ({
            role: m.role,
            content: m.content,
            meta: m.meta,
          })),
        );
        await refreshProposals();
        await refreshApprovals();
        try {
          const tier = await call<{ tier: string }>("exec.tier");
          setExecTier(tier.tier);
        } catch {
          setExecTier("direct");
        }
        try {
          const providers = await call<{ default?: string | null }>("providers.list");
          setProviderDefault(providers.default ?? null);
        } catch {
          setProviderDefault(null);
        }
        const state = await call<{ state: { tabs?: string[]; active?: string; minimap?: boolean } | null }>(
          "editor.state.load",
          { path: opened.root },
        );
        if (state.state?.tabs?.length) {
          for (const p of state.state.tabs) {
            try {
              const file = await call<ReadFile>("file.read", { path: p });
              const content = file.draft ?? file.content;
              const dirty = file.draft != null && file.draft !== file.content;
              setTabs((prev) => [
                ...prev,
                { path: file.path, content, hash: file.hash, dirty },
              ]);
            } catch {
              /* skip missing */
            }
          }
          if (state.state.active) setActive(state.state.active);
          if (typeof state.state.minimap === "boolean") setMinimap(state.state.minimap);
        }
        const rec = await call<{ workspaces: string[] }>("workspace.recent");
        setRecent(rec.workspaces ?? []);
      } catch (e) {
        report(e);
      }
    },
    [report, refreshProposals, refreshApprovals],
  );

  const applyMode = useCallback(
    async (next: AutonomyMode, opts?: { confirm?: boolean; directAck?: boolean }) => {
      try {
        const params: Record<string, unknown> = { mode: next };
        if (opts?.confirm) params.confirm = true;
        if (opts?.directAck) {
          params.direct_ack = DIRECT_ACK;
          params.confirm = true;
        }
        await call("mode.set", params);
        setMode(next);
        setModeGate(null);
        setStatus({ kind: "ok", text: `Mode · ${next}` });
      } catch (e) {
        report(e);
      }
    },
    [report],
  );

  const changeMode = useCallback(
    async (next: AutonomyMode) => {
      const rank = { chat: 0, review: 1, semi: 2, full: 3 };
      // Escalate → in-app gate (no browser prompt / no typing the ack sentence).
      if (rank[next] > rank[mode] || next === "full") {
        setModeGate(next);
        return;
      }
      await applyMode(next);
    },
    [applyMode, mode],
  );

  const sendChat = useCallback(async (override?: string) => {
    const text = (override ?? chatInput).trim();
    if (!text) return;
    if (
      agentPhaseRef.current === "running" ||
      agentPhaseRef.current === "paused" ||
      agentPhaseRef.current === "waiting"
    ) {
      return;
    }
    setChatInput("");
    setForceHome(false);
    setAgentOpen(true);
    setShellArea("task");
    const id = activeTaskId ?? `task-${Date.now()}`;
    if (!activeTaskId) setActiveTaskId(id);
    setChat((prev) => {
      const next = [...prev, { role: "user", content: text }];
      setSavedTasks(
        upsertTask({
          id,
          title: text.slice(0, 72),
          workspace: root,
          updatedAt: Date.now(),
          messages: next.map((m) => ({ role: m.role, content: m.content })),
        }),
      );
      return next;
    });
    bumpHeatmap();
    setHeatCells(heatmapDays());
    agentPhaseRef.current = "running";
    setAgentPhase("running");
    setStatus({ kind: "busy", text: "Agent running." });
    const settleRun = (next: Status) => {
      if (agentPhaseRef.current !== "running") return;
      agentPhaseRef.current = "idle";
      setAgentPhase("idle");
      setStatus(next);
    };
    try {
      const res = await call<{
        reply: string;
        proposals: { id: string; path: string }[];
        approval?: Approval | null;
        tool?: { denied?: boolean; stdout?: string };
        provider?: string;
        links?: { kind: string; path?: string; tool?: string; id?: string }[];
      }>("agent.send", {
        text,
        ...(boundWorktree
          ? { worktree: boundWorktree, session: agentSession || undefined }
          : {}),
      });
      setChat((prev) => {
        const next = [...prev];
        const last = next[next.length - 1];
        const msg: ChatMsg = {
          role: "assistant",
          content: res.reply,
          meta: res.links ? { links: res.links } : undefined,
        };
        // Streaming may have already filled an assistant bubble via agent.thinking.
        if (last?.role === "assistant") {
          next[next.length - 1] = { ...last, ...msg };
        } else {
          next.push(msg);
        }
        return next;
      });
      await refreshProposals();
      await refreshApprovals();
      if (res.approval) {
        agentPhaseRef.current = "waiting";
        setAgentPhase("waiting");
        setChat((prev) => appendStatus(prev, "Waiting for approval."));
        setStatus({ kind: "ok", text: `Approval required · ${res.approval.tool}` });
      } else if (res.tool?.denied) {
        settleRun({ kind: "error", text: "Tool denied in this mode" });
      } else if (res.provider) {
        settleRun({ kind: "ok", text: `Agent · ${res.provider}` });
      } else {
        settleRun({ kind: "ok", text: `Agent · ${res.proposals?.length ?? 0} proposal(s)` });
      }
    } catch (e) {
      if (agentPhaseRef.current === "running") {
        agentPhaseRef.current = "idle";
        setAgentPhase("idle");
      }
      report(e);
    }
  }, [
    activeTaskId,
    agentSession,
    boundWorktree,
    chatInput,
    refreshApprovals,
    refreshProposals,
    report,
    root,
  ]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing = target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable);
      if (typing) return;
      if (event.ctrlKey && event.altKey && event.key.toLowerCase() === "e") {
        event.preventDefault();
        setRightPane("files");
      } else if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === "j") {
        event.preventDefault();
        setDock("terminal");
      } else if (event.ctrlKey && !event.shiftKey && event.key.toLowerCase() === "t") {
        event.preventDefault();
        setRightPane("browser");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    const sync = () => {
      setProfileName(localStorage.getItem("gade.profile.name") ?? "");
      setPetOn(localStorage.getItem("gade.set.desktop-pet") === "1");
      setSavedTasks(loadTasks());
    };
    window.addEventListener("gade-settings", sync);
    return () => window.removeEventListener("gade-settings", sync);
  }, []);

  useEffect(() => {
    const timer = window.setInterval(() => {
      if (agentPhaseRef.current !== "idle") return;
      const rows = loadAutomations();
      const due = rows.find((row) => row.enabled && Date.now() - row.lastRun >= row.everyMin * 60_000);
      if (!due) return;
      saveAutomations(rows.map((row) => (row.id === due.id ? { ...row, lastRun: Date.now() } : row)));
      void sendChat(due.prompt);
    }, 20_000);
    return () => window.clearInterval(timer);
  }, [sendChat]);

  const runTerminal = useCallback(async () => {
    const command = termInput.trim();
    if (!command || !root) return;
    try {
      const res = await call<{
        stdout?: string;
        stderr?: string;
        exit_code?: number | null;
        timed_out?: boolean;
        pty?: boolean;
        pending_approval?: Approval;
      }>("terminal.run", { command, pty: true });
      if (res.pending_approval) {
        await refreshApprovals();
        agentPhaseRef.current = "waiting";
        setAgentPhase("waiting");
        setChat((prev) => appendStatus(prev, "Waiting for approval."));
        setStatus({ kind: "ok", text: `Terminal needs approval · ${res.pending_approval.tool}` });
        return;
      }
      const chunk = [
        `$ ${command}`,
        res.stdout?.trimEnd() || "",
        res.stderr?.trimEnd() || "",
        res.timed_out ? "(timed out)" : `exit ${res.exit_code ?? "?"}`,
        "",
      ].join("\n");
      setTermOut((prev) => (prev + chunk).slice(-8000));
      setTermInput("");
    } catch (e) {
      report(e);
    }
  }, [refreshApprovals, report, root, termInput]);

  const resolveApproval = useCallback(
    async (id: string, decision: "allow" | "deny" | "allow_turn") => {
      try {
        const res = await call<{
          result?: {
            stdout?: string;
            timed_out?: boolean;
            preview_bmp_base64?: string;
            path?: string;
            clicked?: boolean;
            typed?: number;
            key?: string;
          };
        }>("approval.resolve", { id, decision });
        await refreshApprovals();
        if (agentPhaseRef.current === "waiting") {
          agentPhaseRef.current = "idle";
          setAgentPhase("idle");
        }
        if (decision === "deny") {
          setStatus({ kind: "ok", text: "Approval denied" });
        } else {
          if (res.result?.preview_bmp_base64) {
            setShot(res.result.preview_bmp_base64);
            setRightPane("computer");
          }
          const out =
            res.result?.stdout?.trim() ||
            (res.result?.clicked ? "clicked" : "") ||
            (res.result?.typed ? `typed ${res.result.typed}` : "") ||
            res.result?.key ||
            res.result?.path ||
            "done";
          setChat((prev) => [...prev, { role: "assistant", content: `${decision}: ${out}` }]);
          setStatus({ kind: "ok", text: `Approval ${decision}` });
        }
      } catch (e) {
        report(e);
      }
    },
    [refreshApprovals, report],
  );

  const acceptProposal = useCallback(
    async (id: string) => {
      try {
        await call("proposal.accept", { id });
        await refreshProposals();
        setStatus({ kind: "ok", text: "Proposal accepted" });
      } catch (e) {
        report(e);
      }
    },
    [refreshProposals, report],
  );

  const rejectProposal = useCallback(
    async (id: string) => {
      try {
        await call("proposal.reject", { id });
        await refreshProposals();
      } catch (e) {
        report(e);
      }
    },
    [refreshProposals, report],
  );

  const acceptHunk = useCallback(
    async (id: string, hunk: number) => {
      try {
        await call("proposal.accept_hunk", { id, hunk });
        await refreshProposals();
        setStatus({ kind: "ok", text: `Accepted hunk ${hunk}` });
      } catch (e) {
        report(e);
      }
    },
    [refreshProposals, report],
  );

  const rejectHunk = useCallback(
    async (id: string, hunk: number) => {
      try {
        await call("proposal.reject_hunk", { id, hunk });
        await refreshProposals();
        setStatus({ kind: "ok", text: `Rejected hunk ${hunk} · disk unchanged` });
      } catch (e) {
        report(e);
      }
    },
    [refreshProposals, report],
  );

  const resumeAfterCoreDeath = useCallback(async () => {
    try {
      setStatus({ kind: "busy", text: "Restarting core…" });
      await restartCore();
      setCoreDown(false);
      if (root) {
        await openWorkspace(root);
        try {
          const restored = await call<{ mode?: AutonomyMode; messages?: ChatMsg[] }>("session.restore");
          if (restored.mode) setMode(restored.mode);
          if (restored.messages) {
            setChat(
              restored.messages.map((m) => ({
                role: m.role,
                content: m.content,
                meta: m.meta,
              })),
            );
          }
          await refreshProposals();
          await refreshApprovals();
          setStatus({ kind: "ok", text: "Session restored" });
        } catch {
          setStatus({ kind: "ok", text: "Session resumed" });
        }
      } else {
        setStatus({ kind: "ok", text: "Core restarted" });
      }
    } catch (e) {
      report(e);
    }
  }, [openWorkspace, refreshApprovals, refreshProposals, report, root]);

  const openFolder = useCallback(async () => {
    const picked = await openDialog({ directory: true, multiple: false, title: "Open a workspace" });
    if (typeof picked !== "string") return;
    await openWorkspace(picked);
  }, [openWorkspace]);

  const createFolder = useCallback(async () => {
    const picked = await openDialog({ directory: true, multiple: false, title: "Create workspace here" });
    if (typeof picked !== "string") return;
    try {
      const opened = await call<Opened>("workspace.create", { path: picked });
      setRoot(opened.root);
      setTree({ "": opened.entries });
      setTabs([]);
      setActive(null);
      setStatus({ kind: "ok", text: `${opened.root} · indexing in background` });
    } catch (e) {
      report(e);
    }
  }, [report]);

  const persistEditorState = useCallback(async () => {
    if (!root) return;
    try {
      await call("editor.state.save", {
        tabs: tabsRef.current.map((t) => t.path),
        active: activeRef.current,
        minimap,
      });
    } catch {
      /* best effort */
    }
  }, [root, minimap]);

  useEffect(() => {
    void persistEditorState();
  }, [tabs, active, persistEditorState]);

  const toggleDir = useCallback(
    async (entry: Entry) => {
      if (tree[entry.path]) {
        setTree((prev) => {
          const next = { ...prev };
          delete next[entry.path];
          return next;
        });
        return;
      }
      try {
        const listing = await call<{ entries: Entry[] }>("dir.list", { path: entry.path });
        setTree((prev) => ({ ...prev, [entry.path]: listing.entries }));
      } catch (e) {
        report(e);
      }
    },
    [tree, report],
  );

  const openFile = useCallback(
    async (entry: Entry) => {
      try {
        setTooLarge(null);
        setStatus({ kind: "busy", text: `Reading ${entry.path}` });
        const file = await call<ReadFile>("file.read", { path: entry.path });
        const content = file.draft ?? file.content;
        const dirty = file.draft != null && file.draft !== file.content;
        setTabs((prev) => {
          if (prev.some((t) => t.path === file.path)) return prev;
          return [...prev, { path: file.path, content, hash: file.hash, dirty }];
        });
        setActive(file.path);
        setRightPane("editor");
        setForceHome(false);
        setStatus({ kind: "ok", text: `Opened ${baseName(file.path)}` });
      } catch (e) {
        if (e instanceof CoreFault && e.code === "TOO_LARGE") {
          setTooLarge(entry.path);
          setStatus({ kind: "error", text: e.message });
        } else {
          report(e);
        }
      }
    },
    [report],
  );

  const scheduleDraft = useCallback((path: string, content: string) => {
    window.clearTimeout(draftTimers.current[path]);
    draftTimers.current[path] = window.setTimeout(() => {
      void call("draft.save", { path, content }).catch(() => undefined);
    }, 400);
  }, []);

  const save = useCallback(async () => {
    const tab = tabsRef.current.find((t) => t.path === activeRef.current);
    if (!tab) return;
    try {
      setStatus({ kind: "busy", text: "Saving" });
      const written = await call<Written>("file.write", {
        path: tab.path,
        content: tab.content,
        expected_hash: tab.hash,
        idem: `user-save:${tab.path}:${Date.now()}`,
      });
      setTabs((prev) =>
        prev.map((t) =>
          t.path === tab.path ? { ...t, hash: written.hash, dirty: false } : t,
        ),
      );
      await call("draft.clear", { path: tab.path });
      setStatus({ kind: "ok", text: `Saved ${written.bytes} bytes · ${written.hash.slice(0, 15)}` });
    } catch (e) {
      if (e instanceof CoreFault && e.code === "CONFLICT") {
        setStatus({ kind: "error", text: e.message });
      } else {
        report(e);
      }
    }
  }, [report]);

  const closeTab = useCallback(
    (path: string) => {
      disposeModel(path);
      setTabs((prev) => {
        const next = prev.filter((t) => t.path !== path);
        if (activeRef.current === path) {
          setActive(next[next.length - 1]?.path ?? null);
        }
        return next;
      });
      void call("draft.clear", { path }).catch(() => undefined);
    },
    [],
  );

  const runSearch = useCallback(async () => {
    if (!searchQuery.trim()) return;
    setSearchHits([]);
    setSearchOpen(true);
    try {
      await call("search.start", { query: searchQuery, case_sensitive: false });
    } catch (e) {
      report(e);
    }
  }, [searchQuery, report]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const mod = event.ctrlKey || event.metaKey;
      if (mod && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void save();
      }
      if (mod && event.key.toLowerCase() === "o") {
        event.preventDefault();
        void openFolder();
      }
      if (mod && event.key.toLowerCase() === "f" && event.shiftKey) {
        event.preventDefault();
        setSearchOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [save, openFolder]);

  useEffect(() => {
    const el = treeRef.current;
    if (!el) return;
    const apply = () => setTreeHeight(Math.max(80, Math.floor(el.clientHeight)));
    apply();
    const observer = new ResizeObserver(apply);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (proposals.length > proposalCountRef.current) {
      setDock("review");
      setRightPane("review");
      setForceHome(false);
    }
    proposalCountRef.current = proposals.length;
  }, [proposals.length]);

  useEffect(() => {
    if (proposals.length === 0) {
      setReviewPick(null);
      return;
    }
    setReviewPick((cur) => {
      if (cur && proposals.some((p) => p.id === cur.id)) {
        const hunks = proposalHunks[cur.id] ?? [];
        if (hunks.length === 0 || hunks.some((h) => h.index === cur.hunk)) return cur;
        return { id: cur.id, hunk: hunks[0].index };
      }
      const first = proposals[0];
      const hunk = (proposalHunks[first.id] ?? [])[0];
      return { id: first.id, hunk: hunk?.index ?? 0 };
    });
  }, [proposals, proposalHunks]);

  const pendingApprovalId = approvals[0]?.id ?? null;
  useEffect(() => {
    if (!pendingApprovalId) return;
    const handle = window.requestAnimationFrame(() => denyRef.current?.focus());
    return () => window.cancelAnimationFrame(handle);
  }, [pendingApprovalId]);

  const loadProblems = useCallback(async () => {
    if (!root) return;
    try {
      setStatus({ kind: "busy", text: "Running diagnostics…" });
      const res = await call<{ diagnostics: Problem[] }>("diagnostics.run");
      setProblems(res.diagnostics ?? []);
      setStatus({ kind: "ok", text: `Problems · ${res.diagnostics?.length ?? 0}` });
    } catch (e) {
      try {
        const listed = await call<{ diagnostics: Problem[] }>("diagnostics.list");
        setProblems(listed.diagnostics ?? []);
      } catch {
        /* keep prior */
      }
      report(e);
    }
  }, [report, root]);

  const loadGit = useCallback(async () => {
    if (!root) return;
    try {
      const res = await call<{
        repo: boolean;
        branch?: string;
        files?: { xy: string; path: string }[];
      }>("git.status");
      setGitInfo(res);
      setBlamePreview(null);
      setStatus({
        kind: "ok",
        text: res.repo
          ? `git ${res.branch ?? "?"} · ${res.files?.length ?? 0} change(s)`
          : "Not a git repo",
      });
    } catch (e) {
      report(e);
    }
  }, [report, root]);

  const loadJournal = useCallback(async () => {
    if (!root) return;
    try {
      const res = await call<{
        entries: { id: string; path: string; actor: string; after_hash: string }[];
      }>("journal.list");
      setJournal(res.entries ?? []);
    } catch (e) {
      report(e);
    }
  }, [report, root]);

  const loadWorktrees = useCallback(async () => {
    if (!root) return;
    try {
      const res = await call<{ worktrees?: { path: string; branch?: string }[] }>("git.worktree.list");
      setWorktrees(res.worktrees ?? []);
    } catch (e) {
      report(e);
    }
  }, [report, root]);

  const bindWorktree = useCallback(
    async (path: string) => {
      if (!path) {
        setBoundWorktree("");
        setAgentSession("");
        setStatus({ kind: "ok", text: "Agent is on the workspace" });
        return;
      }
      try {
        const created = await call<{ session: string }>("session.create", {
          kind: "agent",
          worktree: path,
        });
        await call("session.bind", { session: created.session, worktree: path });
        setAgentSession(created.session);
        setBoundWorktree(path);
        setStatus({ kind: "ok", text: "Agent session bound to worktree" });
      } catch (e) {
        report(e);
      }
    },
    [report],
  );

  const addWorktree = useCallback(async () => {
    const name = wtName.trim();
    if (!name || !root) return;
    try {
      const added = await call<{ path: string }>("git.worktree.add", { name });
      setWtName("");
      await loadWorktrees();
      await bindWorktree(added.path);
    } catch (e) {
      report(e);
    }
  }, [bindWorktree, loadWorktrees, root, wtName]);

  const removeWorktree = useCallback(
    async (path: string) => {
      try {
        await call("git.worktree.remove", { path, force: false });
        if (boundWorktree === path) {
          setBoundWorktree("");
          setAgentSession("");
        }
        await loadWorktrees();
        setStatus({ kind: "ok", text: "Worktree removed" });
      } catch (e) {
        report(e);
      }
    },
    [boundWorktree, loadWorktrees, report],
  );

  const toggleDock = useCallback(
    (tab: DockTab) => {
      const opening = dock !== tab;
      setDock(opening ? tab : null);
      if (!opening) return;
      if (tab === "problems") void loadProblems();
      if (tab === "git") {
        void loadGit();
        void loadWorktrees();
      }
    },
    [dock, loadGit, loadProblems, loadWorktrees],
  );

  useEffect(() => {
    if (!root) {
      setWorktrees([]);
      setBoundWorktree("");
      setAgentSession("");
      return;
    }
    void loadWorktrees();
  }, [loadWorktrees, root]);

  const jumpTo = useCallback(
    (path: string, line: number, column = 1) => {
      void (async () => {
        await openFile({ name: baseName(path), path, is_dir: false });
        setJump({ path, line, column, nonce: Date.now() });
      })();
    },
    [openFile],
  );

  const pauseAgent = useCallback(async () => {
    try {
      const r = await call<{ within_ms?: number }>("agent.pause");
      agentPhaseRef.current = "paused";
      setAgentPhase("paused");
      setStatus({
        kind: "ok",
        text: `Agent paused${r.within_ms != null ? ` · ${r.within_ms}ms` : ""}`,
      });
      setChat((prev) => appendStatus(prev, "Paused."));
    } catch (e) {
      report(e);
    }
  }, [report]);

  const stopAgent = useCallback(async () => {
    try {
      await call("agent.cancel");
      agentPhaseRef.current = "idle";
      setAgentPhase("idle");
      setStatus({ kind: "ok", text: "Agent stopped." });
      setChat((prev) => appendStatus(prev, "Stopped."));
    } catch (e) {
      report(e);
    }
  }, [report]);

  const revertActiveFile = useCallback(async () => {
    if (!active) return;
    try {
      const dirty = tabsRef.current.find((t) => t.path === active)?.dirty ? [active] : [];
      const res = await call<{ restored: string[]; skipped: { path?: string; reason?: string }[] }>(
        "file.revert",
        { path: active, dirty_paths: dirty },
      );
      if ((res.skipped ?? []).some((row) => row.reason === "dirty_user_edit")) {
        setStatus({ kind: "ok", text: `Skipped ${active} (unsaved edits).` });
        return;
      }
      setStatus({
        kind: "ok",
        text: res.restored.length > 0 ? `Reverted ${active}` : `Skipped ${active}`,
      });
      const file = await call<ReadFile>("file.read", { path: active });
      setTabs((prev) =>
        prev.map((t) =>
          t.path === active ? { ...t, content: file.content, hash: file.hash, dirty: false } : t,
        ),
      );
    } catch (e) {
      report(e);
    }
  }, [active, report]);

  const revertSessionFiles = useCallback(async () => {
    try {
      const dirty = tabsRef.current.filter((t) => t.dirty).map((t) => t.path);
      const res = await call<{ restored: string[]; skipped: { path?: string; reason?: string }[] }>(
        "session.revert",
        { dirty_paths: dirty },
      );
      const skipped = res.skipped ?? [];
      const names = skipped
        .map((row) => row.path)
        .filter((path): path is string => Boolean(path))
        .join(", ");
      setStatus({
        kind: "ok",
        text: skipped.length
          ? `Reverted ${res.restored.length}. Skipped dirty edits: ${names}`
          : `Reverted ${res.restored.length} file(s).`,
      });
      for (const path of res.restored ?? []) {
        const file = await call<ReadFile>("file.read", { path });
        setTabs((prev) =>
          prev.map((t) =>
            t.path === path && !t.dirty
              ? { ...t, content: file.content, hash: file.hash, dirty: false }
              : t,
          ),
        );
      }
    } catch (e) {
      report(e);
    }
  }, [report]);

  const setKeymapMode = useCallback(async (mode: KeymapMode) => {
    setKeymap(mode);
    try {
      await call("keymap.set", { mode });
    } catch (e) {
      report(e);
    }
  }, [report]);

  const revertJournalPath = useCallback(async (path: string) => {
    try {
      await call("file.revert", { path });
      const res = await call<{
        entries: { id: string; path: string; actor: string; after_hash: string }[];
      }>("journal.list");
      setJournal(res.entries ?? []);
      setStatus({ kind: "ok", text: `Reverted ${path}` });
    } catch (e) {
      report(e);
    }
  }, [report]);

  const pickedProposal = proposals.find((p) => p.id === reviewPick?.id) ?? null;
  const pickedHunks = pickedProposal ? (proposalHunks[pickedProposal.id] ?? []) : [];
  const pickedHunk = pickedHunks.find((h) => h.index === reviewPick?.hunk) ?? pickedHunks[0] ?? null;
  const pickedHunkPos = pickedHunk ? pickedHunks.findIndex((h) => h.index === pickedHunk.index) : -1;

  const phaseLabel =
    agentPhase === "running"
      ? "Running"
      : agentPhase === "paused"
        ? "Paused"
        : agentPhase === "waiting"
          ? "Waiting"
          : "Idle";
  const managedWorktrees = worktrees.filter((row) => row.path.replace(/\\/g, "/").includes("/.gade/worktrees/"));
  void providerKeyAttention;
  void lastSeq;
  void searchOpen;
  void agentOpen;
  void blamePreview;
  void keyFault;
  void journal;
  void outline;
  void pickedSymbol;
  void setPickedSymbol;
  void refs;
  void setRefs;
  void removeWorktree;
  void revertJournalPath;
  void pickedHunkPos;
  void execTier;
  void problems;
  void openNewWindow;
  const shellHome = shellArea === "home" || (forceHome && shellArea === "task" && chat.length === 0);
  const showReview = rightPane != null;
  const taskTitle =
    chat.find((m) => m.role === "user")?.content?.slice(0, 72) ||
    (root ? baseName(root) : "New task");
  const attentionCount = approvals.length + proposals.filter((p) => p.status === "pending").length;
  const filteredTasks = savedTasks.filter((t) => {
    const q = taskSearch.trim().toLowerCase();
    if (!q) return true;
    return (
      t.title.toLowerCase().includes(q) ||
      (t.workspace ?? "").toLowerCase().includes(q) ||
      t.messages.some((m) => m.content.toLowerCase().includes(q))
    );
  });
  const startNewTask = () => {
    setChat([]);
    setChatInput("");
    setForceHome(true);
    setActiveTaskId(null);
    setApprovals([]);
    setAgentPhase("idle");
    agentPhaseRef.current = "idle";
    setShellArea("home");
    setRightPane(null);
    setStatus({ kind: "idle", text: "New task" });
  };

  const openSavedTask = (task: SavedTask) => {
    setActiveTaskId(task.id);
    setChat(task.messages.map((m) => ({ role: m.role, content: m.content })));
    setForceHome(false);
    setShellArea("task");
    setAgentOpen(true);
    if (task.workspace && task.workspace !== root) {
      void openWorkspace(task.workspace);
    }
  };

  const contextPct = Math.min(
    99,
    Math.round((chat.reduce((n, m) => n + m.content.length, 0) + chatInput.length) / 80),
  );

  const modelOptions = (presets.length > 0 ? presets : QWEN_FALLBACK).slice().sort(
    (a, b) => Number(!a.id.startsWith("qwencloud")) - Number(!b.id.startsWith("qwencloud")),
  );

  const composer = (
    <div className="composer-bar q-composer">
      <div className="composer-input-row">
        <button
          type="button"
          className="icon-btn"
          title="Add context"
          onClick={() => setRightPane("files")}
        >
          <IconPaperclip />
        </button>
        <textarea
          value={chatInput}
          onChange={(e) => setChatInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void sendChat();
            }
          }}
          placeholder="Press and hold the mouse to dictate text"
          rows={3}
        />
        <button
          type="button"
          className="icon-btn"
          title="Dictate"
          onClick={() => {
            if (localStorage.getItem("gade.set.voice") === "0") {
              setStatus({ kind: "error", text: "Voice input is off. Turn it on in Settings → Voice." });
              return;
            }
            const SR = (window as unknown as { webkitSpeechRecognition?: new () => {
              continuous: boolean;
              interimResults: boolean;
              onresult: ((ev: { results: { [i: number]: { [j: number]: { transcript: string } } } }) => void) | null;
              onerror: (() => void) | null;
              start: () => void;
            } }).webkitSpeechRecognition;
            if (!SR) {
              setStatus({ kind: "error", text: "Speech recognition not available in this webview." });
              return;
            }
            const rec = new SR();
            rec.continuous = false;
            rec.interimResults = false;
            rec.onresult = (ev) => {
              const said = ev.results[0]?.[0]?.transcript ?? "";
              if (said) setChatInput((prev) => (prev ? `${prev} ${said}` : said));
            };
            rec.onerror = () => setStatus({ kind: "error", text: "Voice input failed." });
            rec.start();
            setStatus({ kind: "busy", text: "Listening…" });
          }}
        >
          <IconMic />
        </button>
        {agentPhase === "running" || agentPhase === "paused" ? (
          <button type="button" className="primary stop send-fab" disabled={!root} onClick={() => void stopAgent()}>
            Stop
          </button>
        ) : (
          <button
            type="button"
            className="primary send-fab"
            onClick={() => void sendChat()}
            disabled={agentPhase === "waiting"}
            title="Send"
          >
            <IconSend />
          </button>
        )}
      </div>
      <div className="composer-meta">
        <button type="button" className="icon-btn" title="Add action" onClick={() => setActionModal(true)}>
          <IconPlus />
        </button>
        <AccessMenu mode={mode} onPick={(next) => void changeMode(next)} />
        <span className="composer-spacer" />
        <ModelMenu
          options={modelOptions.map((p) => ({ id: p.id, label: p.label, model: p.default_model }))}
          value={providerDefault ?? ""}
          onManage={() => {
            setSettingsPage("Models");
            setShellArea("settings");
          }}
          onPick={(id) => {
            void (async () => {
              try {
                await call("providers.set_default", { id });
                setProviderDefault(id);
                setStatus({ kind: "ok", text: `Model · ${id}` });
              } catch (err) {
                report(err);
              }
            })();
          }}
        />
        {agentPhase === "running" && (
          <button type="button" className="secondary" disabled={!root} onClick={() => void pauseAgent()}>
            Pause
          </button>
        )}
      </div>
      <div className="composer-foot">
        <label className="local-check">
          <input type="checkbox" checked={!boundWorktree} readOnly />
          <select
            aria-label="Execution location"
            value={boundWorktree}
            onChange={(e) => void bindWorktree(e.target.value)}
            disabled={!root}
          >
            <option value="">Local</option>
            {managedWorktrees.map((row) => (
              <option key={row.path} value={row.path}>
                {row.branch || baseName(row.path)}
              </option>
            ))}
          </select>
        </label>
        <ContextMeter
          pct={contextPct}
          chatChars={chat.reduce((n, m) => n + m.content.length, 0)}
          systemGuess={8}
          onCompress={() => {
            void (async () => {
              try {
                const res = await call<{ messages?: number }>("context.compact", {});
                setStatus({
                  kind: "ok",
                  text: `Context checked · ${res.messages ?? 0} messages kept`,
                });
              } catch (e) {
                report(e);
              }
            })();
          }}
        />
      </div>
    </div>
  );

  const openOutside = async (kind: "explorer" | "wt") => {
    if (!root) {
      setStatus({ kind: "error", text: "Open a workspace first." });
      return;
    }
    const quoted = root.replaceAll('"', "");
    const command = kind === "explorer" ? `explorer "${quoted}"` : `wt -d "${quoted}"`;
    try {
      const res = await call<{ pending_approval?: { id: string } }>("terminal.run", { command, pty: false });
      if (res.pending_approval) {
        await refreshApprovals();
        setStatus({ kind: "ok", text: "Opening that app needs Acknowledge" });
      } else {
        setStatus({ kind: "ok", text: kind === "explorer" ? "Opened File Explorer" : "Opened Windows Terminal" });
      }
    } catch (e) {
      report(e);
    }
  };

  return (
    <div className={`app with-nav${showReview ? " with-review" : ""}`}>
      <nav className="rail" aria-label="GADE dock">
        <button
          type="button"
          className={`rail-btn${shellArea === "home" ? " active" : ""}`}
          title="Home"
          onClick={() => {
            setShellArea("home");
            setForceHome(true);
          }}
        >
          <IconHome />
        </button>
        <button type="button" className="rail-btn" title="New task" onClick={startNewTask}>
          <IconPlus />
        </button>
        <button
          type="button"
          className={`rail-btn${shellArea === "search" ? " active" : ""}`}
          title="Search"
          onClick={() => setShellArea("search")}
        >
          <IconSearch />
        </button>
        <button
          type="button"
          className={`rail-btn${shellArea === "attention" ? " active" : ""}`}
          title="My Attention"
          onClick={() => setShellArea("attention")}
        >
          <IconAttention />
          {attentionCount > 0 ? <span className="rail-badge">{attentionCount}</span> : null}
        </button>
        <button
          type="button"
          className={`rail-btn${shellArea === "automations" ? " active" : ""}`}
          title="Automations"
          onClick={() => setShellArea("automations")}
        >
          <IconAuto />
        </button>
        <button
          type="button"
          className={`rail-btn${shellArea === "extensions" ? " active" : ""}`}
          title="Extensions"
          onClick={() => setShellArea("extensions")}
        >
          <IconExt />
        </button>
        <div className="rail-spacer" />
        <button
          type="button"
          className={`rail-btn${rightPane === "tools" || rightPane === "files" ? " active" : ""}`}
          title="Tools"
          onClick={() => setRightPane((p) => (p === "tools" ? null : "tools"))}
        >
          <IconFiles />
        </button>
        <button
          type="button"
          className={`rail-btn${rightPane === "review" ? " active" : ""}`}
          title="Review"
          onClick={() => setRightPane((p) => (p === "review" ? null : "review"))}
        >
          <IconReview />
        </button>
        <button
          type="button"
          className={`rail-btn${shellArea === "settings" ? " active" : ""}`}
          title="Settings"
          onClick={() => setAccountOpen((v) => !v)}
        >
          <IconSettings />
        </button>
      </nav>

      <aside className="nav">
        <div className="nav-actions">
          <button type="button" onClick={startNewTask}>
            + New Task
          </button>
          <button type="button" onClick={() => setShellArea("automations")}>
            Automations
          </button>
          <button type="button" onClick={() => setShellArea("search")}>
            Search
          </button>
        </div>
        <div className="nav-section">Workspaces</div>
        <div className="nav-list">
          {root ? (
            <button type="button" className="nav-item active" onClick={() => setRightPane("files")}>
              <span className="ws-dot" aria-hidden />
              {baseName(root)}
              <span className="meta">{boundWorktree ? `worktree · ${baseName(boundWorktree)}` : "Local"}</span>
            </button>
          ) : (
            <div className="empty">
              No workspace.{" "}
              <button type="button" className="linkish" onClick={() => void openFolder()}>
                Open folder
              </button>
            </div>
          )}
          {recent
            .filter((p) => p !== root)
            .slice(0, 5)
            .map((p) => (
              <button key={p} type="button" className="nav-item" onClick={() => void openWorkspace(p)}>
                {baseName(p)}
                <span className="meta">{p}</span>
              </button>
            ))}
        </div>
        <div className="nav-section">Recent tasks</div>
        <div className="nav-list">
          {savedTasks.length === 0 ? (
            <div className="empty">No tasks yet :)</div>
          ) : (
            savedTasks.slice(0, 12).map((t) => (
              <button
                key={t.id}
                type="button"
                className={`nav-item${activeTaskId === t.id ? " active" : ""}`}
                onClick={() => openSavedTask(t)}
              >
                {t.title}
                <span className="meta">
                  {t.workspace ? baseName(t.workspace) : "no workspace"} ·{" "}
                  {new Date(t.updatedAt).toLocaleString()}
                </span>
              </button>
            ))
          )}
        </div>
      </aside>

      <main className="stage">
        {shellArea === "search" && (
          <div className="area-pane">
            <h1 className="area-title">Search</h1>
            <input
              className="area-search"
              value={taskSearch}
              onChange={(e) => setTaskSearch(e.target.value)}
              placeholder="Search task titles and messages"
              autoFocus
            />
            <div className="nav-list">
              {filteredTasks.length === 0 ? (
                <div className="empty">No matching tasks</div>
              ) : (
                filteredTasks.map((t) => (
                  <button key={t.id} type="button" className="nav-item" onClick={() => openSavedTask(t)}>
                    {t.title}
                    <span className="meta">
                      {t.workspace ? baseName(t.workspace) : "no workspace"} ·{" "}
                      {new Date(t.updatedAt).toLocaleString()}
                    </span>
                  </button>
                ))
              )}
            </div>
            <div className="area-split">
              <h2 className="area-sub">Codebase search</h2>
              <div className="search-bar">
                <input
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="FTS query"
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void runSearch();
                  }}
                />
                <button type="button" onClick={() => void runSearch()} disabled={!root}>
                  Search files
                </button>
              </div>
              {searchHits.map((h, i) => (
                <button
                  key={`${h.path}:${h.line}:${i}`}
                  type="button"
                  className="search-hit"
                  onClick={() => {
                    jumpTo(h.path, h.line, h.column);
                    setRightPane("editor");
                  }}
                >
                  <span className="hit-path">
                    {h.path}:{h.line}
                  </span>
                  <span className="hit-preview">{h.preview}</span>
                </button>
              ))}
            </div>
          </div>
        )}

        {shellArea === "attention" && (
          <div className="area-pane">
            <h1 className="area-title">My Attention</h1>
            <p className="home-sub">Approvals, pending reviews, and waiting agent turns.</p>
            {approvals.length === 0 && proposals.length === 0 && agentPhase !== "waiting" ? (
              <div className="empty-state">
                <span className="empty-title">Inbox clear</span>
                <p>Nothing needs you right now.</p>
              </div>
            ) : (
              <div className="attention-list">
                {approvals.map((a) => (
                  <div key={a.id} className="change-card">
                    <div className="approval-title">
                      Approval · {a.tool} · {a.risk}
                    </div>
                    <pre className="approval-body">{approvalCommand(a)}</pre>
                    <div className="approval-actions">
                      <button type="button" onClick={() => void resolveApproval(a.id, "allow")}>
                        Allow once
                      </button>
                      <button type="button" onClick={() => void resolveApproval(a.id, "allow_turn")}>
                        Allow for turn
                      </button>
                      <button type="button" className="secondary" onClick={() => void resolveApproval(a.id, "deny")}>
                        Deny
                      </button>
                    </div>
                  </div>
                ))}
                {proposals.map((p) => (
                  <div key={p.id} className="change-card">
                    <div>Review · {p.path}</div>
                    <button
                      type="button"
                      className="primary"
                      onClick={() => {
                        setReviewPick({ id: p.id, hunk: 0 });
                        setRightPane("review");
                        setShellArea("task");
                      }}
                    >
                      Open review
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {shellArea === "automations" && <AutomationsView onRun={(prompt) => void sendChat(prompt)} />}

        {shellArea === "extensions" && (
          <div className="area-pane">
            <h1 className="area-title">Extensions</h1>
            <div className="ext-grid">
              <div className="change-card">
                <strong>Skills</strong>
                <p className="muted">Reusable agent instructions</p>
              </div>
              <div className="change-card">
                <strong>Plugins</strong>
                <p className="muted">UI and tool packs</p>
              </div>
              <div className="change-card">
                <strong>Connectors</strong>
                <p className="muted">MCP / external tools</p>
              </div>
              <div className="change-card">
                <strong>Repo memory</strong>
                <p className="muted">`.gade/memory.md` — edit it under Settings → Memory.</p>
              </div>
              <div className="change-card">
                <strong>Workspace index</strong>
                <p className="muted">Symbols and search. Rebuild under Settings → Workspace index.</p>
              </div>
            </div>
          </div>
        )}

        {shellArea === "rewards" && (
          <RewardsPanel />
        )}
        {shellArea === "invite" && (
          <InvitePanel />
        )}

        {shellArea === "settings" && (
          <SettingsShell
            initialPage={settingsPage}
            onBack={() => setShellArea(chat.length ? "task" : "home")}
            models={
              <ProviderChrome configured={false} providerId={providerDefault} forceOpen>
                <input
                  type="password"
                  value={providerKey}
                  onChange={(e) => setProviderKey(e.target.value)}
                  placeholder="Token Plan key (sk-sp-…)"
                  aria-label="Qwen API key"
                  autoComplete="off"
                  spellCheck={false}
                  disabled={providerBusy !== null}
                />
                <div className="provider-actions">
                  {modelOptions.map((preset) => (
                    <button
                      key={preset.id}
                      type="button"
                      disabled={providerBusy !== null}
                      onClick={() => void saveProvider(preset)}
                    >
                      {providerBusy === preset.id ? "Saving…" : presetActionLabel(preset)}
                    </button>
                  ))}
                  <button type="button" disabled={providerBusy !== null} onClick={() => void clearQwenKey()}>
                    {providerBusy === "clear-qwen" ? "Clearing…" : "Clear Qwen key"}
                  </button>
                </div>
              </ProviderChrome>
            }
            appearance={
              <>
                <label className="more-field">
                  Keymap{" "}
                  <select value={keymap} onChange={(e) => void setKeymapMode(e.target.value as KeymapMode)}>
                    <option value="default">Default</option>
                    <option value="vim">Vim</option>
                    <option value="emacs">Emacs</option>
                  </select>
                </label>
                <label className="minimap-tog">
                  <input type="checkbox" checked={minimap} onChange={(e) => setMinimap(e.target.checked)} /> Minimap
                </label>
              </>
            }
          />
        )}

        {(shellArea === "home" || shellArea === "task") && shellHome && (
          <div className="home">
            <div className="home-mark">{profileName || "GADE"}</div>
            <h1 className="home-title">Beyond coding</h1>
            <p className="home-sub">What should we build?</p>
            <div className="home-composer">{composer}</div>
            <div className="heatmap-wrap">
              <div className="heatmap-label">Sessions</div>
              <div className="heatmap" aria-label="Activity heatmap">
                {heatCells.map((c) => (
                  <span
                    key={c.date}
                    className={`heat-cell heat-${Math.min(4, c.count)}`}
                    title={`${c.date}: ${c.count}`}
                  />
                ))}
              </div>
            </div>
          </div>
        )}

        {(shellArea === "home" || shellArea === "task") && !shellHome && (
          <div className="task">
            <div className="task-head">
              <span className="task-title">{taskTitle}</span>
              <span className={`phase phase-${agentPhase}`}>{phaseLabel}</span>
              <span className="top-spacer" />
              <div className="pop">
                <button type="button" className="icon-btn" title="Open with" onClick={() => setOpenWith((v) => !v)}>
                  Folder
                </button>
                {openWith && (
                  <div className="pop-menu open-with">
                    <button type="button" onClick={() => { setOpenWith(false); void openOutside("explorer"); }}>File Explorer</button>
                    <button type="button" onClick={() => { setOpenWith(false); setRightPane("editor"); }}>Editor</button>
                    <button type="button" onClick={() => { setOpenWith(false); void openOutside("wt"); }}>Windows Terminal</button>
                  </div>
                )}
              </div>
              <button
                type="button"
                className="linkish"
                onClick={() => {
                  if (activeTaskId) setSavedTasks(archiveTask(activeTaskId));
                  startNewTask();
                }}
              >
                Archive
              </button>
              <span className="top-context">
                {root ? baseName(root) : "No workspace"}
                {boundWorktree ? ` · ${baseName(boundWorktree)}` : " · Local"}
              </span>
            </div>
            <div className="task-split">
            <div className="transcript">
              {chat.map((m, i) => (
                <div key={i} className={`bubble bubble-${m.role}`}>
                  {m.role === "user" ? <div className="bubble-role">You</div> : null}
                  <div className="bubble-body">
                    <MessageBody text={m.content} />
                  </div>
                  {m.role === "assistant" && (
                    <div className="msg-actions">
                      <button
                        type="button"
                        className="linkish"
                        onClick={() => void navigator.clipboard.writeText(m.content).then(() => setStatus({ kind: "ok", text: "Copied" }))}
                      >
                        Copy
                      </button>
                    </div>
                  )}
                  {m.meta?.links && m.meta.links.length > 0 && (
                    <div className="msg-links">
                      {m.meta.links.map((l, j) =>
                        l.kind === "cite" && l.path ? (
                          <button
                            type="button"
                            key={j}
                            className="linkish"
                            onClick={() => {
                              jumpTo(l.path!, l.line ?? 1);
                              setRightPane("editor");
                            }}
                          >
                            {l.path}:{l.line ?? 1}
                          </button>
                        ) : (
                          <span key={j} className="msg-link">
                            {l.kind}
                            {l.path ? `:${l.path}` : ""}
                          </span>
                        ),
                      )}
                    </div>
                  )}
                </div>
              ))}
              {proposals.length > 0 && (
                <div className="change-card">
                  <div>Edited {proposals.length} file{proposals.length === 1 ? "" : "s"}</div>
                  {proposals.slice(0, 8).map((p) => (
                    <button
                      key={p.id}
                      type="button"
                      className="path linkish"
                      onClick={() => {
                        setReviewPick({ id: p.id, hunk: 0 });
                        setRightPane("review");
                      }}
                    >
                      {p.path}
                    </button>
                  ))}
                  <div className="approval-actions">
                    <button type="button" className="primary" onClick={() => setRightPane("review")}>
                      Review
                    </button>
                  </div>
                </div>
              )}
              {approvals.length > 0 && (
                <div className="approval-stack">
                  {approvals.map((a, i) => (
                    <div
                      key={a.id}
                      className="approval-dialog tool-card"
                      role="alertdialog"
                      aria-labelledby={`approval-${a.id}-title`}
                      aria-describedby={`approval-${a.id}-body`}
                    >
                      <div id={`approval-${a.id}-title`} className="approval-title">
                        {a.tool} · {a.risk}
                      </div>
                      <pre id={`approval-${a.id}-body`} className="approval-body">
                        {approvalCommand(a)}
                      </pre>
                      <div className="approval-actions">
                        <button type="button" onClick={() => void resolveApproval(a.id, "allow")}>
                          Allow once
                        </button>
                        <button type="button" onClick={() => void resolveApproval(a.id, "allow_turn")}>
                          Allow for turn
                        </button>
                        <button
                          type="button"
                          className="secondary"
                          autoFocus={i === 0}
                          ref={i === 0 ? denyRef : undefined}
                          onClick={() => void resolveApproval(a.id, "deny")}
                        >
                          Deny
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              )}
            </div>
            <Inspector
              skills={["gade-core"]}
              reads={chat.flatMap((m) => m.content.match(/https?:\/\/\S+/g) ?? []).slice(-8)}
              sources={proposals.map((p) => p.path)}
            />
            </div>
            {actions.length > 0 && (
              <div className="action-row">
                {actions.map((action) => (
                  <button
                    key={action.id}
                    type="button"
                    onClick={() => {
                      setTermInput(action.command);
                      setDock("terminal");
                      setStatus({ kind: "ok", text: `Action · ${action.name}` });
                    }}
                  >
                    {action.name}
                  </button>
                ))}
              </div>
            )}
            {composer}
          </div>
        )}
      </main>

      {showReview && (
        <aside className="review-pane">
          <div className="review-tabs">
            <button
              type="button"
              className={rightPane === "tools" ? "active" : ""}
              onClick={() => setRightPane("tools")}
            >
              Tools
            </button>
            <button
              type="button"
              className={rightPane === "review" ? "active" : ""}
              onClick={() => setRightPane("review")}
            >
              Review{proposals.length ? ` (${proposals.length})` : ""}
            </button>
            <button
              type="button"
              className={rightPane === "files" ? "active" : ""}
              onClick={() => setRightPane("files")}
            >
              Workspace files
            </button>
            <button
              type="button"
              className={rightPane === "browser" ? "active" : ""}
              onClick={() => setRightPane("browser")}
            >
              Browser
            </button>
            <button
              type="button"
              className={rightPane === "editor" ? "active" : ""}
              onClick={() => setRightPane("editor")}
            >
              Editor
            </button>
            <span className="top-spacer" />
            {rightPane === "review" && gitInfo?.repo && (
              <>
                <input
                  value={commitMsg}
                  onChange={(e) => setCommitMsg(e.target.value)}
                  placeholder="Commit message"
                  aria-label="Commit message"
                />
                <button
                  type="button"
                  className="primary"
                  disabled={!commitMsg.trim()}
                  onClick={() => {
                    void (async () => {
                      try {
                        await call("git.commit", { message: commitMsg.trim() });
                        setCommitMsg("");
                        setStatus({ kind: "ok", text: "Committed" });
                      } catch (e) {
                        report(e);
                      }
                    })();
                  }}
                >
                  Commit
                </button>
              </>
            )}
            <button type="button" aria-label="Close panel" onClick={() => setRightPane(null)}>
              ×
            </button>
          </div>
          <div className="review-body">
            {rightPane === "tools" && (
              <div className="tools-grid">
                <button type="button" className="tool-tile" onClick={() => setRightPane("files")}>
                  Open workspace files
                  <span className="meta">Ctrl+Alt+E</span>
                </button>
                <button type="button" className="tool-tile" onClick={startNewTask}>
                  Open side task
                  <span className="meta">This is a temporary task and will be discarded</span>
                </button>
                <button type="button" className="tool-tile" onClick={() => setRightPane("browser")}>
                  Open built-in browser
                  <span className="meta">Ctrl+T</span>
                </button>
                <button type="button" className="tool-tile" onClick={() => { setDock("terminal"); setRightPane(null); }}>
                  Open terminal
                  <span className="meta">Ctrl+Shift+J</span>
                </button>
                <div className="pop">
                  <button type="button" className="tool-tile" onClick={() => setMoreTools((v) => !v)}>
                    More tools
                  </button>
                  {moreTools && (
                    <div className="pop-menu">
                      <button type="button" onClick={() => { setMoreTools(false); setRightPane("computer"); }}>Computer use</button>
                      <button type="button" onClick={() => { setMoreTools(false); setRightPane("review"); }}>Review</button>
                      <button type="button" onClick={() => { setMoreTools(false); void openOutside("explorer"); }}>File Explorer</button>
                    </div>
                  )}
                </div>
              </div>
            )}
            {rightPane === "browser" && <TaskBrowser />}
            {rightPane === "computer" && (
              <div className="area-pane">
                <h2 className="area-sub">Computer use</h2>
                <p className="muted">
                  Acts on this PC. Chat blocks it. Ask every time shows Acknowledge. Full access runs after you already acknowledged the mode.
                </p>
                <button
                  type="button"
                  className="primary"
                  onClick={() => {
                    void (async () => {
                      try {
                        const res = await call<{
                          preview_bmp_base64?: string;
                          pending_approval?: { id: string };
                          path?: string;
                        }>("computer.screenshot", {});
                        if (res.pending_approval) {
                          await refreshApprovals();
                          setStatus({ kind: "ok", text: "Screenshot needs Acknowledge" });
                          return;
                        }
                        if (res.preview_bmp_base64) setShot(res.preview_bmp_base64);
                        setStatus({ kind: "ok", text: res.path ? `Captured ${res.path}` : "Captured" });
                      } catch (e) {
                        report(e);
                      }
                    })();
                  }}
                >
                  Screenshot
                </button>
                {shot && (
                  <img
                    className="shot"
                    alt="Primary screen. Click to aim."
                    src={`data:image/bmp;base64,${shot}`}
                    onClick={(event) => {
                      const img = event.currentTarget;
                      const rect = img.getBoundingClientRect();
                      const px = ((event.clientX - rect.left) / rect.width) * img.naturalWidth;
                      const py = ((event.clientY - rect.top) / rect.height) * img.naturalHeight;
                      setClickX(String(Math.round(px * 4)));
                      setClickY(String(Math.round(py * 4)));
                    }}
                  />
                )}
                <div className="composer-meta">
                  <input value={clickX} onChange={(e) => setClickX(e.target.value)} aria-label="Click x" />
                  <input value={clickY} onChange={(e) => setClickY(e.target.value)} aria-label="Click y" />
                  <button
                    type="button"
                    onClick={() => {
                      void (async () => {
                        try {
                          const res = await call<{ pending_approval?: { id: string } }>("computer.click", {
                            x: Number(clickX),
                            y: Number(clickY),
                          });
                          if (res.pending_approval) await refreshApprovals();
                          setStatus({
                            kind: "ok",
                            text: res.pending_approval ? "Click needs Acknowledge" : `Clicked ${clickX},${clickY}`,
                          });
                        } catch (e) {
                          report(e);
                        }
                      })();
                    }}
                  >
                    Click
                  </button>
                </div>
                <div className="composer-meta">
                  <input
                    value={typeText}
                    onChange={(e) => setTypeText(e.target.value)}
                    placeholder="Text to type into the focused window"
                    aria-label="Text to type"
                  />
                  <button
                    type="button"
                    onClick={() => {
                      void (async () => {
                        try {
                          const res = await call<{ pending_approval?: { id: string } }>("computer.type", {
                            text: typeText,
                          });
                          if (res.pending_approval) await refreshApprovals();
                          setStatus({
                            kind: "ok",
                            text: res.pending_approval ? "Type needs Acknowledge" : "Typed",
                          });
                        } catch (e) {
                          report(e);
                        }
                      })();
                    }}
                  >
                    Type
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      void call<{ pending_approval?: { id: string } }>("computer.key", { key: "enter" }).then(
                        async (res) => {
                          if (res.pending_approval) await refreshApprovals();
                          setStatus({ kind: "ok", text: res.pending_approval ? "Enter needs Acknowledge" : "Enter" });
                        },
                        (e) => report(e),
                      );
                    }}
                  >
                    Enter
                  </button>
                </div>
              </div>
            )}
            {rightPane === "files" && (
              <div className="sidebar" style={{ display: "flex", flex: 1, border: "none" }}>
                <div className="sidebar-head">
                  <button onClick={() => void openFolder()}>Open</button>
                  <button onClick={() => void createFolder()}>New</button>
                  <button
                    type="button"
                    disabled={!root || !wtName.trim()}
                    onClick={() => void addWorktree()}
                  >
                    Worktree
                  </button>
                  <input
                    className="wt-name"
                    value={wtName}
                    onChange={(e) => setWtName(e.target.value)}
                    placeholder="name"
                    aria-label="Worktree name"
                  />
                  <input
                    value={fileFilter}
                    onChange={(e) => setFileFilter(e.target.value)}
                    placeholder="Filter files"
                    aria-label="Filter files"
                  />
                </div>
                <div className="tree" ref={treeRef}>
                  {root === null ? (
                    <div className="empty-state">
                      <span className="empty-title">Choose a file</span>
                      <p>Open a workspace, then pick a file from the tree to preview it here.</p>
                    </div>
                  ) : (
                    <VirtualList
                      items={flatRows.filter((row) =>
                        row.entry.name.toLowerCase().includes(fileFilter.trim().toLowerCase()),
                      )}
                      rowHeight={22}
                      height={treeHeight}
                      className="tree-virtual"
                      renderRow={({ entry, depth }) => (
                        <button
                          type="button"
                          className={`row${active === entry.path ? " active" : ""}`}
                          style={{ paddingLeft: 8 + depth * 12 }}
                          onClick={() => (entry.is_dir ? void toggleDir(entry) : void openFile(entry))}
                          title={entry.path}
                        >
                          <span className="tw">{entry.is_dir ? (tree[entry.path] ? "v" : ">") : "·"}</span>
                          <span className="name">{entry.name}</span>
                        </button>
                      )}
                    />
                  )}
                </div>
              </div>
            )}
            {rightPane === "editor" && (
              <div className="main" style={{ display: "flex", flex: 1, minHeight: 0 }}>
                <div className="tabbar">
                  <div className="tabs">
                    {tabs.map((t) => (
                      <div key={t.path} className={`tab-btn${active === t.path ? " active" : ""}`}>
                        <button type="button" className="tab-main" onClick={() => setActive(t.path)}>
                          {baseName(t.path)}
                          {t.dirty ? " ·" : ""}
                        </button>
                        <button type="button" className="tab-close" onClick={() => void closeTab(t.path)}>
                          ×
                        </button>
                      </div>
                    ))}
                  </div>
                  <div className="tab-actions">
                    <button className="save" disabled={!activeTab?.dirty} onClick={() => void save()}>
                      Save
                    </button>
                  </div>
                </div>
                <div className="editor">
                  {activeTab ? (
                    <Suspense fallback={<div className="placeholder">Loading editor…</div>}>
                      <CodeEditor
                        path={activeTab.path}
                        value={activeTab.content}
                        keymap={keymap}
                        minimap={minimap}
                        initialViewState={activeTab.viewState ?? null}
                        reveal={
                          jump && jump.path === activeTab.path
                            ? { line: jump.line, column: jump.column, nonce: jump.nonce }
                            : null
                        }
                        onChange={(value) => {
                          setTabs((prev) =>
                            prev.map((t) =>
                              t.path === activeTab.path ? { ...t, content: value, dirty: true } : t,
                            ),
                          );
                          scheduleDraft(activeTab.path, value);
                        }}
                        onViewState={(path, state) => {
                          setTabs((prev) =>
                            prev.map((t) => (t.path === path ? { ...t, viewState: state ?? undefined } : t)),
                          );
                        }}
                        onSave={() => void save()}
                      />
                    </Suspense>
                  ) : (
                    <div className="placeholder">
                      <p>No file open</p>
                    </div>
                  )}
                </div>
              </div>
            )}
            {rightPane === "review" && (
              <div className="dock-body" style={{ maxHeight: "none", flex: 1 }}>
                {proposals.length === 0 ? (
                  <div className="empty-state">
                    <span className="empty-title">Review is clear</span>
                    <p>Diffs land here after the agent edits files.</p>
                  </div>
                ) : (
                  proposals.map((p) => {
                    const hunks = proposalHunks[p.id] ?? [];
                    const selected = reviewPick?.id === p.id;
                    return (
                      <div key={p.id}>
                        <div className={`review-file${selected ? " active" : ""}`}>
                          <button
                            type="button"
                            className="review-path"
                            onClick={() => {
                              const hunk = hunks[0];
                              setReviewPick({ id: p.id, hunk: hunk?.index ?? 0 });
                              jumpTo(p.path, hunk?.new_start || hunk?.old_start || 1);
                              setRightPane("editor");
                            }}
                          >
                            {p.path}
                          </button>
                          <span className="spacer" />
                          <button type="button" onClick={() => void acceptProposal(p.id)}>
                            Accept
                          </button>
                          <button type="button" className="secondary" onClick={() => void rejectProposal(p.id)}>
                            Reject
                          </button>
                        </div>
                        {selected && pickedHunk && (
                          <>
                            <div className="hunk-label">Removed</div>
                            <pre className="hunk-lines">
                              {hunkLines(pickedHunk.old_text).map((line, idx) => (
                                <div key={`d-${idx}`} className="line-del">
                                  -{line}
                                </div>
                              ))}
                            </pre>
                            <div className="hunk-label">Added</div>
                            <pre className="hunk-lines">
                              {hunkLines(pickedHunk.new_text).map((line, idx) => (
                                <div key={`a-${idx}`} className="line-add">
                                  +{line}
                                </div>
                              ))}
                            </pre>
                            <div className="hunk-nav">
                              <button type="button" onClick={() => void acceptHunk(p.id, pickedHunk.index)}>
                                Accept hunk
                              </button>
                              <button type="button" onClick={() => void rejectHunk(p.id, pickedHunk.index)}>
                                Reject hunk
                              </button>
                            </div>
                          </>
                        )}
                      </div>
                    );
                  })
                )}
              </div>
            )}
          </div>
        </aside>
      )}

      <footer className={`status ${status.kind}`}>
        <span className="status-text" aria-live="polite">
          {status.text}
        </span>
        <span className="status-meta">
          <span className="status-counts">
            <span>Review {proposals.length}</span>
            <span>Attention {attentionCount}</span>
          </span>
          <button type="button" className="linkish" onClick={() => toggleDock("terminal")}>
            Terminal
          </button>
          <details
            className="status-more"
            onToggle={(event) => {
              if (event.currentTarget.open) void loadJournal();
            }}
          >
            <summary>More</summary>
            <div className="status-more-body">
              {dock === "terminal" && (
                <div className="term-panel">
                  <pre className="term-out">{termOut || "Terminal · Direct · ConPTY"}</pre>
                  <div className="term-input">
                    <input
                      value={termInput}
                      onChange={(e) => setTermInput(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          void runTerminal();
                        }
                      }}
                      placeholder="echo hello"
                      disabled={!root}
                    />
                    <button type="button" onClick={() => void runTerminal()} disabled={!root}>
                      Run
                    </button>
                  </div>
                </div>
              )}
              {dock === "git" && gitInfo?.repo && (
                <div className="git-panel">
                  <div className="muted">
                    {gitInfo.branch} · {(gitInfo.files ?? []).length} change(s)
                  </div>
                  {(gitInfo.files ?? []).slice(0, 20).map((f) => (
                    <div key={f.path} className="git-row">
                      <code>{f.xy}</code> {f.path}
                    </div>
                  ))}
                </div>
              )}
              <div className="more-actions">
                <button type="button" disabled={!root || !active} onClick={() => void revertActiveFile()}>
                  Revert file
                </button>
                <button type="button" disabled={!root} onClick={() => void revertSessionFiles()}>
                  Revert session
                </button>
              </div>
              <div className="event-log">
                {events.slice(-8).map((ev) => (
                  <div key={ev.seq} className="event-row">
                    #{ev.seq} {ev.type}
                  </div>
                ))}
              </div>
            </div>
          </details>
        </span>
      </footer>

      {conflict && (
        <div className="conflict">
          <div className="conflict-head">
            Conflict on {conflict.path}
            <button
              type="button"
              onClick={() => {
                setTabs((prev) =>
                  prev.map((t) =>
                    t.path === conflict.path ? { ...t, content: conflict.mine, dirty: true } : t,
                  ),
                );
                setConflict(null);
              }}
            >
              Keep mine
            </button>
            <button
              type="button"
              onClick={() => {
                setTabs((prev) =>
                  prev.map((t) =>
                    t.path === conflict.path
                      ? { ...t, content: conflict.disk, hash: conflict.diskHash, dirty: false }
                      : t,
                  ),
                );
                setConflict(null);
              }}
            >
              Take disk
            </button>
          </div>
        </div>
      )}
      {wsModal && (
        <WorkspaceModal
          onClose={() => setWsModal(false)}
          onCreate={() => {
            setWsModal(false);
            void openFolder();
          }}
        />
      )}
      {actionModal && (
        <AddActionModal
          onClose={() => setActionModal(false)}
          onSave={(action) => {
            const next = [action, ...actions];
            setActions(next);
            saveActions(next);
            setActionModal(false);
            setStatus({ kind: "ok", text: `Saved action · ${action.name}` });
          }}
        />
      )}
      {accountOpen && (
        <div className="account-menu">
          <button type="button" onClick={() => { setAccountOpen(false); setSettingsPage("General"); setShellArea("settings"); }}>Settings</button>
          <button type="button" onClick={() => { setAccountOpen(false); setSettingsPage("Profile"); setShellArea("settings"); }}>Profile</button>
          <button type="button" onClick={() => { setAccountOpen(false); setShellArea("rewards"); }}>Rewards center</button>
          <button type="button" onClick={() => { setAccountOpen(false); setShellArea("invite"); }}>Invite friends</button>
          <button type="button" onClick={() => {
            const next = localStorage.getItem("gade.set.desktop-pet") === "1" ? "0" : "1";
            localStorage.setItem("gade.set.desktop-pet", next);
            window.dispatchEvent(new Event("gade-settings"));
            setAccountOpen(false);
          }}>Show pet</button>
          <button type="button" onClick={() => { setAccountOpen(false); setSettingsPage("Appearance"); setShellArea("settings"); }}>Appearance</button>
          <button type="button" onClick={() => { setAccountOpen(false); setSettingsPage("Mobile"); setShellArea("settings"); }}>Get the mobile app</button>
          <button type="button" onClick={() => { setAccountOpen(false); setSettingsPage("Keyboard shortcuts"); setShellArea("settings"); }}>Help</button>
          <button type="button" onClick={() => { setAccountOpen(false); localStorage.removeItem("gade.profile.name"); window.dispatchEvent(new Event("gade-settings")); setStatus({ kind: "ok", text: "Signed out of the local profile. The API key is still in the OS keystore." }); }}>Sign out</button>
        </div>
      )}
      {dock === "terminal" && (
        <div className="bottom-term">
          <div className="term-head">
            <span>Terminal · Local</span>
            <button type="button" onClick={() => toggleDock("terminal")}>
              ×
            </button>
          </div>
          <pre className="term-out">{termOut || "Ready."}</pre>
          <div className="term-input">
            <input
              value={termInput}
              onChange={(e) => setTermInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  void runTerminal();
                }
              }}
              placeholder="npm test"
              disabled={!root}
            />
            <button type="button" disabled={!root} onClick={() => void runTerminal()}>
              Run
            </button>
          </div>
        </div>
      )}
      {petOn && <div className="pet-pill">{phaseLabel}</div>}
      {modeGate && (
        <div className="mode-gate" role="alertdialog" aria-labelledby="mode-gate-title">
          <div className="mode-gate-card">
            <div id="mode-gate-title" className="mode-gate-title">
              Switch to {modeGate === "full" ? "Full access" : modeGate}?
            </div>
            <p className="mode-gate-body">
              {modeGate === "full"
                ? "Full access runs commands on the Direct tier (unsandboxed). Tools can change files and run shell without asking again."
                : `This is more permissive than ${mode}. Approvals and tool reach change for this session.`}
            </p>
            <div className="mode-gate-actions">
              <button type="button" className="secondary" onClick={() => setModeGate(null)}>
                Cancel
              </button>
              <button
                type="button"
                className="primary"
                autoFocus
                onClick={() =>
                  void applyMode(modeGate, {
                    confirm: true,
                    directAck: modeGate === "full",
                  })
                }
              >
                Acknowledge
              </button>
            </div>
          </div>
        </div>
      )}
      {coreDown && (
        <div className="resume-banner">
          <span>Core process ended.</span>
          <button type="button" onClick={() => void resumeAfterCoreDeath()}>
            Resume
          </button>
        </div>
      )}
      {tooLarge && (
        <div className="conflict">
          File too large: {tooLarge}
          <button type="button" onClick={() => setTooLarge(null)}>
            Dismiss
          </button>
        </div>
      )}
    </div>
  );
}


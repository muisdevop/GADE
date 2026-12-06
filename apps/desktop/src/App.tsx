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

const CodeEditor = lazy(() => import("./lib/editor"));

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

  const changeMode = useCallback(
    async (next: AutonomyMode) => {
      const rank = { chat: 0, review: 1, semi: 2, full: 3 };
      try {
        const params: Record<string, unknown> = { mode: next };
        if (rank[next] > rank[mode]) {
          const ok = window.confirm(`Switch from ${mode} to ${next}? This is more permissive.`);
          if (!ok) return;
          params.confirm = true;
        }
        if (next === "full") {
          const typed = window.prompt(
            `Full access uses the Direct execution tier (unsandboxed).\nType exactly:\n${DIRECT_ACK}`,
            "",
          );
          if (typed !== DIRECT_ACK) {
            setStatus({ kind: "error", text: "Direct-tier acknowledgment required for Full access" });
            return;
          }
          params.direct_ack = DIRECT_ACK;
          params.confirm = true;
        }
        await call("mode.set", params);
        setMode(next);
      } catch (e) {
        report(e);
      }
    },
    [mode, report],
  );

  const sendChat = useCallback(async () => {
    const text = chatInput.trim();
    if (!text) return;
    if (
      agentPhaseRef.current === "running" ||
      agentPhaseRef.current === "paused" ||
      agentPhaseRef.current === "waiting"
    ) {
      return;
    }
    setChatInput("");
    setChat((prev) => [...prev, { role: "user", content: text }]);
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
  }, [agentSession, boundWorktree, chatInput, refreshApprovals, refreshProposals, report]);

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
        const res = await call<{ result?: { stdout?: string; timed_out?: boolean } }>(
          "approval.resolve",
          { id, decision },
        );
        await refreshApprovals();
        if (agentPhaseRef.current === "waiting") {
          agentPhaseRef.current = "idle";
          setAgentPhase("idle");
        }
        if (decision === "deny") {
          setStatus({ kind: "ok", text: "Approval denied" });
        } else {
          const out = res.result?.stdout?.trim() || "(no output)";
          setChat((prev) => [
            ...prev,
            { role: "assistant", content: `exec ${decision}: ${out}` },
          ]);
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
    if (proposals.length > proposalCountRef.current) setDock("review");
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

  return (
    <div className={`app${agentOpen ? " with-agent" : ""}`}>
      <header className="topbar">
        <span className="mark">GADE</span>
        <span className="top-context">{root ? baseName(root) : "No workspace"}</span>
        <span className="top-spacer" />
        <span className="top-context">
          {boundWorktree ? `worktree ${baseName(boundWorktree)}` : "main checkout"}
        </span>
      </header>
      <aside className="sidebar">
        <div className="sidebar-head">
          <button onClick={() => void openFolder()}>Open</button>
          <button onClick={() => void createFolder()}>New</button>
          <button
            onClick={() => {
              void openNewWindow().catch((e) => report(e));
            }}
          >
            Window
          </button>
          <span className="hint">Ctrl+O</span>
        </div>
        <div className="tree" ref={treeRef}>
          {root === null ? (
            <div className="empty-state">
              <span className="empty-title">Open a workspace</span>
              <p>The editor stays in the center. Ctrl+O picks a folder.</p>
              {recent.length > 0 && (
                <ul className="recent">
                  {recent.map((p) => (
                    <li key={p}>
                      <button className="linkish" onClick={() => void openWorkspace(p)}>
                        {p}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          ) : (
            <VirtualList
              items={flatRows}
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
        {searchOpen && (
          <div className="search-panel">
            <div className="search-bar">
              <input
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && void runSearch()}
                placeholder="Search…"
              />
              <button onClick={() => void runSearch()}>Go</button>
              <button onClick={() => setSearchOpen(false)}>×</button>
            </div>
            <VirtualList
              items={searchHits}
              rowHeight={40}
              height={160}
              renderRow={(hit) => (
                <button
                  type="button"
                  className="search-hit"
                  onClick={() => void openFile({ name: baseName(hit.path), path: hit.path, is_dir: false })}
                >
                  <div className="hit-path">
                    {hit.path}:{hit.line}
                  </div>
                  <div className="hit-preview">{hit.preview}</div>
                </button>
              )}
            />
          </div>
        )}
        {root && (outline.length > 0 || refs.length > 0) && (
          <div className="outline">
            <div className="outline-head">Outline{active ? ` · ${active}` : ""}</div>
            {outline.length === 0 ? (
              <div className="outline-row muted">No symbols yet</div>
            ) : (
              outline.slice(0, 80).map((sym) => (
                <button
                  key={`${sym.name}:${sym.start_line}`}
                  className="outline-row"
                  onClick={() => {
                    if (!active) return;
                    setPickedSymbol(sym.name);
                    setJump({ path: active, line: sym.start_line, column: 1, nonce: Date.now() });
                  }}
                >
                  <code>{sym.kind}</code> {sym.name}:{sym.start_line}
                </button>
              ))
            )}
            <div className="outline-actions">
              <button
                disabled={outline.length === 0 && !pickedSymbol}
                onClick={() => {
                  const name = pickedSymbol ?? outline[0]?.name;
                  if (!name) return;
                  void (async () => {
                    try {
                      const res = await call<{
                        definitions: { path: string; start_line: number }[];
                      }>("index.definition", { name });
                      const def = res.definitions?.[0];
                      if (!def) {
                        setStatus({ kind: "error", text: `No definition for ${name}` });
                        return;
                      }
                      await openFile({
                        name: def.path.split("/").pop() ?? def.path,
                        path: def.path,
                        is_dir: false,
                      });
                      setJump({
                        path: def.path,
                        line: def.start_line,
                        column: 1,
                        nonce: Date.now(),
                      });
                    } catch (e) {
                      report(e);
                    }
                  })();
                }}
              >
                Definition
              </button>
              <button
                disabled={outline.length === 0 && !pickedSymbol}
                onClick={() => {
                  const name = pickedSymbol ?? outline[0]?.name;
                  if (!name) return;
                  void (async () => {
                    try {
                      const res = await call<{
                        references: { path: string; line: number; kind: string; name: string }[];
                      }>("index.references", { name });
                      setRefs(res.references ?? []);
                    } catch (e) {
                      report(e);
                    }
                  })();
                }}
              >
                References
              </button>
            </div>
            {refs.map((ref) => (
              <button
                key={`${ref.path}:${ref.line}:${ref.kind}`}
                className="outline-row"
                onClick={() => {
                  void (async () => {
                    await openFile({
                      name: ref.path.split("/").pop() ?? ref.path,
                      path: ref.path,
                      is_dir: false,
                    });
                    setJump({ path: ref.path, line: ref.line, column: 1, nonce: Date.now() });
                  })();
                }}
              >
                <code>{ref.kind}</code> {ref.path}:{ref.line}
              </button>
            ))}
          </div>
        )}
      </aside>

      <main className="main">
        <div className="tabbar">
          <div className="tabs">
            {tabs.map((t) => (
              <div key={t.path} className={`tab-btn${active === t.path ? " active" : ""}`}>
                <button type="button" className="tab-main" onClick={() => setActive(t.path)}>
                  {t.dirty ? "* " : ""}
                  {baseName(t.path)}
                </button>
                <button
                  type="button"
                  className="tab-close"
                  aria-label={`Close ${baseName(t.path)}`}
                  onClick={() => closeTab(t.path)}
                >
                  ×
                </button>
              </div>
            ))}
            {tabs.length === 0 && <span className="tab muted">No file open</span>}
          </div>
          <div className="tab-actions">
            <button onClick={() => setSearchOpen(true)}>Search</button>
            <button className="save" disabled={!activeTab?.dirty} onClick={() => void save()}>
              Save
            </button>
          </div>
        </div>
        <div className="editor">
          {tooLarge ? (
            <div className="placeholder">
              <p>{tooLarge} is ≥ 50 MB.</p>
              <p className="muted">No editor model is created for oversized files.</p>
            </div>
          ) : activeTab ? (
            <Suspense fallback={<div className="placeholder">Loading editor</div>}>
              <CodeEditor
                path={activeTab.path}
                value={activeTab.content}
                keymap={keymap}
                minimap={minimap}
                onSave={() => void save()}
                initialViewState={activeTab.viewState ?? null}
                reveal={
                  jump && jump.path === activeTab.path
                    ? { line: jump.line, column: jump.column, nonce: jump.nonce }
                    : null
                }
                onViewState={(path, state) => {
                  setTabs((prev) =>
                    prev.map((t) => (t.path === path ? { ...t, viewState: state } : t)),
                  );
                }}
                onChange={(value) => {
                  setTabs((prev) =>
                    prev.map((t) =>
                      t.path === activeTab.path ? { ...t, content: value, dirty: true } : t,
                    ),
                  );
                  scheduleDraft(activeTab.path, value);
                }}
              />
            </Suspense>
          ) : (
            <div className="placeholder empty-state">
              <span className="empty-title">Nothing open</span>
              <p>Pick a file from the sidebar. Search and drafts stay with that file.</p>
            </div>
          )}
        </div>
        {conflict && (
          <div className="conflict">
            <div className="conflict-head">
              Conflict on {conflict.path}
              <button
                onClick={() => {
                  setTabs((prev) =>
                    prev.map((t) =>
                      t.path === conflict.path
                        ? { ...t, content: conflict.mine, dirty: true }
                        : t,
                    ),
                  );
                  setConflict(null);
                }}
              >
                Keep mine
              </button>
              <button
                onClick={() => {
                  setTabs((prev) =>
                    prev.map((t) =>
                      t.path === conflict.path
                        ? {
                            ...t,
                            content: conflict.disk,
                            hash: conflict.diskHash,
                            dirty: false,
                          }
                        : t,
                    ),
                  );
                  setConflict(null);
                }}
              >
                Take disk
              </button>
            </div>
            <div className="conflict-panes">
              <pre>{conflict.mine}</pre>
              <pre>{conflict.disk}</pre>
            </div>
          </div>
        )}
        {coreDown && (
          <div className="resume-banner">
            <span>Core process ended. Window survived — resume to restore the session.</span>
            <button type="button" onClick={() => void resumeAfterCoreDeath()}>Resume</button>
          </div>
        )}
        <div className="dock">
          <div className="dock-tabs" role="tablist" aria-label="Bottom dock">
            <button type="button" role="tab" aria-selected={dock === "review"} onClick={() => toggleDock("review")}>
              Review
              {proposals.length > 0 ? <span className="dock-count">{proposals.length}</span> : null}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={dock === "problems"}
              disabled={!root}
              onClick={() => toggleDock("problems")}
            >
              Problems
              {problems.length > 0 ? <span className="dock-count">{problems.length}</span> : null}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={dock === "terminal"}
              disabled={!root}
              onClick={() => toggleDock("terminal")}
            >
              Terminal
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={dock === "git"}
              disabled={!root}
              onClick={() => toggleDock("git")}
            >
              Git
              {(gitInfo?.files?.length ?? 0) > 0 ? (
                <span className="dock-count">{gitInfo?.files?.length}</span>
              ) : null}
            </button>
          </div>
          {dock && (
            <div className="dock-body" role="tabpanel">
              {dock === "review" &&
                (proposals.length === 0 ? (
                  <div className="empty-state">
                    <span className="empty-title">Review is clear</span>
                    <p>Proposals land here. One file, one hunk, the real lines.</p>
                  </div>
                ) : (
                  <>
                    {proposals.map((p) => {
                      const hunks = proposalHunks[p.id] ?? [];
                      const selected = reviewPick?.id === p.id;
                      return (
                        <div key={p.id}>
                          <div className={`review-file${selected ? " active" : ""}`}>
                            <button
                              type="button"
                              className="review-path"
                              title={p.path}
                              onClick={() => {
                                const hunk =
                                  hunks.find((h) => selected && h.index === reviewPick?.hunk) ?? hunks[0];
                                setReviewPick({ id: p.id, hunk: hunk?.index ?? 0 });
                                jumpTo(p.path, hunk?.new_start || hunk?.old_start || 1);
                              }}
                            >
                              {p.path}
                            </button>
                            <span className="muted">
                              {hunks.length} hunk{hunks.length === 1 ? "" : "s"}
                            </span>
                            <span className="spacer" />
                            <button type="button" onClick={() => void acceptProposal(p.id)}>
                              Accept all
                            </button>
                            <button type="button" onClick={() => void rejectProposal(p.id)}>
                              Reject all
                            </button>
                          </div>
                          {selected && hunks.length > 0 && (
                            <div className="hunk-nav">
                              {hunks.map((h) => (
                                <button
                                  key={h.index}
                                  type="button"
                                  className={reviewPick?.hunk === h.index ? "primary" : "secondary"}
                                  onClick={() => {
                                    setReviewPick({ id: p.id, hunk: h.index });
                                    jumpTo(p.path, h.new_start || h.old_start || 1);
                                  }}
                                >
                                  Hunk {h.index}
                                </button>
                              ))}
                            </div>
                          )}
                        </div>
                      );
                    })}
                    {pickedProposal && pickedHunk && (
                      <div className="hunk-block">
                        <div className="diff-item-head">
                          <span>
                            hunk {pickedHunk.index} · −{pickedHunk.old_start},{pickedHunk.old_count} +
                            {pickedHunk.new_start},{pickedHunk.new_count}
                          </span>
                          <button
                            type="button"
                            disabled={pickedHunkPos <= 0}
                            onClick={() => {
                              const prev = pickedHunks[pickedHunkPos - 1];
                              if (prev) setReviewPick({ id: pickedProposal.id, hunk: prev.index });
                            }}
                          >
                            Prev
                          </button>
                          <button
                            type="button"
                            disabled={pickedHunkPos < 0 || pickedHunkPos >= pickedHunks.length - 1}
                            onClick={() => {
                              const next = pickedHunks[pickedHunkPos + 1];
                              if (next) setReviewPick({ id: pickedProposal.id, hunk: next.index });
                            }}
                          >
                            Next
                          </button>
                          <button
                            type="button"
                            onClick={() => void acceptHunk(pickedProposal.id, pickedHunk.index)}
                          >
                            Accept
                          </button>
                          <button
                            type="button"
                            onClick={() => void rejectHunk(pickedProposal.id, pickedHunk.index)}
                          >
                            Reject
                          </button>
                        </div>
                        <div className="hunk-label">Removed</div>
                        <div className="hunk-lines" aria-label="Removed lines">
                          {hunkLines(pickedHunk.old_text).map((line, i) => (
                            <div key={`d${i}`} className="line-del">
                              {line.length ? line : " "}
                            </div>
                          ))}
                        </div>
                        <div className="hunk-label">Added</div>
                        <div className="hunk-lines" aria-label="Added lines">
                          {hunkLines(pickedHunk.new_text).map((line, i) => (
                            <div key={`a${i}`} className="line-add">
                              {line.length ? line : " "}
                            </div>
                          ))}
                        </div>
                      </div>
                    )}
                    {pickedProposal && !pickedHunk && (
                      <pre className="diff-body">{pickedProposal.content}</pre>
                    )}
                  </>
                ))}
              {dock === "problems" && (
                <div className="problems-panel">
                  <div className="git-head">
                    <span>Problems · {problems.length}</span>
                    <button type="button" aria-label="Close Problems" onClick={() => setDock(null)}>
                      ×
                    </button>
                  </div>
                  {problems.length === 0 ? (
                    <div className="empty-state">
                      <span className="empty-title">No problems</span>
                      <p>Diagnostics from the last check show up in this dock.</p>
                    </div>
                  ) : (
                    problems.map((p, i) => (
                      <button
                        type="button"
                        key={`${p.path}:${p.line}:${p.col}:${i}`}
                        className={`problem-row ${p.kind}`}
                        onClick={() => jumpTo(p.path, p.line, p.col)}
                      >
                        <code>{p.kind}</code> {p.path}:{p.line}:{p.col} {p.message}
                      </button>
                    ))
                  )}
                </div>
              )}
              {dock === "terminal" && (
                <div className="term-panel">
                  <div className="term-head">
                    <span>Terminal · Direct · ConPTY</span>
                    <button type="button" aria-label="Close Terminal" onClick={() => setDock(null)}>
                      ×
                    </button>
                  </div>
                  <pre className="term-out">{termOut || "Direct tier. Commands time out and the output is capped."}</pre>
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
                      placeholder={mode === "chat" ? "Switch out of Chat to run commands" : "echo hello"}
                      disabled={!root || mode === "chat"}
                    />
                    <button type="button" onClick={() => void runTerminal()} disabled={!root || mode === "chat"}>
                      Run
                    </button>
                  </div>
                </div>
              )}
              {dock === "git" && (
                <div className="git-panel">
                  <div className="wt-row">
                    <input
                      className="wt-name"
                      value={wtName}
                      onChange={(e) => setWtName(e.target.value)}
                      placeholder="worktree name"
                      aria-label="Worktree name"
                      disabled={!root}
                    />
                    <button type="button" disabled={!root || !wtName.trim()} onClick={() => void addWorktree()}>
                      Add worktree
                    </button>
                  </div>
                  {managedWorktrees.length === 0 ? (
                    <div className="empty">No agent worktrees under .gade/worktrees.</div>
                  ) : (
                    <div className="wt-list">
                      {managedWorktrees.map((row) => (
                        <div key={row.path} className="wt-item">
                          <span title={row.path}>
                            {row.branch || baseName(row.path)} · {baseName(row.path)}
                          </span>
                          <button type="button" onClick={() => void bindWorktree(row.path)}>
                            Bind
                          </button>
                          <button type="button" onClick={() => void removeWorktree(row.path)}>
                            Remove
                          </button>
                        </div>
                      ))}
                    </div>
                  )}
                  <div className="git-head">
                    <span>
                      {gitInfo?.repo
                        ? `Git · ${gitInfo.branch ?? "?"} · ${gitInfo.files?.length ?? 0} change(s)`
                        : gitInfo
                          ? "Not a git repo"
                          : "Git"}
                    </span>
                    <button type="button" aria-label="Close Git" onClick={() => setDock(null)}>
                      ×
                    </button>
                  </div>
                  {gitInfo?.repo && (
                    <>
                      <div className="git-actions">
                        <button
                          type="button"
                          onClick={() => {
                            void (async () => {
                              try {
                                const paths = (gitInfo.files ?? []).map((f) => f.path.replace(/^\?\? /, ""));
                                await call("git.stage", { paths });
                                const res = await call<{
                                  repo: boolean;
                                  branch?: string;
                                  files?: { xy: string; path: string }[];
                                }>("git.status");
                                setGitInfo(res);
                                setStatus({ kind: "ok", text: `Staged ${paths.length} path(s)` });
                              } catch (e) {
                                report(e);
                              }
                            })();
                          }}
                        >
                          Stage all
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            void (async () => {
                              const message = window.prompt("Commit message");
                              if (!message?.trim()) return;
                              try {
                                await call("git.commit", { message: message.trim() });
                                const res = await call<{
                                  repo: boolean;
                                  branch?: string;
                                  files?: { xy: string; path: string }[];
                                }>("git.status");
                                setGitInfo(res);
                                setStatus({ kind: "ok", text: "Committed" });
                              } catch (e) {
                                report(e);
                              }
                            })();
                          }}
                        >
                          Commit…
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            void (async () => {
                              try {
                                const res = await call<{ output?: string }>("git.fetch");
                                setStatus({ kind: "ok", text: `Fetched ${res.output ?? ""}`.trim() });
                              } catch (e) {
                                report(e);
                              }
                            })();
                          }}
                        >
                          Fetch
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            void (async () => {
                              try {
                                await call("git.pull");
                                setStatus({ kind: "ok", text: "Pulled" });
                              } catch (e) {
                                report(e);
                              }
                            })();
                          }}
                        >
                          Pull
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            void (async () => {
                              try {
                                await call("git.push");
                                setStatus({ kind: "ok", text: "Pushed" });
                              } catch (e) {
                                report(e);
                              }
                            })();
                          }}
                        >
                          Push
                        </button>
                        <button
                          type="button"
                          disabled={!active}
                          onClick={() => {
                            if (!active) return;
                            void (async () => {
                              try {
                                const res = await call<{
                                  lines?: { line: number; author: string; text: string }[];
                                }>("git.blame", { path: active });
                                const lines = res.lines ?? [];
                                const preview = lines
                                  .slice(0, 40)
                                  .map((l) => `${l.line} ${l.author} ${l.text}`)
                                  .join("\n");
                                setBlamePreview(preview || null);
                                setStatus({
                                  kind: "ok",
                                  text: lines.length > 0 ? `Blame · ${lines.length} lines.` : "Blame returned no lines",
                                });
                              } catch (e) {
                                report(e);
                              }
                            })();
                          }}
                        >
                          Blame
                        </button>
                      </div>
                      <div className="git-files">
                        {(gitInfo.files ?? []).slice(0, 40).map((f) => (
                          <button
                            type="button"
                            key={f.path}
                            className="git-row"
                            onClick={() => jumpTo(f.path.replace(/^\?\? /, ""), 1)}
                          >
                            <code>{f.xy}</code> {f.path}
                          </button>
                        ))}
                      </div>
                      {blamePreview && <pre className="blame-preview">{blamePreview}</pre>}
                    </>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      </main>

      {agentOpen && (
        <aside className="agent">
          <div className="agent-head">
            <span className="agent-title">Agent</span>
            <span className={`phase phase-${agentPhase}`}>{phaseLabel}</span>
            <select
              className="wt-select"
              aria-label="Agent worktree"
              value={boundWorktree}
              onChange={(e) => void bindWorktree(e.target.value)}
              disabled={!root}
            >
              <option value="">Main checkout</option>
              {managedWorktrees.map((row) => (
                <option key={row.path} value={row.path}>
                  {row.branch || baseName(row.path)}
                </option>
              ))}
            </select>
            <button type="button" onClick={() => setAgentOpen(false)} aria-label="Close agent">
              ×
            </button>
          </div>
          <div className="agent-msgs">
            {chat.length === 0 && (
              <div className="empty-state">
                <span className="empty-title">No turn yet</span>
                <p>Ask for a change, or send a stub command. Stop is the primary control while a turn is running.</p>
              </div>
            )}
            {chat.map((m, i) => (
              <div key={i} className={`bubble bubble-${m.role}`}>
                <div className="bubble-role">{m.role}</div>
                <div className="bubble-body">{m.content}</div>
                {m.meta?.links && m.meta.links.length > 0 && (
                  <div className="msg-links">
                    {m.meta.links.map((l, j) =>
                      l.kind === "cite" && l.path ? (
                        <button
                          type="button"
                          key={j}
                          className="linkish"
                          onClick={() => jumpTo(l.path!, l.line ?? 1)}
                        >
                          {l.path}:{l.line ?? 1}
                        </button>
                      ) : (
                        <span key={j} className="msg-link">
                          {l.kind}
                          {l.path ? `:${l.path}` : ""}
                          {l.tool ? `:${l.tool}` : ""}
                        </span>
                      ),
                    )}
                  </div>
                )}
              </div>
            ))}
          </div>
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
                  <div className="hunk-label">Exact command</div>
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
          <div className="agent-input composer">
            <textarea
              value={chatInput}
              onChange={(e) => setChatInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void sendChat();
                }
              }}
              placeholder={
                providerDefault
                  ? "Ask the model, or use stub: search / read / propose / exec JSON"
                  : mode === "chat"
                    ? "search foo · read path"
                    : 'propose path · {"tool":"exec","command":"echo hi"}'
              }
              rows={3}
            />
            <div className="provider-actions">
              {agentPhase === "running" || agentPhase === "paused" ? (
                <>
                  <button
                    type="button"
                    className="primary stop"
                    disabled={!root}
                    onClick={() => void stopAgent()}
                  >
                    Stop
                  </button>
                  <button
                    type="button"
                    className="secondary"
                    disabled={!root || agentPhase === "paused"}
                    onClick={() => void pauseAgent()}
                  >
                    Pause
                  </button>
                </>
              ) : (
                <>
                  <button
                    type="button"
                    className="primary"
                    onClick={() => void sendChat()}
                    disabled={!root || agentPhase === "waiting"}
                  >
                    Send
                  </button>
                  {agentPhase === "waiting" && (
                    <button type="button" disabled={!root} onClick={() => void stopAgent()}>
                      Stop
                    </button>
                  )}
                </>
              )}
            </div>
          </div>
          <ProviderChrome
            configured={Boolean(providerDefault)}
            providerId={providerDefault}
            forceOpen={providerKeyAttention(status) || keyFault !== null}
          >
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
              {(presets.length > 0 ? presets : QWEN_FALLBACK)
                .slice()
                .sort(
                  (a, b) =>
                    Number(!a.id.startsWith("qwencloud")) - Number(!b.id.startsWith("qwencloud")),
                )
                .map((preset) => (
                <button
                  key={preset.id}
                  type="button"
                  disabled={providerBusy !== null}
                  onClick={() => void saveProvider(preset)}
                >
                  {providerBusy === preset.id ? "Saving…" : presetActionLabel(preset)}
                </button>
              ))}
              <button
                type="button"
                disabled={providerBusy !== null}
                onClick={() => void clearQwenKey()}
              >
                {providerBusy === "clear-qwen" ? "Clearing…" : "Clear Qwen key"}
              </button>
            </div>
            <p className="hint">
              Save Qwen stores an sk-sp- Token Plan key in the OS keystore and selects the Singapore Token Plan endpoint. Pay-as-you-go keys (sk-ws- or a plain sk- prefix) and regional hosts will 401. A browser tab on the Vite server cannot save a key. If a previous save stored an error, click Clear Qwen key and paste the real key.
            </p>
          </ProviderChrome>
        </aside>
      )}

      <footer className={`status ${status.kind}`}>
        <span className="status-text" aria-live="polite">
          {status.text}
        </span>
        <span className="status-meta">
          <label>
            Mode{" "}
            <select value={mode} onChange={(e) => void changeMode(e.target.value as AutonomyMode)}>
              <option value="chat">Chat</option>
              <option value="review">Review</option>
              <option value="semi">Semi-auto</option>
              <option value="full">Full access</option>
            </select>
          </label>
          <span className="status-counts">
            <span>Review {proposals.length}</span>
            <span>Problems {problems.length}</span>
          </span>
          {!agentOpen && (
            <button type="button" onClick={() => setAgentOpen(true)}>
              Agent
            </button>
          )}
          <span className="muted">
            {root ? baseName(root) : "no workspace"}
            {activeTab?.dirty ? " · unsaved" : ""}
          </span>
          <details
            className="status-more"
            onToggle={(event) => {
              if (event.currentTarget.open) void loadJournal();
            }}
          >
            <summary>More</summary>
            <div className="status-more-body">
                <label className="more-field">
                  Keymap{" "}
                  <select
                    value={keymap}
                    onChange={(e) => void setKeymapMode(e.target.value as KeymapMode)}
                  >
                    <option value="default">Default</option>
                    <option value="vim">Vim</option>
                    <option value="emacs">Emacs</option>
                  </select>
                </label>
                <label className="minimap-tog">
                  <input
                    type="checkbox"
                    checked={minimap}
                    onChange={(e) => setMinimap(e.target.checked)}
                  />{" "}
                  Minimap
                </label>
                <div className="more-actions">
                  <button type="button" disabled={!root || !active} onClick={() => void revertActiveFile()}>
                    Revert file
                  </button>
                  <button type="button" disabled={!root} onClick={() => void revertSessionFiles()}>
                    Revert session
                  </button>
                </div>
                <div>
                  <div className="provider-head">Session changes · {journal.length}</div>
                  {journal.length === 0 ? (
                    <div className="muted">No journaled writes this session.</div>
                  ) : (
                    journal.map((entry) => (
                      <div key={entry.id} className="git-row">
                        <code>{entry.actor}</code> {entry.path}{" "}
                        <button
                          type="button"
                          className="linkish"
                          onClick={() => void revertJournalPath(entry.path)}
                        >
                          revert
                        </button>
                      </div>
                    ))
                  )}
                </div>
                <div className="event-log" aria-label="Recent events">
                  {events.slice(-12).map((ev) => (
                    <div key={ev.seq} className="event-row">
                      #{ev.seq} {ev.type}
                    </div>
                  ))}
                </div>
                <div className="muted">
                  {root ?? "no workspace"}
                  {` · tier ${execTier}`}
                  {lastSeq ? ` · seq ${lastSeq}` : ""}
                </div>
              </div>
          </details>
        </span>
      </footer>
    </div>
  );
}

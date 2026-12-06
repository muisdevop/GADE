import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  call,
  CoreFault,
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
type ChatMsg = {
  role: string;
  content: string;
  meta?: { links?: { kind: string; path?: string; tool?: string; id?: string }[] };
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
    default_model: "qwen-plus",
    auth: "bearer",
    secret_name: "provider-qwencloud",
  },
  {
    id: "qwencloud-anthropic",
    label: "Qwen Anthropic",
    family: "anthropic",
    default_endpoint: "https://token-plan.maas.qwencloudapi.com/apps/anthropic",
    default_model: "qwen-plus",
    auth: "x-api-key",
    secret_name: "provider-qwencloud",
  },
];

function presetActionLabel(preset: Preset): string {
  if (preset.id === "qwencloud") return "Save Qwen";
  if (preset.id === "qwencloud-anthropic") return "Save Qwen (Anthropic)";
  return preset.label;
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
  const [termInput, setTermInput] = useState("");
  const [termOut, setTermOut] = useState("");
  const [termOpen, setTermOpen] = useState(false);
  const [providerDefault, setProviderDefault] = useState<string | null>(null);
  const [providerKey, setProviderKey] = useState("");
  const [gitInfo, setGitInfo] = useState<{
    repo: boolean;
    branch?: string;
    files?: { xy: string; path: string }[];
  } | null>(null);
  const [journalOpen, setJournalOpen] = useState(false);
  const [journal, setJournal] = useState<
    { id: string; path: string; actor: string; after_hash: string }[]
  >([]);
  const [problems, setProblems] = useState<Problem[]>([]);
  const [problemsOpen, setProblemsOpen] = useState(false);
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

  const report = useCallback((e: unknown) => {
    const text = e instanceof CoreFault ? `${e.code}: ${e.message}` : String(e);
    setStatus({ kind: "error", text });
  }, []);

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
          }
          if (ev.type === "core.disconnected") {
            setCoreDown(true);
            setStatus({
              kind: "error",
              text: "Core disconnected — window survived. Resume to continue.",
            });
          }
          if (ev.type === "agent.paused") {
            setStatus({ kind: "ok", text: "Agent paused" });
          }
          if (ev.type === "context.compacted") {
            const p = ev.payload as { dropped?: number };
            setChat((prev) => [
              ...prev,
              {
                role: "summary",
                content: `Context compacted (${p.dropped ?? 0} earlier turns summarized).`,
              },
            ]);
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
        setStatus({ kind: "ok", text: opened.root });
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
    setChatInput("");
    setChat((prev) => [...prev, { role: "user", content: text }]);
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
        setStatus({ kind: "ok", text: `Approval required · ${res.approval.tool}` });
      } else if (res.tool?.denied) {
        setStatus({ kind: "error", text: "Tool denied in this mode" });
      } else if (res.provider) {
        setStatus({ kind: "ok", text: `Agent · ${res.provider}` });
      } else {
        setStatus({ kind: "ok", text: `Agent · ${res.proposals?.length ?? 0} proposal(s)` });
      }
    } catch (e) {
      report(e);
    }
  }, [chatInput, refreshApprovals, refreshProposals, report]);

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
      setStatus({ kind: "ok", text: opened.root });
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
        setStatus({ kind: "ok", text: `${file.path} · ${file.hash.slice(0, 15)}` });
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

  const setKeymapMode = useCallback(async (mode: KeymapMode) => {
    setKeymap(mode);
    try {
      await call("keymap.set", { mode });
    } catch (e) {
      report(e);
    }
  }, [report]);

  return (
    <div className={`app${agentOpen ? " with-agent" : ""}`}>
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
        <div className="tree">
          {root === null ? (
            <div className="empty">
              <p>No workspace open.</p>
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
              height={Math.max(200, window.innerHeight - 120)}
              className="tree-virtual"
              renderRow={({ entry, depth }) => (
                <div
                  className={`row${active === entry.path ? " active" : ""}`}
                  style={{ paddingLeft: 8 + depth * 12 }}
                  onClick={() => (entry.is_dir ? void toggleDir(entry) : void openFile(entry))}
                  title={entry.path}
                >
                  <span className="tw">{entry.is_dir ? (tree[entry.path] ? "v" : ">") : "·"}</span>
                  <span className="name">{entry.name}</span>
                </div>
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
                <div
                  className="search-hit"
                  onClick={() => void openFile({ name: hit.path.split("/").pop()!, path: hit.path, is_dir: false })}
                >
                  <div className="hit-path">
                    {hit.path}:{hit.line}
                  </div>
                  <div className="hit-preview">{hit.preview}</div>
                </div>
              )}
            />
          </div>
        )}
        {root && (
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
              <button
                key={t.path}
                className={`tab-btn${active === t.path ? " active" : ""}`}
                onClick={() => setActive(t.path)}
              >
                {t.dirty ? "* " : ""}
                {t.path.split("/").pop()}
                <span
                  className="tab-close"
                  onClick={(e) => {
                    e.stopPropagation();
                    closeTab(t.path);
                  }}
                >
                  ×
                </span>
              </button>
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
            <div className="placeholder">
              <p>Open a folder, then pick a file.</p>
              <p className="muted">Tabs, drafts, search and the event log are live in M1.</p>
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
        {approvals.length > 0 && (
          <div className="diff-panel approval-panel">
            <div className="diff-head">Pending approvals ({approvals.length})</div>
            {approvals.map((a) => (
              <div key={a.id} className="diff-item">
                <div className="diff-item-head">
                  <span>
                    {a.tool} · {a.risk}
                  </span>
                  <button onClick={() => void resolveApproval(a.id, "allow")}>Allow</button>
                  <button onClick={() => void resolveApproval(a.id, "allow_turn")}>
                    Allow for turn
                  </button>
                  <button onClick={() => void resolveApproval(a.id, "deny")}>Deny</button>
                </div>
                <pre className="diff-body">
                  {typeof a.payload?.command === "string"
                    ? a.payload.command
                    : JSON.stringify(a.payload, null, 2)}
                </pre>
              </div>
            ))}
          </div>
        )}
        {problemsOpen && (
          <div className="problems-panel">
            <div className="git-head">
              <span>Problems · {problems.length}</span>
              <button onClick={() => setProblemsOpen(false)}>×</button>
            </div>
            {problems.length === 0 ? (
              <div className="problem-row">No diagnostics.</div>
            ) : (
              problems.map((p, i) => (
                <div
                  key={`${p.path}:${p.line}:${p.col}:${i}`}
                  className={`problem-row ${p.kind}`}
                  onClick={() => {
                    void (async () => {
                      await openFile({ name: p.path.split("/").pop() ?? p.path, path: p.path, is_dir: false });
                      setJump({ path: p.path, line: p.line, column: p.col, nonce: Date.now() });
                    })();
                  }}
                >
                  <code>{p.kind}</code> {p.path}:{p.line}:{p.col} {p.message}
                </div>
              ))
            )}
          </div>
        )}
        {coreDown && (
          <div className="resume-banner">
            <span>Core process ended. Window survived — resume to restore the session.</span>
            <button onClick={() => void resumeAfterCoreDeath()}>Resume</button>
          </div>
        )}
        {proposals.length > 0 && (
          <div className="diff-panel">
            <div className="diff-head">Pending proposals ({proposals.length}) · per-hunk review</div>
            {proposals.map((p) => {
              const hunks = proposalHunks[p.id] ?? [];
              return (
                <div key={p.id} className="diff-item">
                  <div className="diff-item-head">
                    <span>{p.path}</span>
                    <button onClick={() => void acceptProposal(p.id)}>Accept all</button>
                    <button onClick={() => void rejectProposal(p.id)}>Reject all</button>
                  </div>
                  {hunks.length === 0 ? (
                    <pre className="diff-body">{p.content}</pre>
                  ) : (
                    hunks.map((h) => (
                      <div key={h.index} className="hunk-block">
                        <div className="diff-item-head">
                          <span>
                            hunk {h.index} · −{h.old_start},{h.old_count} +{h.new_start},
                            {h.new_count}
                          </span>
                          <button onClick={() => void acceptHunk(p.id, h.index)}>Accept</button>
                          <button onClick={() => void rejectHunk(p.id, h.index)}>Reject</button>
                        </div>
                        <pre className="diff-body hunk-body">
                          {h.old_text
                            .split("\n")
                            .filter((l, i, a) => l.length > 0 || i < a.length - 1)
                            .map((l) => `- ${l}`)
                            .join("\n")}
                          {h.old_text && h.new_text ? "\n" : ""}
                          {h.new_text
                            .split("\n")
                            .filter((l, i, a) => l.length > 0 || i < a.length - 1)
                            .map((l) => `+ ${l}`)
                            .join("\n")}
                        </pre>
                      </div>
                    ))
                  )}
                </div>
              );
            })}
          </div>
        )}
        {journalOpen && (
          <div className="git-panel">
            <div className="git-head">
              <span>Session journal · {journal.length}</span>
              <button onClick={() => setJournalOpen(false)}>×</button>
            </div>
            <div className="git-files">
              {journal.length === 0 ? (
                <div className="git-row muted">No journaled writes this session.</div>
              ) : (
                journal.map((e) => (
                  <div key={e.id} className="git-row">
                    <code>{e.actor}</code> {e.path}
                    <button
                      className="linkish"
                      onClick={() => {
                        void (async () => {
                          try {
                            await call("file.revert", { path: e.path });
                            const res = await call<{
                              entries: {
                                id: string;
                                path: string;
                                actor: string;
                                after_hash: string;
                              }[];
                            }>("journal.list");
                            setJournal(res.entries ?? []);
                            setStatus({ kind: "ok", text: `Reverted ${e.path}` });
                          } catch (err) {
                            report(err);
                          }
                        })();
                      }}
                    >
                      revert
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        )}
        {gitInfo?.repo && (
          <div className="git-panel">
            <div className="git-head">
              <span>
                Git · {gitInfo.branch ?? "?"} · {gitInfo.files?.length ?? 0} change(s)
              </span>
              <button onClick={() => setGitInfo(null)}>×</button>
            </div>
            <div className="git-actions">
              <button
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
                disabled={!active}
                onClick={() => {
                  if (!active) return;
                  void (async () => {
                    try {
                      const res = await call<{
                        lines?: { line: number; author: string; text: string }[];
                      }>("git.blame", { path: active });
                      const preview = (res.lines ?? [])
                        .slice(0, 12)
                        .map((l) => `${l.line} ${l.author} ${l.text}`)
                        .join("\n");
                      setStatus({
                        kind: "ok",
                        text: preview || "Blame returned no lines",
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
                <div key={f.path} className="git-row">
                  <code>{f.xy}</code> {f.path}
                </div>
              ))}
            </div>
          </div>
        )}
        {termOpen && (
          <div className="term-panel">
            <div className="term-head">
              <span>Terminal · Direct · ConPTY</span>
              <button onClick={() => setTermOpen(false)}>×</button>
            </div>
            <pre className="term-out">{termOut || "Commands run with timeout and output ceiling."}</pre>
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
              <button onClick={() => void runTerminal()} disabled={!root || mode === "chat"}>
                Run
              </button>
            </div>
          </div>
        )}
        <div className="event-log">
          <VirtualList
            items={events}
            rowHeight={18}
            height={72}
            renderRow={(ev) => (
              <div className="event-row">
                #{ev.seq} {ev.type}
              </div>
            )}
          />
        </div>
      </main>

      {agentOpen && (
        <aside className="agent">
          <div className="agent-head">
            <span>Agent</span>
            <button onClick={() => setAgentOpen(false)}>×</button>
          </div>
          <div className="agent-msgs">
            {chat.map((m, i) => (
              <div key={i} className={`agent-msg ${m.role}`}>
                <div className="agent-role">{m.role}</div>
                <pre>{m.content}</pre>
                {m.meta?.links && m.meta.links.length > 0 && (
                  <div className="msg-links">
                    {m.meta.links.map((l, j) => (
                      <span key={j} className="msg-link">
                        {l.kind}
                        {l.path ? `:${l.path}` : ""}
                        {l.tool ? `:${l.tool}` : ""}
                      </span>
                    ))}
                  </div>
                )}
              </div>
            ))}
          </div>
          <div className="agent-input">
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
              <button onClick={() => void sendChat()} disabled={!root}>
                Send
              </button>
              <button
                disabled={!root}
                onClick={() => {
                  void (async () => {
                    try {
                      const r = await call<{ within_ms?: number }>("agent.pause");
                      setStatus({
                        kind: "ok",
                        text: `Agent paused${r.within_ms != null ? ` · ${r.within_ms}ms` : ""}`,
                      });
                    } catch (e) {
                      report(e);
                    }
                  })();
                }}
              >
                Pause
              </button>
              <button
                disabled={!root}
                onClick={() => {
                  void (async () => {
                    try {
                      await call("agent.cancel");
                      setStatus({ kind: "ok", text: "Agent cancelled" });
                    } catch (e) {
                      report(e);
                    }
                  })();
                }}
              >
                Cancel
              </button>
            </div>
          </div>
          <div className="provider-box">
            <div className="provider-head">
              {providerDefault ? `Provider · ${providerDefault}` : "Qwen API key"}
            </div>
            <input
              type="password"
              value={providerKey}
              onChange={(e) => setProviderKey(e.target.value)}
              placeholder="Paste Qwen API key"
              aria-label="Qwen API key"
              autoComplete="off"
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
                  disabled={preset.auth !== "none" && !providerKey.trim()}
                  onClick={() => {
                    void (async () => {
                      try {
                        await call("providers.configure", {
                          id: preset.id,
                          family: preset.family,
                          endpoint: preset.default_endpoint,
                          model: preset.default_model,
                          ...(providerKey.trim() ? { api_key: providerKey.trim() } : {}),
                          secret_name: preset.secret_name ?? `provider-${preset.id}`,
                        });
                        await call("providers.set_default", { id: preset.id });
                        setProviderDefault(preset.id);
                        setProviderKey("");
                        setStatus({
                          kind: "ok",
                          text: preset.id.startsWith("qwencloud")
                            ? "Qwen key saved."
                            : `${preset.label} configured`,
                        });
                      } catch (e) {
                        report(e);
                      }
                    })();
                  }}
                >
                  {presetActionLabel(preset)}
                </button>
              ))}
            </div>
            <p className="hint">
              Save Qwen writes the key to the OS keystore (provider-qwencloud) and selects the Token Plan endpoint.
            </p>
          </div>
        </aside>
      )}

      <footer className={`status ${status.kind}`}>
        <span className="status-text">{status.text}</span>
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
          <label>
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
          {!agentOpen && (
            <button onClick={() => setAgentOpen(true)}>Agent</button>
          )}
          <button onClick={() => setTermOpen((v) => !v)} disabled={!root}>
            Terminal
          </button>
          <button
            disabled={!root}
            onClick={() => {
              void (async () => {
                try {
                  setStatus({ kind: "busy", text: "Running diagnostics…" });
                  const res = await call<{ diagnostics: Problem[] }>("diagnostics.run");
                  setProblems(res.diagnostics ?? []);
                  setProblemsOpen(true);
                  setStatus({ kind: "ok", text: `Problems · ${res.diagnostics?.length ?? 0}` });
                } catch (e) {
                  try {
                    const listed = await call<{ diagnostics: Problem[] }>("diagnostics.list");
                    setProblems(listed.diagnostics ?? []);
                  } catch {
                    /* keep prior */
                  }
                  setProblemsOpen(true);
                  report(e);
                }
              })();
            }}
          >
            Problems
          </button>
          <button
            disabled={!root}
            onClick={() => {
              void (async () => {
                try {
                  const res = await call<{
                    entries: { id: string; path: string; actor: string; after_hash: string }[];
                  }>("journal.list");
                  setJournal(res.entries ?? []);
                  setJournalOpen(true);
                  setStatus({
                    kind: "ok",
                    text: `Session changes · ${res.entries?.length ?? 0}`,
                  });
                } catch (e) {
                  report(e);
                }
              })();
            }}
          >
            Changes
          </button>
          <button
            disabled={!root}
            onClick={() => {
              void (async () => {
                try {
                  const res = await call<{
                    repo: boolean;
                    branch?: string;
                    files?: { xy: string; path: string }[];
                  }>("git.status");
                  setGitInfo(res);
                  setStatus({
                    kind: "ok",
                    text: res.repo
                      ? `git ${res.branch ?? "?"} · ${res.files?.length ?? 0} change(s)`
                      : "Not a git repo",
                  });
                } catch (e) {
                  report(e);
                }
              })();
            }}
          >
            Git
          </button>
          <button
            disabled={!root || !active}
            onClick={() => {
              void (async () => {
                if (!active) return;
                try {
                  const res = await call<{ restored: string[]; skipped: unknown[] }>(
                    "file.revert",
                    { path: active },
                  );
                  setStatus({
                    kind: "ok",
                    text:
                      res.restored.length > 0
                        ? `Reverted ${active}`
                        : `Skipped ${active}`,
                  });
                  const file = await call<ReadFile>("file.read", { path: active });
                  setTabs((prev) =>
                    prev.map((t) =>
                      t.path === active
                        ? { ...t, content: file.content, hash: file.hash, dirty: false }
                        : t,
                    ),
                  );
                } catch (e) {
                  report(e);
                }
              })();
            }}
          >
            Revert file
          </button>
          <button
            disabled={!root}
            onClick={() => {
              void (async () => {
                try {
                  const res = await call<{ restored: string[]; skipped: unknown[] }>(
                    "session.revert",
                  );
                  setStatus({
                    kind: "ok",
                    text: `Reverted ${res.restored.length} file(s); skipped ${res.skipped.length}`,
                  });
                } catch (e) {
                  report(e);
                }
              })();
            }}
          >
            Revert session
          </button>
          {root ?? "no workspace"}
          {` · tier ${execTier}`}
          {activeTab?.dirty ? " · unsaved" : ""}
          {lastSeq ? ` · seq ${lastSeq}` : ""}
        </span>
      </footer>
    </div>
  );
}

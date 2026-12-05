import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  call,
  CoreFault,
  type Entry,
  type Opened,
  type ReadFile,
  type Written,
} from "./lib/core";

// The editor is ~3 MB of JavaScript. Loading it lazily lets the window paint first,
// which is the difference between a 300 ms start and a 1.5 s one.
const CodeEditor = lazy(() => import("./lib/editor"));

type Status = { kind: "idle" | "ok" | "error" | "busy"; text: string };

type TreeNodeProps = {
  entry: Entry;
  depth: number;
  tree: Record<string, Entry[]>;
  active: string | null;
  onToggle: (entry: Entry) => void;
  onOpen: (entry: Entry) => void;
};

function TreeNode({ entry, depth, tree, active, onToggle, onOpen }: TreeNodeProps) {
  const expanded = tree[entry.path] !== undefined;
  const children = tree[entry.path] ?? [];
  return (
    <>
      <div
        className={`row${active === entry.path ? " active" : ""}`}
        style={{ paddingLeft: 8 + depth * 12 }}
        onClick={() => (entry.is_dir ? onToggle(entry) : onOpen(entry))}
        title={entry.path}
      >
        <span className="tw">{entry.is_dir ? (expanded ? "v" : ">") : "·"}</span>
        <span className="name">{entry.name}</span>
      </div>
      {entry.is_dir && expanded
        ? children.map((child) => (
            <TreeNode
              key={child.path}
              entry={child}
              depth={depth + 1}
              tree={tree}
              active={active}
              onToggle={onToggle}
              onOpen={onOpen}
            />
          ))
        : null}
    </>
  );
}

export default function App() {
  const [root, setRoot] = useState<string | null>(null);
  const [tree, setTree] = useState<Record<string, Entry[]>>({});
  const [openPath, setOpenPath] = useState<string | null>(null);
  const [doc, setDoc] = useState<{ content: string; hash: string } | null>(null);
  const [dirty, setDirty] = useState(false);
  const [status, setStatus] = useState<Status>({ kind: "idle", text: "Ready" });

  const docRef = useRef(doc);
  docRef.current = doc;
  const pathRef = useRef(openPath);
  pathRef.current = openPath;

  const report = useCallback((e: unknown) => {
    const text = e instanceof CoreFault ? `${e.code}: ${e.message}` : String(e);
    setStatus({ kind: "error", text });
  }, []);

  // Say hello to the core on startup. If the core cannot start, the user finds out
  // before opening a folder rather than after.
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const info = await call<{ name: string; version: string; protocol: number }>("hello");
        if (!cancelled) {
          setStatus({ kind: "ok", text: `${info.name} ${info.version} · protocol ${info.protocol}` });
        }
      } catch (e) {
        if (!cancelled) report(e);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [report]);

  const openFolder = useCallback(async () => {
    const picked = await openDialog({ directory: true, multiple: false, title: "Open a workspace" });
    if (typeof picked !== "string") return;
    try {
      setStatus({ kind: "busy", text: "Opening workspace" });
      const opened = await call<Opened>("workspace.open", { path: picked });
      setRoot(opened.root);
      setTree({ "": opened.entries });
      setOpenPath(null);
      setDoc(null);
      setDirty(false);
      setStatus({ kind: "ok", text: opened.root });
    } catch (e) {
      report(e);
    }
  }, [report]);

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
        setStatus({ kind: "busy", text: `Reading ${entry.path}` });
        const file = await call<ReadFile>("file.read", { path: entry.path });
        setOpenPath(file.path);
        setDoc({ content: file.content, hash: file.hash });
        setDirty(false);
        setStatus({ kind: "ok", text: `${file.path} · ${file.hash.slice(0, 15)}` });
      } catch (e) {
        report(e);
      }
    },
    [report],
  );

  const save = useCallback(async () => {
    const current = docRef.current;
    const path = pathRef.current;
    if (!current || !path) return;
    try {
      setStatus({ kind: "busy", text: "Saving" });
      const written = await call<Written>("file.write", {
        path,
        content: current.content,
        expected_hash: current.hash,
      });
      setDoc({ content: current.content, hash: written.hash });
      setDirty(false);
      setStatus({ kind: "ok", text: `Saved ${written.bytes} bytes · ${written.hash.slice(0, 15)}` });
    } catch (e) {
      if (e instanceof CoreFault && e.code === "CONFLICT") {
        setStatus({
          kind: "error",
          text: `${e.message}. Reopen the file to take the version on disk.`,
        });
      } else {
        report(e);
      }
    }
  }, [report]);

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
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [save, openFolder]);

  const rows = tree[""] ?? [];

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="sidebar-head">
          <button onClick={() => void openFolder()}>Open folder</button>
          <span className="hint">Ctrl+O</span>
        </div>
        <div className="tree">
          {root === null ? (
            <p className="empty">No workspace open.</p>
          ) : (
            rows.map((entry) => (
              <TreeNode
                key={entry.path}
                entry={entry}
                depth={0}
                tree={tree}
                active={openPath}
                onToggle={(e) => void toggleDir(e)}
                onOpen={(e) => void openFile(e)}
              />
            ))
          )}
        </div>
      </aside>

      <main className="main">
        <div className="tabbar">
          <span className={`tab${openPath ? "" : " muted"}`}>
            {openPath ? `${dirty ? "* " : ""}${openPath}` : "No file open"}
          </span>
          <button className="save" disabled={!dirty} onClick={() => void save()}>
            Save
          </button>
        </div>
        <div className="editor">
          {doc ? (
            <Suspense fallback={<div className="placeholder">Loading editor</div>}>
              <CodeEditor
                path={openPath ?? "untitled"}
                value={doc.content}
                onChange={(value) => {
                  setDoc((prev) => (prev ? { ...prev, content: value } : prev));
                  setDirty(true);
                }}
              />
            </Suspense>
          ) : (
            <div className="placeholder">
              <p>Open a folder, then pick a file.</p>
              <p className="muted">
                M0 is one file at a time. Tabs, the agent and the diff panel come in M1 to M2.
              </p>
            </div>
          )}
        </div>
      </main>

      <footer className={`status ${status.kind}`}>
        <span className="status-text">{status.text}</span>
        <span className="status-meta">
          {root ?? "no workspace"}
          {dirty ? " · unsaved" : ""}
        </span>
      </footer>
    </div>
  );
}

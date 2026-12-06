import { useEffect, useRef } from "react";
import * as monaco from "monaco-editor";
import editorWorker from "monaco-editor/esm/vs/editor/editor.worker?worker";
import { loader } from "@monaco-editor/react";
import { languageOf, registerToml } from "./language";
import { applyEmacsPreset, applyVimPreset, type KeymapMode } from "./keymaps";

(self as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
  getWorker() {
    return new editorWorker();
  },
};

loader.config({ monaco });

export type ViewState = monaco.editor.ICodeEditorViewState | null;

type Props = {
  path: string;
  value: string;
  onChange: (value: string) => void;
  onViewState?: (path: string, state: ViewState) => void;
  initialViewState?: ViewState;
  keymap: KeymapMode;
  minimap: boolean;
  onSave?: () => void;
  reveal?: { line: number; column: number; nonce: number } | null;
};

const models = new Map<string, monaco.editor.ITextModel>();

export function getOrCreateModel(path: string, value: string): monaco.editor.ITextModel {
  const existing = models.get(path);
  if (existing && !existing.isDisposed()) {
    if (existing.getValue() !== value) {
      existing.setValue(value);
    }
    return existing;
  }
  const model = monaco.editor.createModel(value, languageOf(path), monaco.Uri.parse(`gade:///${path}`));
  models.set(path, model);
  return model;
}

export function disposeModel(path: string): void {
  const m = models.get(path);
  if (m) {
    m.dispose();
    models.delete(path);
  }
}

export default function CodeEditor({
  path,
  value,
  onChange,
  onViewState,
  initialViewState,
  keymap,
  minimap,
  onSave,
  reveal,
}: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const keymapDisposables = useRef<monaco.IDisposable[]>([]);
  const pathRef = useRef(path);
  pathRef.current = path;

  useEffect(() => {
    registerToml(monaco);
    if (!containerRef.current) return;

    const editor = monaco.editor.create(containerRef.current, {
      model: getOrCreateModel(path, value),
      theme: "vs-dark",
      fontSize: 13,
      minimap: { enabled: minimap },
      scrollBeyondLastLine: false,
      automaticLayout: true,
      tabSize: 2,
    });
    editorRef.current = editor;

    if (initialViewState) {
      editor.restoreViewState(initialViewState);
    }

    const sub = editor.onDidChangeModelContent(() => {
      const model = editor.getModel();
      if (model) onChange(model.getValue());
    });

    return () => {
      onViewState?.(pathRef.current, editor.saveViewState());
      keymapDisposables.current.forEach((d) => d.dispose());
      keymapDisposables.current = [];
      sub.dispose();
      editor.dispose();
      editorRef.current = null;
    };
    // Mount once; path/model swaps happen below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const editor = editorRef.current;
    if (!editor) return;
    onViewState?.(pathRef.current, editor.saveViewState());
    const model = getOrCreateModel(path, value);
    if (editor.getModel() !== model) {
      editor.setModel(model);
      if (initialViewState) editor.restoreViewState(initialViewState);
    } else if (model.getValue() !== value) {
      const pos = editor.getPosition();
      model.setValue(value);
      if (pos) editor.setPosition(pos);
    }
    pathRef.current = path;
  }, [path, value, initialViewState, onViewState]);

  useEffect(() => {
    const editor = editorRef.current;
    if (!editor) return;
    editor.updateOptions({ minimap: { enabled: minimap } });
  }, [minimap]);

  const revealNonce = reveal?.nonce;
  const revealLine = reveal?.line;
  const revealColumn = reveal?.column;
  useEffect(() => {
    if (revealNonce == null || revealLine == null || revealColumn == null) return;
    const editor = editorRef.current;
    if (!editor) return;
    const max = editor.getModel()?.getLineCount() ?? revealLine;
    const lineNumber = Math.max(1, Math.min(revealLine, max));
    editor.revealLineInCenter(lineNumber);
    editor.setPosition({ lineNumber, column: Math.max(1, revealColumn) });
    editor.focus();
  }, [revealNonce, revealLine, revealColumn]);

  useEffect(() => {
    const editor = editorRef.current;
    if (!editor) return;
    keymapDisposables.current.forEach((d) => d.dispose());
    keymapDisposables.current = [];
    if (keymap === "vim") {
      keymapDisposables.current = applyVimPreset({ editor, monaco, save: onSave });
    } else if (keymap === "emacs") {
      keymapDisposables.current = applyEmacsPreset({ editor, monaco, save: onSave });
    }
  }, [keymap, onSave]);

  return <div className="monaco-host" ref={containerRef} />;
}

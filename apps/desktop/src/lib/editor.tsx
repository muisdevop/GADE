import * as monaco from "monaco-editor";
import editorWorker from "monaco-editor/esm/vs/editor/editor.worker?worker";
import { Editor, loader } from "@monaco-editor/react";
import { languageOf } from "./language";

// Monaco is bundled, not fetched from a CDN: the app must work offline and must not
// depend on a third-party host at run time (D-09).
(self as unknown as { MonacoEnvironment: unknown }).MonacoEnvironment = {
  getWorker() {
    return new editorWorker();
  },
};

loader.config({ monaco });

type Props = {
  path: string;
  value: string;
  onChange: (value: string) => void;
};

/**
 * Loaded lazily (see App.tsx) so the window paints before ~3 MB of editor arrives.
 * TODO(M1): import `editor.api` plus only the language contributions we list, instead
 * of the whole basic-languages set.
 */
export default function CodeEditor({ path, value, onChange }: Props) {
  return (
    <Editor
      language={languageOf(path)}
      value={value}
      theme="vs-dark"
      onChange={(next) => onChange(next ?? "")}
      options={{
        fontSize: 13,
        minimap: { enabled: true },
        scrollBeyondLastLine: false,
        automaticLayout: true,
        tabSize: 2,
      }}
    />
  );
}

import type * as monaco from "monaco-editor";

const BY_EXTENSION: Record<string, string> = {
  ts: "typescript",
  tsx: "typescript",
  js: "javascript",
  jsx: "javascript",
  mjs: "javascript",
  json: "json",
  rs: "rust",
  py: "python",
  go: "go",
  java: "java",
  kt: "kotlin",
  c: "c",
  h: "c",
  cpp: "cpp",
  cs: "csharp",
  php: "php",
  rb: "ruby",
  md: "markdown",
  css: "css",
  html: "html",
  yml: "yaml",
  yaml: "yaml",
  toml: "toml",
  sh: "shell",
  bash: "shell",
  zsh: "shell",
  sql: "sql",
  xml: "xml",
};

/**
 * Language id for Monaco. Kept free of any Monaco import so that the shell does not
 * pull the editor into its startup chunk.
 */
export function languageOf(path: string): string {
  const name = path.split("/").pop() ?? path;
  if (name === "Dockerfile") return "dockerfile";
  const ext = name.includes(".") ? name.split(".").pop()!.toLowerCase() : "";
  return BY_EXTENSION[ext] ?? "plaintext";
}

/** Register a small Monarch tokenizer for TOML (R0.1). */
export function registerToml(monacoApi: typeof monaco): void {
  if (monacoApi.languages.getLanguages().some((l) => l.id === "toml")) return;
  monacoApi.languages.register({ id: "toml", extensions: [".toml"] });
  monacoApi.languages.setMonarchTokensProvider("toml", {
    tokenizer: {
      root: [
        [/#.*$/, "comment"],
        [/\[.*?\]/, "type"],
        [/[A-Za-z0-9_-]+(?=\s*=)/, "variable"],
        [/"([^"\\]|\\.)*"/, "string"],
        [/'([^'\\]|\\.)*'/, "string"],
        [/\b(true|false)\b/, "keyword"],
        [/\d+(\.\d+)?/, "number"],
      ],
    },
  });
}

/** R0.1 languages loaded explicitly via monaco basic-languages paths when available. */
export const R01_LANGS = [
  "typescript",
  "javascript",
  "python",
  "rust",
  "go",
  "json",
  "yaml",
  "markdown",
  "html",
  "css",
  "shell",
] as const;

import type * as monaco from "monaco-editor";

export type KeymapMode = "default" | "vim" | "emacs";

type Ctx = {
  editor: monaco.editor.IStandaloneCodeEditor;
  monaco: typeof monaco;
  save?: () => void;
};

const yank: { text: string } = { text: "" };

/** In-repo Vim-ish motion preset (not a full vim). */
export function applyVimPreset(ctx: Ctx): monaco.IDisposable[] {
  const { editor, monaco: m } = ctx;
  const disposables: monaco.IDisposable[] = [];
  let mode: "normal" | "insert" = "insert";

  const add = (keybinding: number, run: () => void, when?: string) => {
    disposables.push(
      editor.addAction({
        id: `gade-vim-${keybinding}-${disposables.length}`,
        label: "vim",
        keybindings: [keybinding],
        precondition: when,
        run: () => {
          if (mode === "normal" || when === undefined) run();
        },
      }),
    );
  };

  disposables.push(
    editor.onKeyDown((e) => {
      if (mode === "insert") {
        if (e.keyCode === m.KeyCode.Escape) {
          mode = "normal";
          e.preventDefault();
          e.stopPropagation();
        }
        return;
      }
      // normal mode
      const key = e.browserEvent.key;
      if (key === "i") {
        mode = "insert";
        e.preventDefault();
        e.stopPropagation();
      } else if (key === "h") {
        editor.trigger("vim", "cursorLeft", null);
        e.preventDefault();
      } else if (key === "l") {
        editor.trigger("vim", "cursorRight", null);
        e.preventDefault();
      } else if (key === "j") {
        editor.trigger("vim", "cursorDown", null);
        e.preventDefault();
      } else if (key === "k") {
        editor.trigger("vim", "cursorUp", null);
        e.preventDefault();
      } else if (key === "x") {
        editor.trigger("vim", "deleteRight", null);
        e.preventDefault();
      }
    }),
  );

  void add;
  return disposables;
}

/** Emacs-ish preset: C-f/b/n/p/a/e, C-k, C-y, C-x C-s. */
export function applyEmacsPreset(ctx: Ctx): monaco.IDisposable[] {
  const { editor, monaco: m, save } = ctx;
  const disposables: monaco.IDisposable[] = [];

  const chord = (keys: number[], run: () => void, id: string) => {
    disposables.push(
      editor.addAction({
        id,
        label: id,
        keybindings: keys,
        run: () => run(),
      }),
    );
  };

  const C = m.KeyMod.CtrlCmd;
  chord([C | m.KeyCode.KeyF], () => editor.trigger("emacs", "cursorRight", null), "gade-emacs-f");
  chord([C | m.KeyCode.KeyB], () => editor.trigger("emacs", "cursorLeft", null), "gade-emacs-b");
  chord([C | m.KeyCode.KeyN], () => editor.trigger("emacs", "cursorDown", null), "gade-emacs-n");
  chord([C | m.KeyCode.KeyP], () => editor.trigger("emacs", "cursorUp", null), "gade-emacs-p");
  chord([C | m.KeyCode.KeyA], () => editor.trigger("emacs", "cursorHome", null), "gade-emacs-a");
  chord([C | m.KeyCode.KeyE], () => editor.trigger("emacs", "cursorEnd", null), "gade-emacs-e");
  chord(
    [C | m.KeyCode.KeyK],
    () => {
      const sel = editor.getSelection();
      const model = editor.getModel();
      if (!sel || !model) return;
      const lineEnd = model.getLineMaxColumn(sel.positionLineNumber);
      const range = new m.Range(
        sel.positionLineNumber,
        sel.positionColumn,
        sel.positionLineNumber,
        lineEnd,
      );
      yank.text = model.getValueInRange(range);
      editor.executeEdits("emacs", [{ range, text: "" }]);
    },
    "gade-emacs-k",
  );
  chord(
    [C | m.KeyCode.KeyY],
    () => {
      const sel = editor.getSelection();
      if (!sel) return;
      editor.executeEdits("emacs", [{ range: sel, text: yank.text }]);
    },
    "gade-emacs-y",
  );
  chord(
    [C | m.KeyCode.KeyX, C | m.KeyCode.KeyS],
    () => {
      save?.();
    },
    "gade-emacs-save",
  );

  return disposables;
}

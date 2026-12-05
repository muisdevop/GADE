import { invoke } from "@tauri-apps/api/core";

export type Entry = { name: string; path: string; is_dir: boolean };
export type Opened = { root: string; entries: Entry[] };
export type ReadFile = { path: string; content: string; hash: string };
export type Written = { path: string; hash: string; bytes: number };

type CoreResponse<T> = {
  id: number;
  ok: boolean;
  result?: T;
  error?: { code: string; message: string };
};

/** A structured failure from the core. `code` is stable; the message is for humans. */
export class CoreFault extends Error {
  readonly code: string;

  constructor(code: string, message: string) {
    super(message);
    this.name = "CoreFault";
    this.code = code;
  }
}

/**
 * One call to the core. The core is a separate process (D-13); this is the only door
 * the window has to the file system.
 */
export async function call<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  const response = await invoke<CoreResponse<T>>("core_call", { method, params });
  if (!response.ok) {
    throw new CoreFault(response.error?.code ?? "UNKNOWN", response.error?.message ?? "core error");
  }
  return response.result as T;
}

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  Entry,
  EventEnvelope,
  Opened,
  ReadFile,
  Response,
  Written,
} from "./protocol.gen";

export type { Entry, EventEnvelope, Opened, ReadFile, Written };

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
  const response = await invoke<Response>("core_call", { method, params });
  if (!response.ok) {
    throw new CoreFault(response.error?.code ?? "UNKNOWN", response.error?.message ?? "core error");
  }
  return response.result as T;
}

/** Restart gade-core after a crash (window survives; session reopens via workspace.open). */
export async function restartCore(): Promise<{ running: boolean; pid?: number }> {
  return invoke("core_restart");
}

/** Open another workspace window. A second window on the same folder attaches to that folder's core. */
export async function openNewWindow(): Promise<string> {
  return invoke("open_new_window");
}

/** Subscribe to unsolicited core events (file.changed, search.hit, …). */
export async function onCoreEvent(handler: (event: EventEnvelope) => void): Promise<UnlistenFn> {
  return listen<EventEnvelope>("core-event", (e) => {
    const payload = e.payload;
    if (payload && typeof payload === "object" && "type" in payload && !("ok" in payload)) {
      handler(payload as EventEnvelope);
    }
  });
}

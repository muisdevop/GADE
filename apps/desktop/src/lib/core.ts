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

/** Human text for a core fault, a Tauri invoke rejection, or anything thrown on the bridge. */
export function faultText(e: unknown): string {
  if (e instanceof CoreFault) {
    const detail = e.message.trim() ? e.message : "core error";
    return e.code ? `${e.code}: ${detail}` : detail;
  }
  if (typeof e === "string" && e.trim()) return e;
  if (e instanceof Error && e.message.trim()) return e.message;
  if (e && typeof e === "object" && "message" in e) {
    const message = (e as { message?: unknown }).message;
    if (typeof message === "string" && message.trim()) return message;
  }
  return "Core call failed";
}

type IpcInvoke = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

const MISSING_IPC =
  "The desktop bridge is not available. Use the GADE desktop window. A browser tab pointed at the Vite dev server cannot run commands or save keys.";

/** True when a pasted value is bridge/error text rather than an API token. */
export function faultyKeyReason(value: string): string | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  const upper = trimmed.toUpperCase();
  if (upper.includes("NO_IPC")) return "NO_IPC";
  if (upper.includes("TAURI IPC") || upper.includes("INVOKE BRIDGE") || upper.includes("__TAURI")) {
    return "Tauri IPC";
  }
  if (
    upper.includes("CORE CALL FAILED") ||
    upper.includes("PROVIDER HTTP ERROR") ||
    upper.includes("INVALID HEADER") ||
    upper.startsWith("SECRETS:") ||
    upper.startsWith("BAD_KEY:")
  ) {
    return "error text";
  }
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);
    if (code < 33 || code > 126) return "error text";
  }
  return null;
}

function missingIpc(): CoreFault {
  return new CoreFault("NO_IPC", MISSING_IPC);
}

function isMissingInvoke(error: unknown): boolean {
  return error instanceof TypeError && String(error.message).includes("reading 'invoke'");
}

/** The object `@tauri-apps/api` calls. Absent in a normal browser, and briefly during webview startup. */
function bridgeInvoke(): IpcInvoke | undefined {
  const view = window as Window & {
    __TAURI_INTERNALS__?: { invoke?: IpcInvoke };
    __TAURI__?: { core?: { invoke?: IpcInvoke } };
  };
  // Prefer the official import once the webview has injected internals. `withGlobalTauri`
  // also exposes `window.__TAURI__.core.invoke` for the same bridge.
  if (typeof view.__TAURI_INTERNALS__?.invoke === "function" && typeof invoke === "function") {
    return invoke as IpcInvoke;
  }
  if (typeof view.__TAURI__?.core?.invoke === "function") {
    return view.__TAURI__.core.invoke;
  }
  if (typeof view.__TAURI_INTERNALS__?.invoke === "function") {
    return view.__TAURI_INTERNALS__.invoke;
  }
  return undefined;
}

async function resolveInvoke(): Promise<IpcInvoke> {
  let fn = bridgeInvoke();
  const deadline = Date.now() + 1500;
  while (!fn && Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 50));
    fn = bridgeInvoke();
  }
  if (!fn) throw missingIpc();
  return fn;
}

async function ipc<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  const fn = await resolveInvoke();
  try {
    return await fn<T>(cmd, args);
  } catch (error) {
    if (isMissingInvoke(error)) throw missingIpc();
    throw error;
  }
}

/**
 * One call to the core. The core is a separate process (D-13); this is the only door
 * the window has to the file system.
 */
export async function call<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  const response = await ipc<Response>("core_call", { method, params });
  if (!response || typeof response !== "object") {
    throw new CoreFault("BAD_RESPONSE", "The core returned an empty response.");
  }
  if (!response.ok) {
    throw new CoreFault(response.error?.code ?? "UNKNOWN", response.error?.message ?? "core error");
  }
  return response.result as T;
}

/** Restart gade-core after a crash (window survives; session reopens via workspace.open). */
export async function restartCore(): Promise<{ running: boolean; pid?: number }> {
  return ipc("core_restart");
}

/** Open another workspace window. A second window on the same folder attaches to that folder's core. */
export async function openNewWindow(): Promise<string> {
  return ipc("open_new_window");
}

/** Subscribe to unsolicited core events (file.changed, search.hit, …). */
export async function onCoreEvent(handler: (event: EventEnvelope) => void): Promise<UnlistenFn> {
  await resolveInvoke();
  try {
    return await listen<EventEnvelope>("core-event", (e) => {
      const payload = e.payload;
      if (payload && typeof payload === "object" && "type" in payload && !("ok" in payload)) {
        handler(payload as EventEnvelope);
      }
    });
  } catch (error) {
    if (isMissingInvoke(error)) throw missingIpc();
    throw error;
  }
}

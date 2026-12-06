export type SavedTask = {
  id: string;
  title: string;
  workspace: string | null;
  updatedAt: number;
  messages: { role: string; content: string }[];
};

const KEY = "gade.tasks.v1";
const ARCHIVE_KEY = "gade.tasks.archive.v1";
const HEAT_KEY = "gade.heatmap.v1";

export function loadTasks(): SavedTask[] {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as SavedTask[];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export function saveTasks(tasks: SavedTask[]): void {
  localStorage.setItem(KEY, JSON.stringify(tasks.slice(0, 80)));
}

export function upsertTask(task: SavedTask): SavedTask[] {
  const prev = loadTasks().filter((t) => t.id !== task.id);
  const next = [task, ...prev].sort((a, b) => b.updatedAt - a.updatedAt);
  saveTasks(next);
  return next;
}

export function removeTask(id: string): SavedTask[] {
  const next = loadTasks().filter((t) => t.id !== id);
  saveTasks(next);
  return next;
}

export function loadArchived(): SavedTask[] {
  try {
    const raw = localStorage.getItem(ARCHIVE_KEY);
    const parsed = raw ? (JSON.parse(raw) as SavedTask[]) : [];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

export function archiveTask(id: string): SavedTask[] {
  const current = loadTasks();
  const task = current.find((row) => row.id === id);
  const next = current.filter((row) => row.id !== id);
  saveTasks(next);
  if (task) {
    const archived = [task, ...loadArchived().filter((row) => row.id !== id)].slice(0, 80);
    localStorage.setItem(ARCHIVE_KEY, JSON.stringify(archived));
  }
  return next;
}

export function restoreArchived(id: string): SavedTask[] {
  const task = loadArchived().find((row) => row.id === id);
  const archived = loadArchived().filter((row) => row.id !== id);
  localStorage.setItem(ARCHIVE_KEY, JSON.stringify(archived));
  if (!task) return loadTasks();
  return upsertTask({ ...task, updatedAt: Date.now() });
}

/** Mark today as active in a GitHub-style heatmap (local only). */
export function bumpHeatmap(): Record<string, number> {
  const map = loadHeatmap();
  const day = new Date().toISOString().slice(0, 10);
  map[day] = (map[day] ?? 0) + 1;
  localStorage.setItem(HEAT_KEY, JSON.stringify(map));
  return map;
}

export function loadHeatmap(): Record<string, number> {
  try {
    const raw = localStorage.getItem(HEAT_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as Record<string, number>;
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

export function heatmapDays(weeks = 28): { date: string; count: number }[] {
  const map = loadHeatmap();
  const out: { date: string; count: number }[] = [];
  const today = new Date();
  const total = weeks * 7;
  for (let i = total - 1; i >= 0; i--) {
    const d = new Date(today);
    d.setDate(today.getDate() - i);
    const key = d.toISOString().slice(0, 10);
    out.push({ date: key, count: map[key] ?? 0 });
  }
  return out;
}

import { useMemo, useRef, useState, useEffect, type ReactNode, type CSSProperties } from "react";

type Props<T> = {
  items: T[];
  rowHeight: number;
  height: number;
  renderRow: (item: T, index: number) => ReactNode;
  className?: string;
};

/** Tiny windowed list — no third-party virtualizer. */
export function VirtualList<T>({ items, rowHeight, height, renderRow, className }: Props<T>) {
  const ref = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const onScroll = () => setScrollTop(el.scrollTop);
    el.addEventListener("scroll", onScroll);
    return () => el.removeEventListener("scroll", onScroll);
  }, []);

  const { start, end, offset } = useMemo(() => {
    const start = Math.max(0, Math.floor(scrollTop / rowHeight) - 5);
    const visible = Math.ceil(height / rowHeight) + 10;
    const end = Math.min(items.length, start + visible);
    return { start, end, offset: start * rowHeight };
  }, [scrollTop, rowHeight, height, items.length]);

  const total = items.length * rowHeight;
  const slice = items.slice(start, end);

  return (
    <div ref={ref} className={className} style={{ height, overflow: "auto", position: "relative" }}>
      <div style={{ height: total, position: "relative" }}>
        <div style={{ position: "absolute", top: offset, left: 0, right: 0 } as CSSProperties}>
          {slice.map((item, i) => (
            <div key={start + i} style={{ height: rowHeight }}>
              {renderRow(item, start + i)}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

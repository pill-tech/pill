// Which radio of a group the arrows go to. No page here, so the unit tests read it.

/** The arrows over a group of radios `cols` wide: which one is next, or null for any other key. */
export function radioStep(key: string, at: number, count: number, cols = 1, rtl = false): number | null {
  const wrap = (i: number) => ((i % count) + count) % count;
  switch (key) {
    case "ArrowRight":
      return wrap(at + (rtl ? -1 : 1));
    case "ArrowLeft":
      return wrap(at + (rtl ? 1 : -1));
    case "ArrowDown":
      return at + cols < count ? at + cols : at % cols;
    case "ArrowUp": {
      if (at >= cols) return at - cols;
      const last = Math.floor((count - 1) / cols) * cols + at;
      return last < count ? last : last - cols;
    }
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

// A sheet that gives way to what one of its rows opens. A sheet stands over the whole page (the browser's top layer), and
// a file opened from it does not move the address, which is what closes a sheet (K18): the file would come up behind it,
// and a long paste, a sheet of its own, on top of it. So whatever opens over the screen or beside the thread asks here
// first. Without imports: the openers' stores are read, and tested, without a page.

let up: (() => Promise<void>) | null = null;
let going: Promise<void> | null = null;

/** The sheet up now gives way by `leave`: closes, and says when the page has the focus again. Returns how to take it back. */
export function givesWay(leave: () => Promise<void>): () => void {
  up = leave;
  return () => {
    if (up === leave) up = null;
  };
}

/** Closes the sheet that is in the way: settles once it has let go of the page, or null when none is. */
export function sheetAway(): Promise<void> | null {
  if (going || !up) return going;
  const leave = up;
  up = null;
  return (going = leave().finally(() => (going = null)));
}

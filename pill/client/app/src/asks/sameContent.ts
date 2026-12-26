/**
 * Whether two readings of an ask's row show the same: a memo's `equals`. Every write of the row (a part answered on
 * another device, the device's copy arriving after the hub's record) makes its lists anew, and a list of new objects is
 * drawn again: words picked in it, and what a block had loaded, would go with no word of it changed.
 */
export const sameContent = (a: unknown, b: unknown): boolean => a === b || JSON.stringify(a) === JSON.stringify(b);

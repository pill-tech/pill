// How many of a currency's digits are its minor unit's (ISO 4217): the hub's own table
// (`crates/hub/src/integrations/preflight/hosted/bind.rs` `minor_digits`), which an approval's amounts are compared by.
// `Intl` has another count for some (it draws IQD, HUF and IDR with none), so a card drawn by it would show another amount
// than the one approved. `test/ask-currency.test.mjs` holds the two tables together. Pure.

const NONE = ["BIF", "CLP", "DJF", "GNF", "ISK", "JPY", "KMF", "KRW", "PYG", "RWF", "UGX", "UYI", "VND", "VUV", "XAF", "XOF", "XPF"];
const THREE = ["BHD", "IQD", "JOD", "KWD", "LYD", "OMR", "TND"];
const FOUR = ["CLF", "UYW"];

export function minorDigits(currency: string): number {
  const code = currency.trim().toUpperCase();
  return NONE.includes(code) ? 0 : THREE.includes(code) ? 3 : FOUR.includes(code) ? 4 : 2;
}

/** An amount in minor units, in its currency: `$25.00`. With no currency, the figure alone. */
export function minorWords(amount: number, currency: string): string {
  const code = currency.trim().toUpperCase();
  const digits = minorDigits(code);
  const major = amount / 10 ** digits;
  if (!code) return major.toFixed(digits);
  try {
    return new Intl.NumberFormat(undefined, { style: "currency", currency: code, minimumFractionDigits: digits, maximumFractionDigits: digits }).format(major);
  } catch {
    return `${major.toFixed(digits)} ${code}`;
  }
}

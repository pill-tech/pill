// Splits run-tests.mjs's files into shards, for a pass too long for one machine: `--shard 3/8` is the third of eight.
// A file's shard comes from its path alone, never its place in the list. By place, one test file added or removed
// would move the files after it to other shards, and green-main-watch.mjs, which bisects a red shard over commits that
// add test files, would blame the commit that moved a red test in. It tells by this file whether a commit has shards.
import { createHash } from "node:crypto";

/** `k/n`, both from 1, as { k, n }. */
export function parseShard(text) {
  const [, k, n] = /^([1-9]\d{0,3})\/([1-9]\d{0,3})$/.exec(text ?? "")?.map(Number) ?? [];
  if (!k || k > n) throw new Error(`--shard is K/N, whole numbers with 1 <= K <= N, not ${text ?? "nothing"}`);
  return { k, n };
}

/** The shard of `n` a file is in, from 1. */
export const shardOf = (file, n) => (createHash("sha256").update(file).digest().readUInt32BE(0) % n) + 1;

/** The passes with this shard's files alone; a pass it has none of is left out. A shard with no file at all is an error, never a pass. */
export function shardPasses(list, { k, n }) {
  const total = list.reduce((sum, p) => sum + p.files.length, 0);
  if (n > total) throw new Error(`--shard ${k}/${n}: more shards than the ${total} test files`);
  const mine = list.map((p) => ({ ...p, files: p.files.filter((f) => shardOf(f, n) === k) }));
  if (mine.every((p) => p.files.length === 0)) throw new Error(`--shard ${k}/${n}: none of the ${total} test files is in it; use fewer shards`);
  // A pass with no file before the split stays, for runPasses to fail on.
  return mine.filter((p, i) => p.files.length > 0 || list[i].files.length === 0);
}

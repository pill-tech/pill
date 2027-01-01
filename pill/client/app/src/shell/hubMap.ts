// What a page keeps of one hub's things by id, beyond the screens that show them: forgotten with the hub, and held to the
// newest `most`, so a day in the Inbox never piles them up. Pure but for the hub switch (`hubSwitch.ts`).

import { onHubSwitch } from "./hubSwitch";

export interface HubMap<V> {
  get(id: string): V | undefined;
  /** Kept as the newest, whether or not it was there before. */
  set(id: string, value: V): void;
  delete(id: string): void;
  clear(): void;
}

export function hubMap<V>(most = 50): HubMap<V> {
  const kept = new Map<string, V>();
  onHubSwitch(() => kept.clear());
  return {
    get: (id) => kept.get(id),
    set: (id, value) => {
      kept.delete(id);
      kept.set(id, value);
      while (kept.size > most) kept.delete(kept.keys().next().value!);
    },
    delete: (id) => void kept.delete(id),
    clear: () => kept.clear(),
  };
}

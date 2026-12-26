// The one registry of this device's terminals, on the running client (`the()`), made on first use.
import { the } from "../sync";
import { createRegistry } from "./registry";
import type { Registry } from "./registry";

let made: Registry | null = null;
let on: unknown = null;

/** The registry for the client running now: a new one after a sign-out starts another client. */
export function terminals(): Registry {
  const client = the();
  if (!made || on !== client) {
    made = createRegistry(client);
    on = client;
  }
  return made;
}

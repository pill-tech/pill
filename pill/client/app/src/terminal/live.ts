// The one registry of this device's terminals, on the running client (`the()`), made on first use.
import { the } from "../sync";
import { createOwed } from "./owed";
import { createRegistry } from "./registry";
import type { Registry } from "./registry";

/** The terminals still to be closed on machines that were away, on the client running as each is asked. */
export const owed = createOwed({ close: (t) => the().terminalClose({ node: t.node, terminalId: t.id }) });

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

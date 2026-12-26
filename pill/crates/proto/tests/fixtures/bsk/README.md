# Real `bsk` output

Printed by the released `bsk` (Linux x86_64, BrowserSkill's helper) in a throwaway VM on 2026-12-23, beside its store extension 0.7.1, and copied as printed. Read by `src/integrations_exec.rs`'s and `crates/node`'s tests; never edit one by hand, capture it again.

- `doctor --json` exits 1 whenever a check fails, no browser connected included; its JSON is still on stdout.
- `doctor` and `browsers` start the service themselves, so a stopped service is never reported. `*-service-cannot-start` is with port 52800 taken by another program (`browsers` then exits 2 and prints an object, not a list).
- Only `daemon devices --json` says which browser is paired: `status` is `active` (also seen: `unactivated`, a link not used, and `revoked`), and `browser_id` is the browser's `instance_id`.

Which browser is which, by `browser_version`: 159 with `chrome` is Chrome, 159 with `edge` Edge, 142 Opera, 156 Vivaldi, 162 Chromium. Vivaldi and Chromium say `chrome`, and so do Brave and Chrome Beta. In the five, Vivaldi is the one not paired; in the three, Chromium is.

# The external agent skill

What a personal agent outside Pill (Grok Bot, Meta Muse, Instinct, Claude Duet, ChatGPT Dots, Manus, OpenClaw, or any
with a shell and Node 20) downloads to pair with a hub and work in it as its member's paired device.

- `SKILL.md`: the instructions the agent reads.
- `pill-agent.mjs`: the client, one file with no dependencies: a command line, and an MCP server on stdio (`mcp`).
  Built from `src/` and committed, since the hub and pill.link serve it as it is. Never edit it.
- `src/`: its sources. The PLK2 tunnel, the link reader and the frames' names are `../client/sync/src`'s own, so there
  is one copy of the cryptography. A change there that alters the bundle needs `npm run build` here too.

```bash
npm ci
npm run build   # writes pill-agent.mjs
npm test        # types, that pill-agent.mjs is what src/ builds, and the tests
```

`test/agent.test.mjs` runs the built file against a hub made up in `test/hub.mjs`. `test/real-hub.test.mjs` runs it
against the real `pill-hub` and `pill-link`, named by `PILL_HUB_BIN` and `PILL_LINK_BIN`, and is skipped without them.
`test/inputs-coverage.test.mjs` fails when the sources or tests take in a file whose change would not have the merge
train run these tests (`touchesAgentSkill` in `../scripts/pill-merge-train.mjs`, the one file it leaves out, with what
that imports).

It talks to nothing but the hub or relay its pairing link names. The device's token is kept in
`~/.pill-agent/config.json` (0600), and dropped once the hub says the device is no longer paired.

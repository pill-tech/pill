// "Use existing sign-in on Studio" on a real `pill-node` (integrations-live-node.mjs), for its browser test and pictures:
// the files the person's own CLIs keep in the node's home, made up, and stand-ins for `gh` and `aws` that answer the
// integration's own check by the credential they are run with. Nothing between the page and the machine is stood in for:
// the hub orders the node, which reads those files, copies them and runs the check.
//
// In the node's marks folder: `hold` keeps a check waiting while it is there, `checking` is made as one begins, and
// `revoked` turns every credential down.

import { chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { liveNode } from "./integrations-live-node.mjs";

const here = dirname(fileURLToPath(import.meta.url));
export const GH_TOKEN = "gho_e2eexampletoken0123456789abcdef";
export const AWS_SECRET = "e2eExampleSecretKey/0123456789abcdefghij";
/** Another account's, put in the person's file by `signInAs`. */
export const GH_TOKEN_2 = "gho_e2esecondtoken0123456789abcdef";
export const FEATURE = { PILL_HUB_FEATURES: "local_signin_adopt" };
export const FEATURE_OFF = { PILL_HUB_FEATURES: "-local_signin_adopt" };

const put = (file, text, mode) => {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, text);
  chmodSync(file, mode);
};

export async function signedInNode(app, name = "Live studio") {
  const live = await liveNode(app, { name });
  const D = `'${live.dir}'`;
  const wait = `: > ${D}/checking; while [ -f ${D}/hold ]; do sleep 0.1; done`;
  const programs = {
    github: ["gh", "gh", `#!/bin/sh\n${wait}\nif [ -f ${D}/revoked ] || { [ "$GH_TOKEN" != "${GH_TOKEN}" ] && [ "$GH_TOKEN" != "${GH_TOKEN_2}" ]; }; then echo "gh: Bad credentials (HTTP 401) $GH_CONFIG_DIR" >&2; exit 1; fi\necho '{"login":"octocat-e2e"}'\n`],
    aws: ["aws", "aws/dist/aws", `#!/bin/sh\n${wait}\nif [ -f ${D}/revoked ] || [ "$AWS_SECRET_ACCESS_KEY" != "${AWS_SECRET}" ] || [ -z "$AWS_ACCESS_KEY_ID" ]; then echo 'An error occurred (InvalidClientTokenId)' >&2; exit 254; fi\necho '{"Account":"123456789012"}'\n`],
  };
  for (const [id, [program, at, script]] of Object.entries(programs)) {
    const m = JSON.parse(readFileSync(resolve(here, `../../../plugins/integrations/${id}/pill-plugin.json`), "utf8"));
    put(join(live.data, "integrations", "bin", program), script, 0o755);
    // Where the node keeps the pinned release: the sheet's own install links this one, and downloads none.
    put(join(live.data, "integrations", "installs", m.id, m.install.version, at), script, 0o755);
  }
  signInAs(live, "octocat-e2e", GH_TOKEN);
  put(join(live.home, ".aws/credentials"), `[default]\naws_access_key_id = AKIAE2EEXAMPLE000001\naws_secret_access_key = ${AWS_SECRET}\n`, 0o600);
  return live;
}

/** The person signs in to GitHub's own CLI as `user`. */
export const signInAs = (live, user, token) =>
  put(join(live.home, ".config/gh/hosts.yml"), `github.com:\n    git_protocol: https\n    users:\n        ${user}:\n            oauth_token: ${token}\n    user: ${user}\n    oauth_token: ${token}\n`, 0o600);

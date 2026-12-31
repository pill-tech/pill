// What runs somewhere: servers, containers, sites and their deployments, monitors and incidents, simulators. A list each,
// under the columns a person reads it by, out of records too deep or too wide for the universal table (an instance is
// inside a reservation, its name among its tags). What no line here names is left to the universal reading, which reads a
// plain list (DNS records, buckets, namespaces) as it is.

import { sizeWords } from "../../../files/progress";
import type { Fact } from "../types";
import { counted } from "../words";
import { at, bagsAt, clockAt, col, countOfWords, factRows, factsSection, gridView, isWhole, isoAt, linkFact, listAt, markdownRows, numAt, oneLine, ranFor, rowsIn, rowsOrOne, stateWord, textAt, wholeJson } from "./records";
import type { Column, View } from "./records";
import { bag, flagFacts, flagOf, labelOf, shellLine, trimOf, word, wordsOf } from "./universal";
import type { Bag, Call, CliCall, Kept, ToolCall } from "./universal";

const text = (label: string, ...paths: string[]): Column => ({ label, of: (r) => oneLine(textAt(r, ...paths)) });
const mono = (label: string, ...paths: string[]): Column => ({ label, of: (r) => textAt(r, ...paths), as: "mono" });
const state = (...paths: string[]): Column => ({ label: col("status"), of: (r) => stateWord(textAt(r, ...paths)) });
const time = (label: string, ...paths: string[]): Column => ({ label, of: (r) => isoAt(r, ...paths), as: "time" });
const bytes = (label: string, ...paths: string[]): Column => ({ label, of: (r) => (numAt(r, ...paths) === undefined ? "" : sizeWords(numAt(r, ...paths)!)) });
/** A host a service names with no scheme, as its page. */
const site = (v: string): string => (/^[\w-]{1,63}(?:\.[\w-]{1,63}){1,8}$/.test(v) ? `https://${v}` : v);

const asked = (c: CliCall): Fact[] => flagFacts(c);
/** A list of a program's under these columns, counted in its own words. */
function listed(call: CliCall, rows: Bag[] | null, columns: readonly Column[], pageOf?: (r: Bag) => unknown, words: readonly string[] = call.words): View | null {
  return rows && gridView(rows, countOfWords(words, rows.length), columns, asked(call), pageOf);
}

// ------------------------------------------------------------------------------------------------------ Cloudflare

function cloudflare(call: CliCall, output: string, how: Kept): View | null {
  if (!call.words.includes("list")) return null;
  const [noun = ""] = call.words;
  const deployments = call.words.includes("deployments");
  if (!deployments && !/^(?:zones|workers|pages)$/.test(noun)) return null;
  const rows = rowsIn(output, how, ["deployments"]);
  if (deployments)
    return listed(call, rows, [
      { label: col("name"), of: (r) => oneLine(textAt(r, "deployment_trigger.metadata.commit_message", "annotations.workers/message", "short_id") || textAt(r, "id").slice(0, 8), 100) },
      text(col("environment"), "environment"),
      state("latest_stage.status"),
      mono(col("branch"), "deployment_trigger.metadata.branch"),
      text(col("author"), "author_email", "source"),
      time(col("created"), "created_on"),
    ], (r) => r.url);
  if (noun === "zones") return call.words.length === 2 ? listed(call, rows, [text(col("name"), "name"), state("status"), text(col("plan"), "plan.name"), { label: col("paused"), of: (r) => r.paused === true, as: "flag" }, time(col("updated"), "modified_on")]) : null;
  if (noun === "workers" && call.words.length === 2)
    return listed(call, rows, [text(col("name"), "name", "id"), { label: col("domains"), of: (r) => bagsAt(r, "references.domains").map((d) => textAt(d, "hostname")).join(", "), as: "mono" }, time(col("updated"), "deployed_on", "updated_on", "modified_on")]);
  if (noun === "pages" && !call.words.some((w) => /^(?:domains|secrets)$/.test(w)))
    return listed(call, rows, [
      text(col("name"), "name"),
      { label: col("domains"), of: (r) => listAt(r, "domains").map(word).filter(Boolean).join(", "), as: "mono" },
      state("latest_deployment.latest_stage.status"),
      text(col("framework"), "framework"),
      mono(col("branch"), "production_branch"),
      time(col("updated"), "latest_deployment.modified_on", "created_on"),
    ], (r) => site(textAt(r, "subdomain")));
  return null;
}

// ------------------------------------------------------------------------------------------------------------- AWS

const nameTag = (r: Bag): string => textAt(bagsAt(r, "Tags").find((t) => t.Key === "Name"), "Value");
/** An ARN's own name: what stands last in it. */
const tail = (arn: string): string => arn.slice(Math.max(arn.lastIndexOf("/"), arn.lastIndexOf(":")) + 1);

/** How many tasks run of how many are wanted; "" where the answer has neither, "–" for the one it has not. */
function tasksOf(r: Bag): string {
  const [on, wanted] = [numAt(r, "runningCount"), numAt(r, "desiredCount")];
  return on === undefined && wanted === undefined ? "" : `${on ?? "–"}/${wanted ?? "–"}`;
}

const AWS: Readonly<Record<string, { keys: string[]; cols: () => Column[] }>> = {
  "ecs describe-services": { keys: ["services"], cols: () => [text(col("name"), "serviceName"), state("status"), { label: col("tasks"), of: tasksOf }, text(col("type"), "launchType"), time(col("created"), "createdAt")] },
  "ecs describe-clusters": { keys: ["clusters"], cols: () => [text(col("name"), "clusterName"), state("status"), { label: col("tasks"), of: (r) => numAt(r, "runningTasksCount"), as: "num" }] },
  "ecs describe-tasks": { keys: ["tasks"], cols: () => [{ label: col("name"), of: (r) => tail(textAt(r, "taskDefinitionArn")) }, state("lastStatus"), text(col("cpu"), "cpu"), text(col("memory"), "memory"), text(col("zone"), "availabilityZone"), time(col("started"), "startedAt", "createdAt")] },
  "lambda list-functions": { keys: ["Functions"], cols: () => [text(col("name"), "FunctionName"), text(col("runtime"), "Runtime", "PackageType"), { label: col("memory"), of: (r) => (numAt(r, "MemorySize") === undefined ? "" : `${numAt(r, "MemorySize")} MB`) }, bytes(col("size"), "CodeSize"), time(col("updated"), "LastModified")] },
  "s3api list-objects-v2": { keys: ["Contents"], cols: () => [mono(col("name"), "Key"), bytes(col("size"), "Size"), text(col("type"), "StorageClass"), time(col("updated"), "LastModified")] },
  "rds describe-db-instances": { keys: ["DBInstances"], cols: () => [text(col("name"), "DBInstanceIdentifier"), state("DBInstanceStatus"), { label: col("version"), of: (r) => [textAt(r, "Engine"), textAt(r, "EngineVersion")].filter(Boolean).join(" ") }, mono(col("type"), "DBInstanceClass"), text(col("zone"), "AvailabilityZone"), time(col("created"), "InstanceCreateTime")] },
  "logs describe-log-groups": { keys: ["logGroups"], cols: () => [mono(col("name"), "logGroupName"), bytes(col("size"), "storedBytes"), time(col("created"), "creationTime")] },
  "cloudwatch describe-alarms": { keys: ["MetricAlarms"], cols: () => [text(col("name"), "AlarmName"), state("StateValue"), text(col("cause"), "StateReason"), time(col("updated"), "StateUpdatedTimestamp")] },
  "cloudformation describe-stacks": { keys: ["Stacks"], cols: () => [text(col("name"), "StackName"), state("StackStatus"), time(col("updated"), "LastUpdatedTime", "CreationTime")] },
};

/** Switches of the AWS CLI's that take no value, though a word may follow one (`s3 ls --human-readable s3://ledger`). */
const BARE = new Set(["human-readable", "summarize", "no-sign-request", "no-paginate", "no-verify-ssl"]);
function settled(c: CliCall): CliCall {
  const words = [...c.words];
  const flags = c.flags.map(([k, v]): CliCall["flags"][number] => (BARE.has(k) && v !== true ? (words.push(v), [k, true]) : [k, v]));
  return { ...c, words, flags };
}
/** Whether an answer is a secret under no name of its own (`--query SecretString --output text`): it is Raw's alone. */
function isBareSecret(op: string, call: CliCall, output: string, how: Kept): boolean {
  if (!/^secretsmanager (?:batch-get-secret-value|get-secret-value|get-random-password)$/.test(op)) return false;
  const query = flagOf(call, "query");
  return query ? /secret|password|[*@]/i.test(query) : !bag(wholeJson(output, how));
}

function aws(given: CliCall, output: string, how: Kept): View | null {
  const call = settled(given);
  const op = call.words.slice(0, 2).join(" ");
  if (isBareSecret(op, call, output, how)) return { sections: factsSection([{ k: labelOf("SecretString"), v: "\u2026" }]) };
  if (op === "ec2 describe-instances") {
    const held = rowsIn(output, how, ["Reservations"]);
    if (!held?.every((r) => Array.isArray(r.Instances))) return null;
    return listed(call, held.flatMap((r) => bagsAt(r, "Instances")), [
      { label: col("name"), of: (r) => nameTag(r) || textAt(r, "InstanceId") },
      state("State.Name"),
      mono(col("type"), "InstanceType"),
      { label: col("address"), of: (r) => textAt(r, "PublicIpAddress", "PrivateIpAddress"), as: "mono" },
      text(col("zone"), "Placement.AvailabilityZone"),
      time(col("started"), "LaunchTime"),
    ]);
  }
  if (op.startsWith("s3 ls")) return s3(call, output, how);
  const own = Object.hasOwn(AWS, op) ? AWS[op]! : null;
  if (own) return listed(call, rowsIn(output, how, own.keys), own.cols(), undefined, op === "s3api list-objects-v2" ? ["object", "list"] : call.words);
  // A list of nothing but ARNs: what each names.
  const json = bag(wholeJson(output, how));
  const arns = json && Object.values(json).filter(Array.isArray);
  if (arns?.length !== 1 || !arns[0]!.length || !arns[0]!.every((x) => typeof x === "string" && x.startsWith("arn:"))) return null;
  return listed(call, arns[0]!.map((arn) => ({ arn })), [{ label: col("name"), of: (r) => tail(word(r.arn)) }]);
}

/** `aws s3 ls`: a bucket a line by the day it was made, or what is in one, its size before it. The hour is its host's own, so the day is said. */
function s3(call: CliCall, output: string, how: Kept): View | null {
  if (!isWhole(output, how)) return null;
  const inside = call.words.length > 2;
  // `1.2 MiB` where it was asked for so, else a count of bytes; a name may start as either does.
  const line = call.flags.some(([k]) => k === "human-readable") ? /^(\d{1,15}(?:\.\d{1,3})? (?:Bytes?|[KMGTPE]iB)) (.+)$/ : /^(\d{1,15}) (.+)$/;
  const rows: Bag[] = [];
  for (const l of output.split("\n")) {
    if (!l.trim() || /^(?:Total Objects:| *Total Size:)/.test(l)) continue;
    const under = /^ +PRE (\S.*)$/.exec(l);
    const m = under ? null : /^(\d{4}-\d\d-\d\d) \d\d:\d\d:\d\d +(\S.*)$/.exec(l);
    if (!under && !m) return null;
    const sized = m && inside ? line.exec(m[2]!) : null;
    if (m && inside && !sized) return null;
    rows.push(under ? { name: under[1] } : { name: sized ? sized[2] : m![2], size: sized ? (/\D/.test(sized[1]!) ? sized[1] : sizeWords(Number(sized[1]))) : "", day: m![1] });
  }
  const view = listed(call, rows, [mono(col("name"), "name"), text(col("size"), "size"), text(col("date"), "day")], undefined, [inside ? "object" : "bucket", "list"]);
  // As they are read here: a switch says no address, and the address is said where the command is, wherever it was given.
  return view && { ...view, subject: { text: wordsOf(call), mono: true, command: true }, facts: asked(call) };
}

// ------------------------------------------------------------------------------------------- Vercel, Docker, servers

function vercel(call: CliCall, output: string, how: Kept): View | null {
  const [noun = "list", verb = ""] = call.words;
  if (/^(?:list|ls)$/.test(noun))
    return listed(call, rowsIn(output, how, ["deployments"]), [
      text(col("name"), "name"),
      state("state", "readyState"),
      { label: col("environment"), of: (r) => (Object.hasOwn(r, "target") ? stateWord(textAt(r, "target") || "preview") : "") },
      { label: col("branch"), of: (r) => textAt(r, "meta.githubCommitRef", "meta.gitlabCommitRef"), as: "mono" },
      text(col("author"), "creator.username"),
      time(col("created"), "createdAt", "created"),
    ], (r) => site(textAt(r, "url")), ["deployment", "list"]);
  if (/^projects?$/.test(noun) && /^(?:list|ls)$/.test(verb)) return listed(call, rowsIn(output, how, ["projects"]), [text(col("name"), "name"), time(col("updated"), "updatedAt")], (r) => site(textAt(r, "latestProductionUrl")), ["project", "list"]);
  return null;
}

/** A container's ports, each once: Docker says one for every address it is on. */
const portsOf = (said: string): string => [...new Set(said.split(", ").map((p) => p.replace(/^(?:\[::\]|0\.0\.0\.0|:::)(?::|(?=\d))/, "")))].join(", ");
function docker(call: CliCall, output: string, how: Kept): View | null {
  const words = /^(?:container|image|compose)$/.test(call.words[0] ?? "") ? call.words.slice(1) : call.words;
  const [verb = ""] = words;
  // What it printed last is what its log is opened for.
  if (verb === "logs") return { subject: null, sections: [{ kind: "console", command: shellLine([call.program, ...call.argv]), output }] };
  if (verb === "images" || (call.words[0] === "image" && verb === "ls"))
    return listed(call, rowsOrOne(output, how, [], (r) => Object.hasOwn(r, "Repository")), [mono(col("image"), "Repository"), mono(col("tag"), "Tag"), text(col("size"), "Size"), text(col("created"), "CreatedSince")], undefined, ["image", "list"]);
  if (verb !== "ps" && !(call.words[0] === "container" && verb === "ls")) return null;
  return listed(call, rowsOrOne(output, how, [], (r) => Object.hasOwn(r, "State")), [
    text(col("name"), "Names", "Name"),
    { label: col("status"), of: (r) => textAt(r, "Status") || stateWord(textAt(r, "State")) },
    mono(col("image"), "Image"),
    { label: col("ports"), of: (r) => portsOf(textAt(r, "Ports")), as: "mono" },
  ], undefined, ["container", "list"]);
}

const HCLOUD: Readonly<Record<string, () => Column[]>> = {
  server: () => [text(col("name"), "name"), state("status"), mono(col("type"), "server_type.name"), mono(col("address"), "public_net.ipv4.ip"), text(col("region"), "location.name", "datacenter.location.name"), time(col("created"), "created")],
  volume: () => [text(col("name"), "name"), state("status"), { label: col("size"), of: (r) => (numAt(r, "size") === undefined ? "" : `${numAt(r, "size")} GB`) }, text(col("region"), "location.name"), time(col("created"), "created")],
};
function hetzner(call: CliCall, output: string, how: Kept): View | null {
  const noun = trimOf(call.words[0] ?? "", "s");
  return call.words[1] === "list" && Object.hasOwn(HCLOUD, noun) ? listed(call, rowsIn(output, how), HCLOUD[noun]!()) : null;
}

function proxmox(call: CliCall, output: string, how: Kept): View | null {
  const noun = call.words[0] ?? "";
  if (call.words[1] !== "list" || !/^(?:vm|ct|node|guest)$/.test(noun)) return null;
  const share: Column = { label: col("cpu"), of: (r) => (numAt(r, "cpu") === undefined ? "" : `${Math.round(numAt(r, "cpu")! * 100)}%`) };
  const rows = rowsIn(output, how);
  const one = noun === "node" ? "node" : noun === "ct" ? "container" : noun === "vm" ? "VM" : "guest";
  return rows && gridView(rows, counted(one, rows.length), [
    text(col("name"), "name", "node", "vmid"),
    state("status"),
    ...(noun === "node" ? [] : [mono(col("id"), "vmid"), mono(col("node"), "node")]),
    share,
    bytes(col("memory"), "maxmem"),
    { label: col("uptime"), of: (r) => (numAt(r, "uptime") ? ranFor(numAt(r, "uptime")! * 1000) : "") },
  ], asked(call));
}

// --------------------------------------------------------------------------------------- monitors, errors, simulators

/** What Better Stack's tools list, by their own columns: an answer of theirs is a Markdown table under a line of the request. */
const WATCHED: Readonly<Record<string, () => Column[]>> = {
  monitors: () => [text(col("name"), "pronounceable_name", "url"), state("status"), { label: col("type"), of: (r) => stateWord(textAt(r, "monitor_type")) }],
  heartbeats: () => [text(col("name"), "name"), state("status")],
  incidents: () => [text(col("name"), "name"), state("status"), text(col("cause"), "cause"), time(col("started"), "started_at")],
};
function betterStack(call: ToolCall, output: string, how: Kept): View | null {
  if (!Object.hasOwn(WATCHED, call.tool) || !isWhole(output, how)) return null;
  const rows = markdownRows(output);
  return rows && gridView(rows, countOfWords([call.tool], rows.length), WATCHED[call.tool]!(), [], (r) => (call.tool === "monitors" ? r.url : ""));
}

function sentry(call: ToolCall, output: string, how: Kept): View | null {
  const rows = /issues$/.test(call.tool) ? rowsIn(output, how, ["issues", "data"]) : null;
  return rows && gridView(rows, countOfWords([call.tool], rows.length), [
    text(col("title"), "title", "metadata.title"),
    mono(col("id"), "shortId"),
    state("status"),
    { label: col("events"), of: (r) => textAt(r, "count"), as: "num" },
    time(col("lastSeen"), "lastSeen"),
  ], [], (r) => r.permalink);
}

const PLATFORM: Readonly<Record<string, string>> = { ios: "iOS", android: "Android" };
const platform: Column = { label: "", of: (r) => (Object.hasOwn(PLATFORM, word(r.platform)) ? PLATFORM[word(r.platform)]! : word(r.platform)) };
const between = (a: string, b: string): Column => ({ label: col("duration"), of: (r) => (Date.parse(isoAt(r, b)) >= Date.parse(isoAt(r, a)) ? ranFor(Date.parse(isoAt(r, b)) - Date.parse(isoAt(r, a))) : "") });
const DEVICES: Readonly<Record<string, { key: string; one: string; cols: () => Column[] }>> = {
  list_simulators: { key: "simulators", one: "simulator", cols: () => [text(col("name"), "model"), state("status"), { ...platform, label: col("platform") }, text(col("version"), "osVersion"), between("createdAt", "releasedAt"), time(col("created"), "createdAt")] },
  list_apps: { key: "apps", one: "app", cols: () => [text(col("name"), "name", "fileName"), { ...platform, label: col("platform") }, bytes(col("size"), "sizeBytes"), time(col("created"), "createdAt")] },
  list_xcode_builds: { key: "builds", one: "build", cols: () => [text(col("name"), "app.name", "buildId"), state("status"), text(col("version"), "app.version"), between("startedAt", "completedAt"), time(col("created"), "createdAt")] },
};
function runCloud(call: ToolCall, output: string, how: Kept): View | null {
  if (Object.hasOwn(DEVICES, call.tool)) {
    const own = DEVICES[call.tool]!;
    const rows = rowsIn(output, how, [own.key]);
    return rows && gridView(rows, counted(own.one, rows.length), own.cols());
  }
  // One simulator, started or looked at: what it is, and how long it is there for.
  const one = bag(wholeJson(output, how));
  const r = one && (bag(one.simulator) ?? one);
  if (!r || !textAt(r, "model") || !textAt(r, "simulatorId")) return null;
  return { sections: factsSection([...factRows([[col("name"), textAt(r, "model")], [col("status"), stateWord(textAt(r, "status"))], [col("platform"), word(platform.of(r))], [col("version"), textAt(r, "osVersion")], [col("ends"), clockAt(r, "expiresAt")]]), ...linkFact(col("url"), at(r, "url"))]) };
}

const CLI: Readonly<Record<string, (call: CliCall, output: string, how: Kept) => View | null>> = { cloudflare, aws, vercel, docker, "hetzner-cloud": hetzner, proxmox };
const TOOLS: Readonly<Record<string, (call: ToolCall, output: string, how: Kept) => View | null>> = { "better-stack": betterStack, sentry, "run-cloud": runCloud };

/** A cloud service's call. With nothing back there is nothing of it to draw. */
export function cloud(service: string, call: Call, output: string, _state: string, how: Kept): View | null {
  if (!output.trim()) return null;
  if (call.kind === "cli") return Object.hasOwn(CLI, service) ? CLI[service]!(call, output, how) : null;
  return Object.hasOwn(TOOLS, service) ? TOOLS[service]!(call, output, how) : null;
}

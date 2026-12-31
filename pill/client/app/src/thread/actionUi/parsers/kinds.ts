// The kinds of thing a command works on, each as one: what a count may be of. Any other word of a command may be
// somebody's own, and is counted as rows. The node's own lists (`KINDS`, `SERVICES`, `ACRONYMS`,
// `crates/node/src/action_label.rs`), held to them word for word by `test/action-ui-universal.test.mjs`.

export const KINDS: ReadonlySet<string> = new Set(
  (
    "access account action activity addon address agent alarm alert alerting alias analytics annotation app application approval architecture article " +
    "artifact assignment asset attachment attribute audience audit auth authorization autoscaler autoscaling backend backup balance balancer bill billing " +
    "binding block board booking branch broadcast bucket budget bug build cache calendar caller calls campaign card cart catalog category cert certificate " +
    "change channel charge check chart chat checkout client cluster code collaborator collection column comment commit company component compute config " +
    "configuration connection connector consumer contact container content contract conversation cost coupon credential credit cron currency customer cycle " +
    "daemonset dashboard data database dataset deal definition delivery deploy deployment detail device directory discount disk dispute distribution doc " +
    "document domain draft drive droplet dyno edge email employee endpoint engine entity entitlement entry env envelope environment error estimate event " +
    "exception execution expense experiment export extension feature feed field file filter finding firewall flag flavor flight folder form forecast " +
    "function gateway gist gpu graph group health heartbeat history hold hook host hostname identity image import inbox incident index indices ingress " +
    "initiative insight instance integration inventory invite invitation invocation invoice issue item iteration job journal key keyspace label lead " +
    "library license limit line link load location lock log logging machine mail mailbox manifest member membership memory merchant message meta metadata " +
    "method metric migration milestone model module monitor monitoring namespace network node note notebook notification number object offer operation " +
    "opportunity option order org organization origin output owner package page parameter participant password payload payment intent payout people " +
    "permission person phone pipeline plan platform plugin pod policy pool port portfolio post preference prefix preset price pricing principal product " +
    "profile project promotion property provider proxy pull purchase query queue quota quote rate reaction recipe record recording recovery redirect refund " +
    "region registry release reminder replica replicaset replication replay repo report repository request reservation resolver resource response result " +
    "review revision role rollout room route router routing row rule ruleset run runner runtime sandbox schedule schema scope score screen script secret " +
    "section security segment sender sequence series server serverless service serviceaccount session setting shipment site sleep snapshot snippet source " +
    "space span sprint stack stage state statefulset statement statistics stats status step storage store story stream subdomain subnet subscriber " +
    "subscription summary suppression survey system tab table tag target task tax team template tenant test text thread ticket time timeline timer token " +
    "topic total trace track traffic transaction transcript transfer trigger tunnel type upstream usage user value variable variant vault vendor version " +
    "video view virtual voice volume warehouse webapp webhook wiki widget worker workflow workload workout workspace zone"
  ).split(" "),
);
export const SERVICES: ReadonlySet<string> = new Set((
  "r2 d1 s3 s3api s3control ec2 k8s v1 v2 v3 ipv4 ipv6 http2 http3 oauth2 route53 elbv2 wafv2 sesv2 apigatewayv2 p12 x509 db2"
).split(" "));
export const ACRONYMS: ReadonlySet<string> = new Set((
  "dns r2 d1 kv cdn waf ssl tls ssh api apis iam s3 ec2 ecs ecr eks rds sqs sns ses sts kms vpc vpcs vpn vps db dbs sql pr prs mr mrs ci ip ips url urls " +
  "vm vms id ids http https mcp oauth jwt pdf csv json yaml sdk cli crm ai ml llm sso sms ipv4 ipv6 cloudformation cloudwatch dynamodb kubernetes ssm acm " +
  "elb elbv2 route53 secretsmanager"
).split(" "));

/** Whether a word is a kind of thing, as one or many; every part of one put together (`payment_intents`) is (`is_kind`). */
export const isKind = (word: string): boolean =>
  word.split(/[-_]/).every((w) => KINDS.has(w) || SERVICES.has(w) || ACRONYMS.has(w) || (w.endsWith("s") && KINDS.has(w.slice(0, -1))) || (w.endsWith("es") && KINDS.has(w.slice(0, -2))) || (w.endsWith("ies") && KINDS.has(`${w.slice(0, -3)}y`)));

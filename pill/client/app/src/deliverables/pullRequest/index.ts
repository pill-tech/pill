// The Native PR Deliverable Card (NI-W2): a pull request on GitHub or Forgejo, or a merge request on GitLab, kept as a
// deliverable (`application/vnd.pill.pull-request+json`), one revision per snapshot that changed, drawn by one adapter in
// every placement, with its Approve, Request changes and Merge where the member reads it whole and in Inbox.

export { pullRequestAdapter, PR_MOST, actsHere, settlePrAnswer, refreshPr, actOnPr } from "./PullRequestAdapter";
export { PullRequestCard, PrActionBar, PrFault } from "./PullRequestCard";
export { PullRequestCompare } from "./PrCompare";
export { orderedChecks } from "./prVisual";
export type { PrPlacement, PullRequestCardProps, PrActionBarProps, PrActResult } from "./PullRequestCard";
export { ForgeMark } from "./forgeMark";
export { notePrSnapshot, prSnapshotOf, newestOf, newerSnapshot } from "./prStore";
export * from "./prTypes";

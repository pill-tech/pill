// Where the app may speak plain http (and plain ws), read from the shells' own config: this machine, the local network
// and the tailnet, never anywhere else. iOS and the Mac say so in App Transport Security (local networking, and the
// tailnet's two ranges, which iOS 17 and macOS 14 read as CIDR keys); Android, whose config cannot name a range, allows
// it to the phone itself alone and goes elsewhere only through its hub bridge (`LoopbackHubBridge`), held to
// `AllowedCleartextHosts`. WireGuard carries the tailnet's traffic encrypted, so plain http there carries nothing in the clear.

/** The tailnet's ranges: Tailscale's IPv4 CGNAT block and its IPv6 ULA prefix. */
export const TAILNET_RANGES = ["100.64.0.0/10", "fd7a:115c:a1e0::/48"];

/** The value after `<key>name</key>` in a plist: a string's text, `<true/>`, `<false/>` or a dict whole. */
function plistValue(xml, name) {
  const m = new RegExp(String.raw`<key>${name}</key>\s*(<string>([^<]*)</string>|<true/>|<false/>|<dict>[\s\S]*?</dict>\s*</dict>|<dict>[\s\S]*?</dict>)`).exec(xml);
  if (!m) return undefined;
  return m[2] ?? m[1];
}

/** Keys that would loosen ATS past local networking and the tailnet's plain http (ATS still honours `NSTemporary…`). */
const LOOSE = /NSAllowsArbitraryLoads|NSIncludesSubdomains|NSExceptionMinimumTLSVersion|NSExceptionRequiresForwardSecrecy|NSThirdParty\w+|NSTemporary\w+|NSRequiresCertificateTransparency/;

/** An `Info.plist`'s ATS problems (none: `[]`): anything but local networking and plain http to the tailnet's ranges. */
export function atsProblems(plist) {
  if (!plist.includes("<key>NSAppTransportSecurity</key>")) return ["no NSAppTransportSecurity"];
  const problems = [];
  const ats = plist.slice(plist.indexOf("<key>NSAppTransportSecurity</key>"));
  if (plistValue(ats, "NSAllowsLocalNetworking") !== "<true/>") problems.push("NSAllowsLocalNetworking is not true");
  const loose = LOOSE.exec(plist);
  if (loose) problems.push(`loosened: ${loose[0]}`);
  const domains = [...ats.matchAll(/<key>([^<]+)<\/key>\s*<dict>\s*<key>NSExceptionAllowsInsecureHTTPLoads<\/key>\s*<true\/>\s*<\/dict>/g)].map((m) => m[1]);
  if (JSON.stringify(domains) !== JSON.stringify(TAILNET_RANGES)) problems.push(`exception domains ${JSON.stringify(domains)}`);
  // Every domain under NSExceptionDomains, whatever its dict holds: the tailnet's two ranges and nothing else.
  const listed = plistValue(ats, "NSExceptionDomains");
  const named = listed ? [...listed.matchAll(/<key>([^<]+)<\/key>\s*<dict>/g)].map((m) => m[1]).filter((k) => k !== "NSExceptionDomains") : [];
  const extra = named.filter((k) => !TAILNET_RANGES.includes(k));
  if (extra.length) problems.push(`other exception domains ${JSON.stringify(extra)}`);
  return problems;
}

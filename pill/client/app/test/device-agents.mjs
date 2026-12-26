// Whose browser a picture is taken as: the words a screen says of this device ("this Mac"), and what another device is told
// of it, come from the agent and the platform, which a headless Chrome on Linux gives as its own.

const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.1 Safari/605.1.15";
const IPAD = "Mozilla/5.0 (iPad; CPU OS 27_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.1 Mobile/15E148 Safari/604.1";
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 27_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.1 Mobile/15E148 Safari/604.1";
export const AGENTS = { desktop: { userAgent: MAC, platform: "MacIntel" }, tablet: { userAgent: IPAD, platform: "iPad" }, phone: { userAgent: IPHONE, platform: "iPhone" }, small: { userAgent: IPHONE, platform: "iPhone" } };

/** The page of `app` (`openApp`'s) as that device's own, from its next load on. */
export const as = (app, device) => app.send("Emulation.setUserAgentOverride", AGENTS[device]);
/** The same for a page of its own (`app.page`), as what it runs first. */
export const asScript = (device) => `for (const [k, v] of Object.entries(${JSON.stringify(AGENTS[device])})) Object.defineProperty(Navigator.prototype, k, { get: () => v, configurable: true });`;

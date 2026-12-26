// The time zone pickers' pure parts: the zones listed, how a zone is named (Dubai, GMT+4), what a search finds it by,
// what is shown for a saved or unset zone, and this device's own zone. The pickers are `zones.tsx` (a native select),
// Settings' long choices and the price windows' select; a zone only named, not picked, is named by `formatZone`.
//
// Names come from the zone database's own ids and the browser's `Intl`; what neither knows (a renamed city, a zone's
// country, the words people type for a place) is kept here. A zone's offset and long name each cost a formatter, so both
// are read only when drawn or searched, once each: a picker of 420 zones costs nothing until it opens.

export const AUTO_ZONE = "auto";
export const AUTO_ZONE_NAME = "Auto-detect (System)";

export const ZONES: string[] = (() => {
  try {
    return (Intl as unknown as { supportedValuesOf(k: string): string[] }).supportedValuesOf("timeZone");
  } catch {
    return ["UTC"];
  }
})();

/** This device's own time zone. */
export function systemZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

/** A zone as a picker offers it, a fact to a place. What is read from the browser is read when drawn or searched. */
export interface ZoneOption {
  value: string;
  name: string;
  /** Its second line: its country, or whose zone it follows. */
  hint?: string;
  /** A chip beside its name: "This device". */
  tag?: string;
  /** What its row ends with: its offset. Left out where the name is the offset ("UTC"). */
  end?: string;
  /** It follows another's zone (Auto-detect): once chosen, only its name is said. */
  follows?: boolean;
  /** What else a search finds it by, never drawn. */
  keywords?: string;
}

// ------------------------------------------------------------------ what the browser does not know

/** The ids browsers still list under a zone's old name, and the UTC aliases: old, now. One place, one row. */
const RENAMED: Readonly<Record<string, string>> = {
  "Africa/Asmera": "Africa/Asmara",
  "America/Buenos_Aires": "America/Argentina/Buenos_Aires",
  "America/Catamarca": "America/Argentina/Catamarca",
  "America/Coral_Harbour": "America/Atikokan",
  "America/Cordoba": "America/Argentina/Cordoba",
  "America/Godthab": "America/Nuuk",
  "America/Indianapolis": "America/Indiana/Indianapolis",
  "America/Jujuy": "America/Argentina/Jujuy",
  "America/Louisville": "America/Kentucky/Louisville",
  "America/Mendoza": "America/Argentina/Mendoza",
  "Asia/Calcutta": "Asia/Kolkata",
  "Asia/Katmandu": "Asia/Kathmandu",
  "Asia/Rangoon": "Asia/Yangon",
  "Asia/Saigon": "Asia/Ho_Chi_Minh",
  "Atlantic/Faeroe": "Atlantic/Faroe",
  "Europe/Kiev": "Europe/Kyiv",
  "Pacific/Enderbury": "Pacific/Kanton",
  "Pacific/Ponape": "Pacific/Pohnpei",
  "Pacific/Truk": "Pacific/Chuuk",
  "Etc/UTC": "UTC",
  "Etc/UCT": "UTC",
  "Etc/Universal": "UTC",
  "Etc/Zulu": "UTC",
  "Etc/GMT": "UTC",
  GMT: "UTC",
  UCT: "UTC",
  Universal: "UTC",
  Zulu: "UTC",
};
const current = (zone: string): string => (Object.hasOwn(RENAMED, zone) ? RENAMED[zone]! : zone);


/** Cities whose id does not spell them. */
const CITIES: Readonly<Record<string, string>> = { DumontDUrville: "Dumont d'Urville", St_Johns: "St. John's", Sao_Paulo: "São Paulo" };

/** Each country's zones, by their city (tzdata's zone.tab): the country is a row's second line, and what finds it. */
const PLACES = `
  AD:Andorra AE:Dubai AF:Kabul AG:Antigua AI:Anguilla AL:Tirane AM:Yerevan AO:Luanda
  AQ:Casey,Davis,DumontDUrville,Mawson,McMurdo,Palmer,Rothera,Syowa,Troll,Vostok
  AR:Buenos_Aires,Catamarca,Cordoba,Jujuy,La_Rioja,Mendoza,Rio_Gallegos,Salta,San_Juan,San_Luis,Tucuman,Ushuaia AS:Pago_Pago AT:Vienna
  AU:Adelaide,Brisbane,Broken_Hill,Darwin,Eucla,Hobart,Lindeman,Lord_Howe,Macquarie,Melbourne,Perth,Sydney AW:Aruba AX:Mariehamn AZ:Baku BA:Sarajevo
  BB:Barbados BD:Dhaka BE:Brussels BF:Ouagadougou BG:Sofia BH:Bahrain BI:Bujumbura BJ:Porto-Novo BL:St_Barthelemy BM:Bermuda BN:Brunei BO:La_Paz
  BQ:Kralendijk
  BR:Araguaina,Bahia,Belem,Boa_Vista,Campo_Grande,Cuiaba,Eirunepe,Fortaleza,Maceio,Manaus,Noronha,Porto_Velho,Recife,Rio_Branco,Santarem,Sao_Paulo
  BS:Nassau BT:Thimphu BW:Gaborone BY:Minsk BZ:Belize
  CA:Atikokan,Blanc-Sablon,Cambridge_Bay,Creston,Dawson,Dawson_Creek,Edmonton,Fort_Nelson,Glace_Bay,Goose_Bay,Halifax,Inuvik,Iqaluit,Moncton,Rankin_Inlet,Regina,Resolute,St_Johns,Swift_Current,Toronto,Vancouver,Whitehorse,Winnipeg
  CC:Cocos CD:Kinshasa,Lubumbashi CF:Bangui CG:Brazzaville CH:Zurich CI:Abidjan CK:Rarotonga CL:Coyhaique,Easter,Punta_Arenas,Santiago CM:Douala
  CN:Shanghai,Urumqi CO:Bogota CR:Costa_Rica CU:Havana CV:Cape_Verde CW:Curacao CX:Christmas CY:Famagusta,Nicosia CZ:Prague DE:Berlin,Busingen
  DJ:Djibouti DK:Copenhagen DM:Dominica DO:Santo_Domingo DZ:Algiers EC:Galapagos,Guayaquil EE:Tallinn EG:Cairo EH:El_Aaiun ER:Asmara
  ES:Canary,Ceuta,Madrid ET:Addis_Ababa FI:Helsinki FJ:Fiji FK:Stanley FM:Chuuk,Kosrae,Pohnpei FO:Faroe FR:Paris GA:Libreville GB:London GD:Grenada
  GE:Tbilisi GF:Cayenne GG:Guernsey GH:Accra GI:Gibraltar GL:Danmarkshavn,Nuuk,Scoresbysund,Thule GM:Banjul GN:Conakry GP:Guadeloupe GQ:Malabo GR:Athens
  GS:South_Georgia GT:Guatemala GU:Guam GW:Bissau GY:Guyana HK:Hong_Kong HN:Tegucigalpa HR:Zagreb HT:Port-au-Prince HU:Budapest
  ID:Jakarta,Jayapura,Makassar,Pontianak IE:Dublin IL:Jerusalem IM:Isle_of_Man IN:Kolkata IO:Chagos IQ:Baghdad IR:Tehran IS:Reykjavik IT:Rome JE:Jersey
  JM:Jamaica JO:Amman JP:Tokyo KE:Nairobi KG:Bishkek KH:Phnom_Penh KI:Kanton,Kiritimati,Tarawa KM:Comoro KN:St_Kitts KP:Pyongyang KR:Seoul KW:Kuwait
  KY:Cayman KZ:Almaty,Aqtau,Aqtobe,Atyrau,Oral,Qostanay,Qyzylorda LA:Vientiane LB:Beirut LC:St_Lucia LI:Vaduz LK:Colombo LR:Monrovia LS:Maseru
  LT:Vilnius LU:Luxembourg LV:Riga LY:Tripoli MA:Casablanca MC:Monaco MD:Chisinau ME:Podgorica MF:Marigot MG:Antananarivo MH:Kwajalein,Majuro MK:Skopje
  ML:Bamako MM:Yangon MN:Hovd,Ulaanbaatar MO:Macau MP:Saipan MQ:Martinique MR:Nouakchott MS:Montserrat MT:Malta MU:Mauritius MV:Maldives MW:Blantyre
  MX:Bahia_Banderas,Cancun,Chihuahua,Ciudad_Juarez,Hermosillo,Matamoros,Mazatlan,Merida,Mexico_City,Monterrey,Ojinaga,Tijuana MY:Kuala_Lumpur,Kuching
  MZ:Maputo NA:Windhoek NC:Noumea NE:Niamey NF:Norfolk NG:Lagos NI:Managua NL:Amsterdam NO:Oslo NP:Kathmandu NR:Nauru NU:Niue NZ:Auckland,Chatham
  OM:Muscat PA:Panama PE:Lima PF:Gambier,Marquesas,Tahiti PG:Bougainville,Port_Moresby PH:Manila PK:Karachi PL:Warsaw PM:Miquelon PN:Pitcairn
  PR:Puerto_Rico PS:Gaza,Hebron PT:Azores,Lisbon,Madeira PW:Palau PY:Asuncion QA:Qatar RE:Reunion RO:Bucharest RS:Belgrade
  RU:Anadyr,Astrakhan,Barnaul,Chita,Irkutsk,Kaliningrad,Kamchatka,Khandyga,Kirov,Krasnoyarsk,Magadan,Moscow,Novokuznetsk,Novosibirsk,Omsk,Sakhalin,Samara,Saratov,Srednekolymsk,Tomsk,Ulyanovsk,Ust-Nera,Vladivostok,Volgograd,Yakutsk,Yekaterinburg
  RW:Kigali SA:Riyadh SB:Guadalcanal SC:Mahe SD:Khartoum SE:Stockholm SG:Singapore SH:St_Helena SI:Ljubljana SJ:Longyearbyen SK:Bratislava SL:Freetown
  SM:San_Marino SN:Dakar SO:Mogadishu SR:Paramaribo SS:Juba ST:Sao_Tome SV:El_Salvador SX:Lower_Princes SY:Damascus SZ:Mbabane TC:Grand_Turk TD:Ndjamena
  TF:Kerguelen TG:Lome TH:Bangkok TJ:Dushanbe TK:Fakaofo TL:Dili TM:Ashgabat TN:Tunis TO:Tongatapu TR:Istanbul TT:Port_of_Spain TV:Funafuti TW:Taipei
  TZ:Dar_es_Salaam UA:Kyiv,Simferopol UG:Kampala UM:Midway,Wake
  US:Adak,Anchorage,Beulah,Boise,Center,Chicago,Denver,Detroit,Honolulu,Indianapolis,Juneau,Knox,Los_Angeles,Louisville,Marengo,Menominee,Metlakatla,Monticello,New_Salem,New_York,Nome,Petersburg,Phoenix,Sitka,Tell_City,Vevay,Vincennes,Winamac,Yakutat
  UY:Montevideo UZ:Samarkand,Tashkent VA:Vatican VC:St_Vincent VE:Caracas VG:Tortola VI:St_Thomas VN:Ho_Chi_Minh VU:Efate WF:Wallis WS:Apia YE:Aden
  YT:Mayotte ZA:Johannesburg ZM:Lusaka ZW:Harare
`;

/** What people type for a country beside its name. */
const COUNTRY_WORDS: Readonly<Record<string, string>> = {
  AE: "uae emirates",
  BR: "brt",
  CD: "drc democratic republic",
  CI: "ivory coast",
  CN: "prc",
  CZ: "czech republic",
  GB: "uk great britain england scotland wales northern ireland",
  HK: "hkt",
  ID: "wib wita wit",
  KR: "republic of korea",
  MM: "burma",
  NL: "holland",
  PH: "pht",
  PK: "pkt",
  RU: "msk",
  SA: "ksa",
  SG: "sgt",
  TH: "ict",
  TR: "turkey trt",
  US: "usa america",
  VN: "ict",
};

/** Countries the browser names more formally than a second line needs. */
const COUNTRIES: Readonly<Record<string, string>> = { HK: "Hong Kong", MO: "Macao" };

/** Large cities with no zone of their own, by the city whose zone they keep. */
const NEAR: Readonly<Record<string, string>> = {
  Auckland: "wellington",
  Berlin: "munich hamburg frankfurt cologne",
  Chicago: "houston dallas austin",
  Denver: "salt lake city",
  Dubai: "abu dhabi sharjah",
  Ho_Chi_Minh: "saigon hanoi",
  Istanbul: "ankara",
  Jerusalem: "tel aviv",
  Johannesburg: "cape town pretoria durban",
  Karachi: "lahore islamabad",
  Kolkata: "calcutta mumbai bombay delhi bangalore bengaluru chennai hyderabad pune",
  Lagos: "abuja",
  London: "manchester edinburgh glasgow birmingham",
  Los_Angeles: "la san francisco seattle san diego silicon valley las vegas portland",
  Madrid: "barcelona",
  New_York: "nyc washington dc boston miami atlanta philadelphia",
  Paris: "lyon marseille",
  Riyadh: "jeddah mecca",
  Rome: "milan",
  Sao_Paulo: "rio de janeiro brasilia",
  Shanghai: "beijing shenzhen guangzhou",
  Sydney: "canberra",
  Tokyo: "osaka kyoto",
  Toronto: "ottawa montreal",
  Zurich: "geneva bern",
};

// ------------------------------------------------------------------ one zone's parts

/** An id's last part, as the tables above are keyed: `Dubai`. */
const place = (zone: string): string => current(zone).split("/").at(-1)!;

let countries: Map<string, string> | undefined;
function countryOf(zone: string): string {
  countries ??= new Map(
    PLACES.trim()
      .split(/\s+/)
      .flatMap((c) => c.slice(3).split(",").map((city) => [city, c.slice(0, 2)] as const)),
  );
  return zone.includes("/") ? (countries.get(place(zone)) ?? "") : "";
}

let regions: Intl.DisplayNames | undefined;
function countryName(code: string): string {
  if (!code) return "";
  if (COUNTRIES[code]) return COUNTRIES[code]!;
  try {
    return (regions ??= new Intl.DisplayNames("en", { type: "region" })).of(code) ?? "";
  } catch {
    return "";
  }
}

/** The city a zone is known by; two of its parts where a state tells it apart ("Knox, Indiana"). */
function cityOf(zone: string): string {
  const id = current(zone);
  const said = (part: string) => CITIES[part] ?? part.replace(/_/g, " ").replace(/^St /, "St. ");
  const [, state, city] = /^America\/(Indiana|Kentucky|North_Dakota)\/(.+)$/.exec(id) ?? [];
  if (city && city !== "Indianapolis" && city !== "Louisville") return `${said(city)}, ${said(state!)}`;
  return said(place(id));
}

/** One of `Intl`'s names for a zone at `at`; empty for a zone the browser does not know. */
function said(zone: string, style: "shortOffset" | "long", at: number | Date): string {
  try {
    return new Intl.DateTimeFormat("en-US", { timeZone: zone, timeZoneName: style }).formatToParts(at).find((p) => p.type === "timeZoneName")?.value ?? "";
  } catch {
    return "";
  }
}

const HOUR = 3_600_000;
const offsets = new Map<string, string>();
let offsetsAt = 0;
/** "GMT+4", as it is this hour: a zone moves with its clocks. */
function offsetOf(zone: string): string {
  const hour = Math.floor(Date.now() / HOUR);
  if (hour !== offsetsAt) (offsets.clear(), (offsetsAt = hour));
  let got = offsets.get(zone);
  if (got === undefined) {
    got = said(zone, "shortOffset", hour * HOUR).replace("\u2212", "-");
    if (got === "GMT" || got === "UTC") got = "GMT+0";
    offsets.set(zone, got);
  }
  return got;
}

/** A long name the browser has, never an offset standing in for one ("GMT+01:00"). */
const named = (long: string): string => (/^(GMT|UTC)\b/.test(long) ? "" : long);

/** The letters a long name goes by: Gulf Standard Time, GST; Central European Standard Time, CET; Eastern, ET too. */
function lettersOf(long: string): string {
  // Two go by other letters than their words': AKST and HST, and AKDT and HDT in summer.
  const [, us, half] = /^(Alaska|Hawaii-Aleutian) (Standard|Daylight) Time$/.exec(long) ?? [];
  if (us) return `${us === "Alaska" ? "AK" : "H"}${half![0]}T`;
  const words = /European Standard Time$/.test(long) ? long.replace("Standard ", "") : long;
  const letters = words.split(/[\s-]+/).map((w) => w[0]).join("");
  return /^(Eastern|Central|Mountain|Pacific) (Standard|Daylight) Time$/.test(long) ? `${letters} ${letters[0]}T` : letters;
}

const found = new Map<string, string>();
/** Everything a search may name a zone by: its ids, its country, near cities, its offset, and its names all year. */
function keywordsOf(zone: string): string {
  let fixed = found.get(zone);
  if (fixed === undefined) {
    const code = countryOf(zone);
    const year = new Date().getFullYear();
    const longs = [...new Set([said(zone, "long", Date.UTC(year, 0, 15)), said(zone, "long", Date.UTC(year, 6, 15))].map(named))].filter(Boolean);
    fixed = [zone, current(zone), countryName(code), COUNTRY_WORDS[code] ?? "", NEAR[place(zone)] ?? "", ...longs, ...longs.map(lettersOf)].join(" ");
    found.set(zone, fixed);
  }
  const offset = offsetOf(zone).slice(3);
  // One the browser does not know has no offset to be found by.
  if (!offset) return fixed;
  // As it is said (+4, +5:30), and as a clock writes it (+04:00, +05:30).
  const [, sign, hours, minutes] = /^([+-])(\d+)(?::(\d\d))?$/.exec(offset) ?? [];
  const both = hours ? [offset, `${sign}${hours.padStart(2, "0")}:${minutes ?? "00"}`] : [offset];
  return [fixed, ...both.flatMap((o) => [o, `UTC${o}`, `GMT${o}`])].join(" ");
}

// ------------------------------------------------------------------ a zone, named

const collator = new Intl.Collator("en");

/** Whether the browser can read a zone. */
const readable = (zone: string): boolean => offsetOf(zone) !== "";

/**
 * What a zone is called: "Dubai", "St. John's", "UTC". A zone that is an offset alone (`Etc/GMT-4`, whose sign is the
 * other way round) is that offset. One the browser does not know is said as it is.
 */
export function zoneName(zone: string): string {
  if (!zone) return "";
  if (current(zone) === "UTC") return "UTC";
  if (!readable(zone)) return zone.replace(/_/g, " ");
  return /^Etc\/GMT[+-]\d/.test(zone) ? offsetOf(zone) : cityOf(zone);
}

/** Its offset now: "GMT+4"; "UTC" is its own. Empty for a zone the browser does not know. */
const zoneEnd = (zone: string): string => (zone && current(zone) === "UTC" ? "UTC" : zone && offsetOf(zone));

/** A zone in one line of text, where its parts have no place of their own: "Dubai (GMT+4)", "UTC". */
export function formatZone(zone: string): string {
  const [name, end] = [zoneName(zone), zoneEnd(zone)];
  return end && end !== name ? `${name} (${end})` : name;
}

/** A zone as an option: its name, its country under it, its offset at the row's end, and what finds it. */
export function zoneEntry(zone: string, tag?: string): ZoneOption {
  return {
    value: zone,
    tag,
    get name() {
      return zoneName(zone);
    },
    get hint() {
      return countryName(countryOf(zone)) || undefined;
    },
    get end() {
      const end = zoneEnd(zone);
      return end && end !== zoneName(zone) ? end : undefined;
    },
    get keywords() {
      return keywordsOf(zone);
    },
  };
}

/**
 * This device's zone, then every other by its city: each place once, with `keep` (the saved zone, the one in use)
 * among them where the browser's list lacks it, and spelled as it was saved.
 */
function zonesFrom(keep: readonly string[]): { device: ZoneOption; rest: ZoneOption[] } {
  const by = new Map<string, string>();
  for (const z of [...keep, systemZone(), "UTC", ...ZONES]) if (z && z !== AUTO_ZONE && !by.has(current(z))) by.set(current(z), z);
  const mine = by.get(current(systemZone()))!;
  const rest = [...by.values()].filter((z) => z !== mine).map((z) => [cityOf(z), z] as const);
  rest.sort((a, b) => collator.compare(a[0], b[0]) || (a[1] < b[1] ? -1 : 1));
  return { device: zoneEntry(mine, "This device"), rest: rest.map(([, z]) => zoneEntry(z)) };
}

/** A sheet's list: its fixed rows, then the saved zone where it is none of them, so the check is in sight as it opens. */
function led(fixed: ZoneOption[], saved: string, rest: ZoneOption[]): ZoneOption[] {
  const at = rest.findIndex((o) => o.value === saved);
  return at < 0 ? [...fixed, ...rest] : [...fixed, rest[at]!, ...rest.filter((_, i) => i !== at)];
}

// ------------------------------------------------------------------ the pickers' lists

/** Auto-detect, which follows the zone of `whose` machine: on `zone` now, once that is known. */
const auto = (whose: string, zone?: string): ZoneOption => ({
  value: AUTO_ZONE,
  name: AUTO_ZONE_NAME,
  hint: `Follows ${whose}`,
  follows: true,
  get end() {
    return (zone && zoneEnd(zone)) || undefined;
  },
});

/**
 * The workspace's "Time zone": this device's zone first, then Auto-detect (System), which follows the hub's machine's
 * (`hub`, once it has said which), then the saved one, then the rest.
 */
export function workspaceZoneOptions(saved: string, hub?: string): ZoneOption[] {
  const { device, rest } = zonesFrom([saved]);
  return led([device, auto("this hub", hub)], saved, rest);
}

/**
 * The zone the hub's machine is on, from `settings.defaults`; empty while it is not known. `in_use` is that zone only while
 * the hub has the workspace on auto: set to another, it is that one.
 */
export const hubZoneOf = (tz?: { is_auto?: boolean; system?: string | null; in_use?: string }): string => tz?.system || (tz?.is_auto ? tz.in_use : "") || "";

/** The hub's own zone in one line of text: "This hub (Dubai)"; "This hub" until it has said which it is on. */
export const hubZoneName = (zone?: string): string => (zone ? `This hub (${zoneName(zone)})` : "This hub");

/** The hub's own zone as an option, unset: its place under it, its offset at the row's end, once it has said which. */
const hubEntry = (zone: string): ZoneOption => ({
  value: "",
  name: "This hub",
  get hint() {
    return zoneName(zone) !== zoneEnd(zone) ? zoneName(zone) : undefined;
  },
  get end() {
    return zoneEnd(zone) || undefined;
  },
});

/**
 * The options where Auto-detect is this device's zone, followed as it moves: this device's zone, Auto-detect, the hub's
 * own where the picker offers it (`hub`: the zone it is on, empty until it has said), the saved one, then the rest, with
 * the saved zone and the zone in use kept in it when the list lacks them.
 */
export function zoneOptions(saved: string, hub?: string, inUse?: string): ZoneOption[] {
  const { device, rest } = zonesFrom([saved, inUse ?? ""]);
  return led([device, auto("this device", device.value), ...(hub === undefined ? [] : [hubEntry(hub)])], saved, rest);
}

/** The zones alone, for a native select, whose options are text: this device's in a group of its own at the top. */
export function zoneGroups(saved: string, inUse?: string): Array<{ label: string; options: Array<{ value: string; name: string }> }> {
  const { device, rest } = zonesFrom([saved, inUse ?? ""]);
  const said = (options: ZoneOption[]) => options.map((o) => ({ value: o.value, name: formatZone(o.value) }));
  return [
    { label: "This device", options: said([device]) },
    { label: "Time zones", options: said(rest) },
  ];
}

/**
 * What a picker shows: Auto-detect only once picked on this device; else the saved zone; unset, the hub's own zone
 * where offered (`""`), else the zone in use.
 */
export function zoneShown(o: { auto: boolean | null; value: string; inUse?: string; hubDefault?: boolean }): string {
  if (o.auto === true) return AUTO_ZONE;
  if (o.value) return o.value;
  return o.hubDefault ? "" : o.inUse || "UTC";
}

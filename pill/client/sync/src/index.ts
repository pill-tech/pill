// The client's half of the feed. A page calls `Pill`; the worker runs
// `worker.js`; everything else is theirs.

export { Pill, PairError, pair, pairRelay, signOutDevice, DICTATION_PCM_RATE, DICTATION_CHUNK_MOST, DICTATION_CHUNKED_AUDIO } from "./client.js";
export type { PageNote, PageText, RelayPairedDevice, TerminalEvent, TerminalLocalEvent } from "./client.js";
export { TERMINAL_INPUT_ANOTHER_HUB, TERMINAL_INPUT_HELD_BYTES, TERMINAL_INPUT_HELD_FULL, TERMINAL_INPUT_HELD_MOST } from "./client.js";
export { DEFAULT_RELAY, E2E_KEY_MISMATCH, PairLinkError, RELAY_DIAL_MOST, RELAY_MAX_MESSAGE, RELAY_MAX_QUEUED, TunnelError, closeOf, connectionOf, e2eSocket, parsePairLink, relayLineUrl, relaySocket } from "./relay.js";
export type { DirectPairLink, HubConnection, PairLink, RelayPairLink, RelayTarget, TunnelOptions } from "./relay.js";
export type { PairAbout, PairedDevice, Port, StartOptions, ThreadWatch, Sent, SignInLinkGiven, VerificationRequiredGiven, BoardGot, BoardReadAsk, BoardEvent, BoardChange, BoardAt, DeliverablesEvent } from "./client.js";
export { ENVELOPE, Pacer, RELAY_IN_FLIGHT, RELAY_MESSAGE_MOST, RELAY_SMALL, TOO_LARGE_FOR_RELAY, base64Cost, base64Most, relayCost } from "./pace.js";
export type { Turn } from "./pace.js";
export { LISTS } from "./lists.js";
export { AUTO_LOCALE, CODE_FONTS, CUSTOM_THEMES_MAX, CUSTOM_THEME_NAME_MAX, CUSTOM_THEME_PREFIX, DEFAULT_ACCENT, DEFAULT_MEMBER_UI_PREFS, DEFAULT_SEARCH_ORDER, DEFAULT_SIDEBAR_ORDER, DEFAULT_THEME, FAVORITE_MODELS_MAX, READING_FONTS, UI_FONTS, UI_LOCALES, applyMemberUiPrefsPatch, favoriteModelKey, heldMemberUiPrefs, isFavoriteModel, isUiLocale, mergeMemberUiPrefs, resolveMemberUiPrefs, toggleFavoriteModel } from "./uiPrefs.js";
export type { AppearancePrefs, AppearancePrefsPatch, CodeFont, CustomSyntaxPalette, CustomTheme, CustomThemePalette, FavoriteModel, KeptUiPrefs, MemberUiPrefs, MemberUiPrefsPatch, MemberUiPrefsWire, ReadingFont, SearchCategory, SidebarSection, UiFont, UiLocale, ThreadSearchHit, ThreadSearchKind, ThreadsSearchArgs, ThreadsSearchResult } from "./uiPrefs.js";
export { newThreadRow } from "./newThread.js";
export type { NewThreadAt } from "./newThread.js";
export { titleFrom } from "./title.js";
export { activePartIds, evalWhen, whenParts } from "./when.js";
export type { Look, PartRow, Value as WhenValue, When } from "./when.js";
export { currentVersion, lineage, shows, switchers, versionsOf } from "./versions.js";
export type { Switcher, Version } from "./versions.js";
export type { ListSpec } from "./lists.js";
export type { Answer, BoardAsk, FilesAsk, ItemsPageQuery, LowBandwidth, NoticesPageQuery, PageAuthAsk, PageAuthChange, PageResult, ThreadsPageQuery, Picks, SidebarPageStoreChange, Status, ViewContractChange, SyncPhase, SyncProgress, Window } from "./protocol.js";
export { messageSender, startOf, DELIVERABLES_PAGED, DELIVERABLES_WATCH, ITEMS_PAGE_NO_OUTCOME, MEMBER_STORE_FEATURE, NOTIFICATION_CHANNELS_FEATURE, OTHER_ITEM_COUNTS, PAGE_AUTH_FEATURE, SLOW_LINK_TUNING, CUA_FRAME_DEFERRAL, CUA_TAKEOVER, LIVE_SCREENS_RECEIVED_MOST, LIVE_SCREEN_THREADS_MOST, THREADS_PAGE_FILTERS, THREADS_PAGE_QUERY_MAX, THREADS_PAGE_SCOPES, WORKING_SET_FEATURE, WORKING_SET_JOBS_FEATURE } from "./frames.js";
export type { PageAuthBundle, PageAuthClientAction, PageAuthKind, PageAuthScope, PageAuthStatus } from "./frames.js";
export { INTEGRATION_PR_CARD, TERMINAL_CLIPBOARD, TERMINAL_PTY } from "./frames.js";
export type { TerminalEventFrame, TerminalEventKind, TerminalNodeNote, TerminalSessionInfo } from "./frames.js";
export type { AnyRow, ThreadPageBucket, ChannelAddress, GroupMember, MessageSender, ResolvedGroupMember, Row, Piece, Json, Expect, ChangedFile, ChangesGot, ChannelSentGot, DiffNote, SentOnChannel, Provider, HarnessSignInAction, HarnessSignInUsage, HarnessSignInUsageWindow, NodeHarnessSignIn, HarnessUpdatesAction, NodeHarnessUpdate, CuaHumanInput, CuaPipFrame, LiveScreenHeld, LiveScreenReceived, IntegrationPipFrame, IntegrationPipFrameEvent, IntegrationSessionFramesGot, IntegrationSessionKind, IntegrationSessionLiveUrlFrame, IntegrationSessionLiveUrlEvent, IntegrationSessionRow, IntegrationSessionState, IntegrationSessionStopReason, OauthCaptureSaid, OauthCaptureState, NotifyFrame, NotifyDismissFrame, QuickApprove, QuickReply, QuickReplyField, RegisterPushFrame } from "./frames.js";
export { ID_PREFIX, isBoardChannelId, isContactId, isDeliverableId, isItemId, isMemberId, isNodeId, isOutcomeId, isPageId, isPlaceId, isProjectId, isRoutineId, isThreadId, isTypedId, ulid, rowId } from "./ids.js";
export { Engine, JUMP_NEAR, JUMP_WINDOW, NEWER_PAGE, directHttpOriginOf, healthzOf, updatingTo } from "./engine.js";
export type { JumpHow } from "./engine.js";
export { BOUNDS, liveLast } from "./threads.js";
export type { Bounds, ParkedTail, Run } from "./threads.js";
export { MultiLine } from "./multiline.js";
export type { HubKeyChanged, MultiLineOptions, RouteSnapshot } from "./multiline.js";
export { ROUTE_ORDER, directRoute, e2eUrlOf, feedOf, isE2eKey, isHubKey, isLanHost, isLoopbackHost, isTailnetHost, isTailscaleIp, kindOfFeed, mixedContentBlocked, needsE2e, pageIsSecure, pillJsonOf, rankOf, relayRoute, routesOf, sortRoutes, wayOf, withScheme } from "./routes.js";
export type { Route, RouteKind, RouteState, RouteStatus } from "./routes.js";
export type { EngineOptions, HubHealth } from "./engine.js";
export { AUTH_DATABASE, WEB_TOKEN_HARDENING, askSession, canKeepKeys, dropKeys, newDeviceKey, openToken, originOf, randomHex, readKeys, sealToken, writeKeys } from "./browserKeys.js";
export type { AuthWay, DeviceAuth, KeyRecord } from "./browserKeys.js";
export { IdbDisk, NoDisk, keptOffDevice } from "./disk.js";
export type { Disk } from "./disk.js";
export { carryPlain, plainWayOf, throughPlainWay } from "./plainWay.js";
export type { PlainWay } from "./plainWay.js";
export { startLocal } from "./local.js";
export type { Local } from "./local.js";
export { EVERYWHERE, NOWHERE, ROOT_DEPTH, blocker, covers, coversThread, sides, ctxOf, inherits, isEverywhere, names, reachSetOf, reachOf, reachWords, reachingOf, reachingWork, tidy } from "./reach.js";
export type { ProjectReach, Reach, ReachCtx, ReachRows, ReachSet, ReachTarget, Reaching, ThreadReach } from "./reach.js";
export { resetOf, resetsOf, scopeWords, stateOf } from "./resets.js";
export type { ResetState, SavedReset } from "./resets.js";
export { applyTick, bucketOf, cents, cloneView, DAY_MS, dimName, GROUPS, HOUR_MS, lets, rateFor, readFromEvents, SERIES_MOST, UsageFollower, valueOf, weekOf } from "./usage.js";
export type { Applied, BreakdownRow, FollowerHooks, ModelDim, NamedDim, PriceRow, SplitRow, TickLike, UsageTotals, UsageView } from "./usage.js";
export type { ContextTierView, ModelRates, PeakWindowView, PriceRulesView, PriceView, UsageSettings } from "./client.js";
export type { DictationResult } from "./client.js";
export type { UsageAsk } from "./protocol.js";
export type { ContextTier, PeakWindow, WeekDay, UsageChange, UsageDelta, UsageDim, UsageDimGroup, UsageFilter, UsageGroup, UsageImporting, UsageRange, UsageRangeName, UsageSets, UsageTickFrame } from "./frames.js";
export { TARGET_KINDS, VM_CPUS, VM_IDLE_SLEEP_MS, VM_MAX_VMS, VM_MEMORY_GB, VM_MEMORY_MB, VM_SLEEP_MINUTES, allTargets, isMachine, kindOfTarget, memoryGb, sleepMinutes, targetLabel, targetsOf, vmOf, withCurrent } from "./targets.js";
export type { ActiveVm, PlaceTarget, PlaceTargets, TargetGroup, TargetKind, VmNetwork, VmState, VmView } from "./targets.js";
export { SECRET_DEFAULT_RELAY, SecretIntakeError, SecretLinkError, getSecretSpec, secretIntake, secretLinkOf, secretRelayToConfirm, submitSecret, submitVaultPasswordSetup, submitVaultUnlock } from "./secretIntake.js";
export type { SecretIntakeOptions, SecretLink, VaultUnlockWith } from "./secretIntake.js";
export type { SecretIntakeAsk, SecretIntakeKept, SecretIntakeMode, SecretIntakeReply, SecretIntakeSpec, VaultLockSettings, VaultPasswordCommands, VaultUnlockAction, VaultUnlockSpec } from "./frames.js";
export {
  BRAND_NAMES, DEFAULT_GRANT, FIELD_INPUTS, KIND_FIELDS, KIND_NAMES, MAX_CUSTOM_FIELDS, PICKED_KINDS, SECRET_KINDS,
  base32Of, base32Ok, buildPayload, cardBrand, cardLabel, cardLeast, cardMetaOf, cardMost, cardNumberProblem, cvvProblem, digitsOf,
  expiryProblem, expiryText, fieldSpecsOf, formatCardNumber, formatExpiry, grantOf, isSecretKind, kindOf, luhnOk, nameFromLabel,
  parseExpiry, parseOtpauth, payloadText, policyCleared, policyFor, policyKept, policyOf, secretNameOk, totpProblem, currencyDigits, minorFromInput, majorText, capText, capGrant,
  BITWARDEN_SERVERS, CONNECT_WAYS, CREDENTIAL_FIELDS, SCOPE_FIELDS, buildCredential, conflictPushes, directionLocked, loginDeletes, loginEdits, machineTakes, scopeNameProblem, wayWritesBack, keepItemsAllowed, probesOf, pruneNodeSettings, readinessChips, scheduleWith, sourceWritesBack, syncErrorQuiet, wayHasCredential, wayOfSource, buildLoginEdit, HEALTH_WORDS, KEEP_LOGINS_UNREAD, PROVIDER_INFO, SYNC_ERROR_WORDS, SYNC_STATE_WORDS, SYNC_UNREAD_WORDS, VAULT_PROVIDERS, agoShort, buildSourceAdd,
  domainFromInput, domainOk, entryAddresses, entryHasCode, entryHosts, entryInFilter, entrySearchText, isVaultProvider, loginPolicyFor, providerOfName,
  scheduleOf, scheduleWords, sourceHealth, sourceOf, sourceStatusOf, sourceTokens, sourcesOf, spanShort, syncErrorWords, wayOnHub,
  ACCESS_WORDS, PROBE_WORDS, byTitle, credentialFixes, entryFacts, entryInTab, entryLine, entryTitle, fromManager, lastSyncWords, nextSyncWords, probeOn, readyWords, sourceNeed, sourceNeeds, websiteFilterWords,
  addressFromInput, loginDirection, massHeld, misplacedTo, moveSource, remakes, sourceErrorWords, faultBesideUnread, lostTold, lostVaults, loginsWords, withoutVault, storeFailed, syncedWords, unreadBySource, unreadMayBeOf,
  SECRET_HISTORY_READ, authorshipOf, historyOf, ownerOf, ownerProject, readSecretHistory, restoreSecretVersion, setSecretOwner, versionDiffers, versionRemoves,
} from "./vault.js";
export type {
  Built, CardBrand, CardMeta, CardPayload, CustomMeta, CustomPayload, OtpAuth, PasswordMeta, PasswordPayload, PolicyGrant, PolicyMode,
  SecretDeleteArgs, SecretFieldInput, SecretFieldSpec, SecretKind, SecretMeta, SecretPayload, SecretSaveArgs, SecretSetPolicyArgs,
  TotpMeta, TotpPayload, VaultEntry, VaultPolicy,
  ConnectWay, LostVault, LostVaultRow, ProviderInfo, SourceBuilt, SourceDraft, SourceHealth, SourceToken, SyncDirectionKind, SyncEvery, SyncLocalityKind, SyncModeKind,
  SyncScheduleSpec, SyncState, VaultFilter, VaultProvider, VaultSource, VaultSourceStatus, CredentialField, ProbeSeen, ReadyChip,
  EntryFacts, SourceNeed, VaultTab,
  SecretAuthor, SecretHistoryArgs, SecretHistoryVersion, SecretOwner, SecretRestoreVersionArgs, SecretSetOwnerArgs, VaultLine, VersionFact,
} from "./vault.js";

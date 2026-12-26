//! macOS: `UNUserNotificationCenter`, with a delegate of the app's own, and
//! the screen's lock and sleep from the distributed notification center and
//! NSWorkspace.
//!
//! The User Notifications framework works for an app bundle alone: asked for
//! its center, an unbundled program (`cargo test`, a dev build run from
//! `target/`) is stopped with an exception. So nothing here touches it unless
//! this is an installed `.app` with a bundle identifier; otherwise permission
//! reads `unsupported`, a show fails cleanly and a dismissal does nothing.
//!
//! Every completion handler hands its answer on once (a second call finds
//! nothing to send), and every answer not waiting on the person is waited for
//! with a time limit.
//!
//! The assistant's In-app message carries a reply field: one category
//! (`PILL_IN_APP_ASSISTANT`) with a text-input action (`PILL_IN_APP_REPLY`),
//! registered at launch with the default words and again whenever a
//! notification asks for others (categories are the center's, not each
//! notification's). What is typed is held by the shell (`ReplyBuffer`) with
//! the channel and hub the notification carried, and the page woken to read
//! it; Pill is never brought to the front.
//!
//! A show waits (on the settings, and on the first permission prompt, which
//! every show waiting then shares) before it is added. A dismissal or a newer
//! show of its key may come in the meantime: `keys` keeps what was last asked
//! of each key, a show is added only while it is still its key's latest, and
//! a dismissal that came while one was being added takes it out again.

use std::ptr::NonNull;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidSleepNotification, NSWorkspaceScreensDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification,
    NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSDistributedNotificationCenter, NSError, NSNotification, NSNotificationName, NSNotificationSuspensionBehavior, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification, UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse, UNNotificationSettings, UNNotificationSound, UNTextInputNotificationAction,
    UNTextInputNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::oneshot;

use super::keys::{AfterAdd, KeyOps};
use super::presence::{lookup, Source};
use super::{lock, permission_for_status, presence_change, tap_from_user_info, tapped, typed, Notice, Notifier, Permission, Reply, ReplyInfo, Tap};

/// An answer the framework gives at once (settings, a request added).
const ANSWER: Duration = Duration::from_secs(5);
/// The person's answer to the permission prompt.
const ASK: Duration = Duration::from_secs(600);

const USER_INFO_ID: &str = "id";
const USER_INFO_LINK: &str = "deep_link";
/// The In-app channel a reply typed on the notification is sent on.
const USER_INFO_REPLY_CHANNEL: &str = "reply_channel";
/// The hub the page was paired with when it was shown: a reply goes to it
/// alone.
const USER_INFO_REPLY_HUB: &str = "reply_hub";

/// The category of a notification with a reply field, and its one action.
const REPLY_CATEGORY: &str = "PILL_IN_APP_ASSISTANT";
const REPLY_ACTION: &str = "PILL_IN_APP_REPLY";
/// The send button's title in the reply field.
const REPLY_SEND: &str = "Send";

/// The center keeps the notifications, by key; kept here is what was last
/// asked of each key, and the one permission prompt every show shares.
#[derive(Default)]
pub struct State {
    keys: Mutex<KeyOps>,
    asking: tokio::sync::Mutex<()>,
    /// The reply action's title and placeholder as last registered.
    reply_words: Mutex<Option<(String, String)>>,
}

fn state<R: Runtime>(app: &AppHandle<R>) -> &State {
    &app.state::<Notifier>().inner().os
}

/// What a click is told to; set once, at launch.
static ON_TAP: OnceLock<Box<dyn Fn(Tap) + Send + Sync>> = OnceLock::new();
/// What a reply typed on a notification is handed to: what the notification
/// carried, and the words.
type OnReply = Box<dyn Fn(ReplyInfo<'_>, &str) + Send + Sync>;
/// [`OnReply`], set once, at launch.
static ON_REPLY: OnceLock<OnReply> = OnceLock::new();
/// What the presence observers tell; set once, at launch.
static ON_PRESENCE: OnceLock<Box<dyn Fn(Source, bool) + Send + Sync>> = OnceLock::new();
/// The notification names observed, and what each says.
static PRESENCE_NAMES: OnceLock<Vec<(String, Source, bool)>> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this does not
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "PillNotificationCenterDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// While Pill is in front a notification still shows, as a banner and
        /// in Notification Center, with its sound when it has one.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _center: &UNUserNotificationCenter, notification: &UNNotification, completion_handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
            let sound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| notification.request().content().sound().is_some())).unwrap_or(false);
            let mut options = UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List;
            if sound {
                options |= UNNotificationPresentationOptions::Sound;
            }
            completion_handler.call((options,));
        }

        /// A click on the notification itself brings Pill forward with what
        /// it was about; a reply typed in its field is held by the shell and
        /// the page woken to read it (or, too long to hold or no room left,
        /// opens the chat to write it there). The handler is always called
        /// back.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, completion_handler: &DynBlock<dyn Fn()>) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: a constant string the framework exports.
                let default = unsafe { UNNotificationDefaultActionIdentifier };
                let action = response.actionIdentifier();
                let info = response.notification().request().content().userInfo();
                let read = |key: &str| -> Option<String> {
                    let value = info.objectForKey(&NSString::from_str(key))?;
                    value.downcast::<NSString>().ok().map(|s| s.to_string())
                };
                if action.isEqualToString(&NSString::from_str(REPLY_ACTION)) {
                    let any: &AnyObject = response;
                    let Some(input) = any.downcast_ref::<UNTextInputNotificationResponse>() else { return };
                    let text = input.userText().to_string();
                    let (id, channel, hub_id, link) = (read(USER_INFO_ID), read(USER_INFO_REPLY_CHANNEL), read(USER_INFO_REPLY_HUB), read(USER_INFO_LINK));
                    let carried = ReplyInfo { id: id.as_deref(), channel: channel.as_deref(), hub_id: hub_id.as_deref(), deep_link: link.as_deref() };
                    if let Some(on_reply) = ON_REPLY.get() {
                        on_reply(carried, &text);
                    }
                    return;
                }
                if !action.isEqualToString(default) {
                    return;
                }
                if let (Some(tap), Some(on_tap)) = (tap_from_user_info(read(USER_INFO_ID).as_deref(), read(USER_INFO_LINK).as_deref()), ON_TAP.get()) {
                    on_tap(tap);
                }
            }));
            completion_handler.call(());
        }
    }
);

impl Delegate {
    fn new() -> Retained<Delegate> {
        let this = Delegate::alloc().set_ivars(());
        // SAFETY: NSObject's init, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this does not
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "PillPresenceObserver"]
    struct PresenceObserver;

    unsafe impl NSObjectProtocol for PresenceObserver {}

    impl PresenceObserver {
        #[unsafe(method(presenceChanged:))]
        fn presence_changed(&self, notification: &NSNotification) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let name = notification.name().to_string();
                if let (Some((source, on)), Some(tell)) = (PRESENCE_NAMES.get().and_then(|t| lookup(t, &name)), ON_PRESENCE.get()) {
                    tell(source, on);
                }
            }));
        }
    }
);

impl PresenceObserver {
    fn new() -> Retained<PresenceObserver> {
        let this = PresenceObserver::alloc().set_ivars(());
        // SAFETY: NSObject's init, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

/// An installed app: a bundle identifier, from a `.app` bundle.
fn bundled() -> bool {
    static BUNDLED: OnceLock<bool> = OnceLock::new();
    *BUNDLED.get_or_init(|| {
        let bundle = NSBundle::mainBundle();
        let app = bundle.bundleURL().pathExtension().is_some_and(|ext| ext.to_string().eq_ignore_ascii_case("app"));
        app && bundle.bundleIdentifier().is_some_and(|id| id.length() > 0)
    })
}

fn center() -> Option<Retained<UNUserNotificationCenter>> {
    bundled().then(UNUserNotificationCenter::currentNotificationCenter)
}

/// A sender a completion handler may call any number of times; the first
/// answer alone goes through.
fn once<T>(tx: oneshot::Sender<T>) -> impl Fn(T) {
    let tx = Mutex::new(Some(tx));
    move |value| {
        if let Some(tx) = tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(value);
        }
    }
}

/// On the main thread, as the app is set up.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    debug_assert!(MainThreadMarker::new().is_some(), "notify::init runs on the main thread");
    observe_presence(app);
    let Some(center) = center() else { return };
    let handle = app.clone();
    let _ = ON_TAP.set(Box::new(move |tap| tapped(&handle, tap)));
    let handle = app.clone();
    let _ = ON_REPLY.set(Box::new(move |info: ReplyInfo<'_>, text: &str| typed(&handle, info, text)));
    let delegate = Delegate::new();
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center holds its delegate weakly: this one stays for the app's life.
    std::mem::forget(delegate);
    register_reply(app, &Reply { channel: String::new(), hub_id: String::new(), label: "Reply".into(), placeholder: "Message".into() });
}

/// The reply category, with the action's title and placeholder `reply`
/// asks for; registered again only when they changed. A notification's
/// category is looked up as it is shown, so the newest words are what every
/// reply field says.
fn register_reply<R: Runtime>(app: &AppHandle<R>, reply: &Reply) {
    let Some(center) = center() else { return };
    let mut words = lock(&state(app).reply_words);
    let wanted = (reply.label.clone(), reply.placeholder.clone());
    if words.as_ref() == Some(&wanted) {
        return;
    }
    let action = UNTextInputNotificationAction::actionWithIdentifier_title_options_textInputButtonTitle_textInputPlaceholder(
        &NSString::from_str(REPLY_ACTION),
        &NSString::from_str(&reply.label),
        // Behind the Mac's lock, the reply waits for it to open, as a phone's does.
        UNNotificationActionOptions::AuthenticationRequired,
        &NSString::from_str(REPLY_SEND),
        &NSString::from_str(&reply.placeholder),
    );
    let action: &UNNotificationAction = &action;
    let actions = NSArray::from_slice(&[action]);
    let intents: Retained<NSArray<NSString>> = NSArray::from_slice(&[]);
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(&NSString::from_str(REPLY_CATEGORY), &actions, &intents, UNNotificationCategoryOptions::empty());
    center.setNotificationCategories(&NSSet::from_slice(&[&*category]));
    *words = Some(wanted);
}

/// The screen locked or unlocked, the displays or the machine asleep or
/// awake, another person's session in front or not: heard as it happens.
fn observe_presence<R: Runtime>(app: &AppHandle<R>) {
    debug_assert!(MainThreadMarker::new().is_some(), "presence observers are registered on the main thread");
    let handle = app.clone();
    if ON_PRESENCE.set(Box::new(move |source, on| presence_change(&handle, source, on))).is_err() {
        return;
    }
    let locked = NSString::from_str("com.apple.screenIsLocked");
    let unlocked = NSString::from_str("com.apple.screenIsUnlocked");
    // SAFETY: constant strings AppKit exports.
    let workspace: [(&NSNotificationName, Source, bool); 6] = unsafe {
        [
            (NSWorkspaceScreensDidSleepNotification, Source::Displays, true),
            (NSWorkspaceScreensDidWakeNotification, Source::Displays, false),
            (NSWorkspaceWillSleepNotification, Source::System, true),
            (NSWorkspaceDidWakeNotification, Source::System, false),
            (NSWorkspaceSessionDidResignActiveNotification, Source::Session, true),
            (NSWorkspaceSessionDidBecomeActiveNotification, Source::Session, false),
        ]
    };
    let mut names: Vec<(String, Source, bool)> = vec![(locked.to_string(), Source::ScreenLock, true), (unlocked.to_string(), Source::ScreenLock, false)];
    names.extend(workspace.iter().map(|(name, source, on)| (name.to_string(), *source, *on)));
    let _ = PRESENCE_NAMES.set(names);

    let observer = PresenceObserver::new();
    let selector = sel!(presenceChanged:);
    let distributed = NSDistributedNotificationCenter::defaultCenter();
    for name in [&locked, &unlocked] {
        // SAFETY: the observer answers `presenceChanged:` and lives for the
        // app's life (forgotten below). Delivered at once, even while Pill
        // is not the active app.
        unsafe { distributed.addObserver_selector_name_object_suspensionBehavior(&observer, selector, Some(name), None, NSNotificationSuspensionBehavior::DeliverImmediately) };
    }
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    for (name, _, _) in workspace {
        // SAFETY: as above.
        unsafe { center.addObserver_selector_name_object(&observer, selector, Some(name), None) };
    }
    // Centers do not keep their observers: this one stays for the app's life.
    std::mem::forget(observer);
}

/// The system's permission, as `UNAuthorizationStatus`; `None` when it did
/// not answer in time or this is no installed app.
async fn status() -> Option<isize> {
    let (tx, rx) = oneshot::channel();
    {
        let center = center()?;
        let send = once(tx);
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: the framework passes a valid settings object.
            send(unsafe { settings.as_ref() }.authorizationStatus().0);
        });
        center.getNotificationSettingsWithCompletionHandler(&block);
    }
    tokio::time::timeout(ANSWER, rx).await.ok()?.ok()
}

/// Asks the person (once: after that the system answers with what they
/// said). `None` when there was no answer.
async fn authorize() -> Option<bool> {
    let (tx, rx) = oneshot::channel();
    {
        let center = center()?;
        let send = once(tx);
        let block = RcBlock::new(move |granted: Bool, _error: *mut NSError| send(granted.as_bool()));
        center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge, &block);
    }
    tokio::time::timeout(ASK, rx).await.ok()?.ok()
}

pub async fn probe<R: Runtime>(_app: &AppHandle<R>) -> Permission {
    if !bundled() {
        return Permission::Unsupported;
    }
    // No answer in time: the page may ask, which reads the answer again.
    status().await.map_or(Permission::Prompt, |s| permission_for_status(s as i64))
}

/// The person's answer, asked for once however many shows and requests wait
/// on it: whoever comes after the prompt reads what was answered.
async fn ask(state: &State) -> Option<bool> {
    let _asking = state.asking.lock().await;
    match status().await {
        Some(status) if status != UNAuthorizationStatus::NotDetermined.0 => Some(permission_for_status(status as i64) == Permission::Granted),
        _ => authorize().await,
    }
}

pub async fn request_permission<R: Runtime>(app: &AppHandle<R>) -> Permission {
    if !bundled() {
        return Permission::Unsupported;
    }
    match ask(state(app)).await {
        Some(true) => Permission::Granted,
        Some(false) => Permission::Denied,
        // No answer in time: what the system says now (still `prompt` if
        // the prompt is still up).
        None => probe(app).await,
    }
}

/// What a click hands back: the notification's id and link, and the
/// channel a reply is sent on, checked again when they come back
/// (`tap_from_user_info`, `reply_from_user_info`).
fn user_info(notice: &Notice) -> Retained<NSDictionary> {
    let mut keys = vec![NSString::from_str(USER_INFO_ID)];
    let mut values = vec![NSString::from_str(&notice.id)];
    if let Some(link) = &notice.deep_link {
        keys.push(NSString::from_str(USER_INFO_LINK));
        values.push(NSString::from_str(link));
    }
    if let Some(reply) = &notice.reply {
        keys.push(NSString::from_str(USER_INFO_REPLY_CHANNEL));
        values.push(NSString::from_str(&reply.channel));
        keys.push(NSString::from_str(USER_INFO_REPLY_HUB));
        values.push(NSString::from_str(&reply.hub_id));
    }
    let keys: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
    let values: Vec<&NSString> = values.iter().map(|v| &**v).collect();
    let info = NSDictionary::<NSString, NSString>::from_slices(&keys, &values);
    // SAFETY: an NSDictionary is one class whatever its keys and values are
    // typed as here; userInfo takes any property-list dictionary.
    unsafe { Retained::cast_unchecked::<NSDictionary<AnyObject, AnyObject>>(info) }
}

pub async fn show<R: Runtime>(app: &AppHandle<R>, notice: Notice) -> Result<(), String> {
    if !bundled() {
        return Err("notifications show from the installed app alone".into());
    }
    let state = state(app);
    if let Some(reply) = &notice.reply {
        register_reply(app, reply);
    }
    let gen = lock(&state.keys).show(&notice.key);
    // Never asked yet (a page that shows without asking first): the first
    // notification asks, as banners did before Pill asked for them.
    if status().await == Some(UNAuthorizationStatus::NotDetermined.0) {
        let _ = ask(state).await;
    }
    let (tx, rx) = oneshot::channel::<Option<String>>();
    {
        let mut keys = lock(&state.keys);
        // Dismissed, or shown again, while this one waited: not added.
        if !keys.is_current(&notice.key, gen) {
            keys.finished(&notice.key, gen);
            return Ok(());
        }
        let Some(center) = center() else {
            keys.finished(&notice.key, gen);
            return Err("notifications show from the installed app alone".into());
        };
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notice.title));
        content.setBody(&NSString::from_str(&notice.body));
        if notice.sound {
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }
        let info = user_info(&notice);
        // SAFETY: a dictionary of strings, a property list.
        unsafe { content.setUserInfo(&info) };
        if notice.reply.is_some() {
            content.setCategoryIdentifier(&NSString::from_str(REPLY_CATEGORY));
        }
        // The key is the request's identifier: a request with the same one
        // takes the place of the one before, pending or delivered.
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&notice.key), &content, None);
        let send = once(tx);
        let block = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: nil, or an error the framework passes.
            send(unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string()));
        });
        // Added under the lock: adds reach the center in the order checked
        // here, and no dismissal comes between the check and the add.
        center.addNotificationRequest_withCompletionHandler(&request, Some(&block));
    }
    let answer = tokio::time::timeout(ANSWER, rx).await;
    {
        let mut keys = lock(&state.keys);
        if keys.added(&notice.key, gen) == AfterAdd::Remove {
            remove(&notice.key);
        }
    }
    match answer {
        Ok(Ok(None)) => Ok(()),
        Ok(Ok(Some(error))) => Err(format!("the notification: {error}")),
        _ => Err("the notification: no answer from Notification Center".into()),
    }
}

/// Takes the notification with this key out of Notification Center, shown
/// or still pending.
fn remove(key: &str) {
    let Some(center) = center() else { return };
    let key = NSString::from_str(key);
    let ids = objc2_foundation::NSArray::from_slice(&[&*key]);
    center.removePendingNotificationRequestsWithIdentifiers(&ids);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
}

/// Takes the notification with this key out, and any show of it still on
/// its way is not added (or is taken out again once it is).
pub async fn dismiss<R: Runtime>(app: &AppHandle<R>, key: &str) {
    if !bundled() {
        return;
    }
    let mut keys = lock(&state(app).keys);
    keys.dismiss(key);
    remove(key);
}

/// Every notification of the app's out of Notification Center, from this
/// launch or one before, and none still on its way added.
pub async fn dismiss_all<R: Runtime>(app: &AppHandle<R>) {
    if !bundled() {
        return;
    }
    let mut keys = lock(&state(app).keys);
    keys.dismiss_all();
    let Some(center) = center() else { return };
    center.removeAllPendingNotificationRequests();
    center.removeAllDeliveredNotifications();
}

#[cfg(test)]
mod tests {
    use super::super::{reply_from_user_info, Replied};
    use super::*;

    #[test]
    fn an_unbundled_test_never_touches_the_notification_center() {
        // `cargo test` runs from target/: no .app, so no center (asking for
        // it here would stop the test with an exception).
        assert!(!bundled());
        assert!(center().is_none());
    }

    #[test]
    fn unbundled_every_call_is_clean() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(async {
            assert_eq!(status().await, None);
            assert_eq!(authorize().await, None);
        });
    }

    #[test]
    fn what_a_notification_carries_comes_back_as_its_tap() {
        let notice = Notice { id: "ask_1".into(), title: "t".into(), body: "b".into(), deep_link: Some("pill://ask/ask_1".into()), key: "ask_1".into(), sound: true, badge: None, reply: None };
        let info = user_info(&notice);
        let read = |key: &str| info.objectForKey(&NSString::from_str(key)).and_then(|v| v.downcast::<NSString>().ok()).map(|s| s.to_string());
        assert_eq!(read(USER_INFO_ID).as_deref(), Some("ask_1"));
        assert_eq!(tap_from_user_info(read(USER_INFO_ID).as_deref(), read(USER_INFO_LINK).as_deref()), Some(Tap { id: "ask_1".into(), deep_link: Some("pill://ask/ask_1".into()) }));
        let info = user_info(&Notice { deep_link: None, ..notice.clone() });
        assert!(info.objectForKey(&NSString::from_str(USER_INFO_LINK)).is_none());
        assert_eq!(info.count(), 1);
        // A reply field's channel rides with it, and comes back as the reply's.
        let with_reply = Notice { reply: Some(Reply { channel: "In-app".into(), hub_id: "hub_a".into(), label: "Reply".into(), placeholder: "Message".into() }), ..notice };
        let info = user_info(&with_reply);
        let read = |key: &str| info.objectForKey(&NSString::from_str(key)).and_then(|v| v.downcast::<NSString>().ok()).map(|s| s.to_string());
        assert_eq!(read(USER_INFO_REPLY_CHANNEL).as_deref(), Some("In-app"));
        assert_eq!(read(USER_INFO_REPLY_HUB).as_deref(), Some("hub_a"));
        let (id, channel, hub_id, link) = (read(USER_INFO_ID), read(USER_INFO_REPLY_CHANNEL), read(USER_INFO_REPLY_HUB), read(USER_INFO_LINK));
        let info = ReplyInfo { id: id.as_deref(), channel: channel.as_deref(), hub_id: hub_id.as_deref(), deep_link: link.as_deref() };
        let told = reply_from_user_info(info, "On my way", "qr1".into(), 9);
        assert_eq!(
            told,
            Some(Ok(Replied { client_msg_id: "qr1".into(), id: "ask_1".into(), channel: "In-app".into(), hub_id: "hub_a".into(), text: "On my way".into(), at: 9 }))
        );
    }

    #[test]
    fn a_completion_handler_answers_once() {
        let (tx, mut rx) = oneshot::channel();
        let send = once(tx);
        send(1);
        send(2);
        assert_eq!(rx.try_recv(), Ok(1));
    }
}

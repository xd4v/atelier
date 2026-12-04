//! Away from the window (decisions.md §7, `mockups/atelier-notifications.html`,
//! `docs/plans/notifications.md`): the shown vault's banners and the Dock's badge, as
//! `core::notify` decides them, posted through GPUI (which talks to macOS off the UI thread and
//! stays silent outside a bundle); a click on one opens where it waits.

use std::path::PathBuf;

use atelier_core::code_state;
use atelier_core::notify::{Banner, Change, Kind, Notifier};
use atelier_core::task::TaskId;
use atelier_core::windows::Location;
use gpui::{App, Global, Subscription, SystemNotification, SystemNotificationAction, SystemNotificationResponse, Task};

use crate::vaults::Vaults;

/// What has been told, of which vault, and what follows it.
#[derive(Default)]
struct Notified {
    notifier: Notifier,
    /// The vault whose banners are shown: another one shown takes them down.
    vault: Option<PathBuf>,
    badge: usize,
    /// A refresh asked for and not yet run: many changes in a frame make one.
    pending: bool,
    /// Whether macOS's answer to the permission prompt has been looked for, this run.
    asked: bool,
    _due: Option<Task<()>>,
    _following: Vec<Subscription>,
}

impl Global for Notified {}

/// A vault is shown: its agents, files and workspace are followed for banners from now. Once the
/// window holds its workspace, so after what showed it is done.
pub fn follow(cx: &mut App) {
    cx.defer(|cx| {
        cx.on_system_notification_response(respond);
        let Some(open) = cx.try_global::<Vaults>().and_then(Vaults::shown) else { return };
        let (model, workspace) = (open.model.clone(), open.workspace.clone().map(|(_, workspace)| workspace));
        let agents = model.read(cx).agents().clone();
        let mut following = vec![cx.observe(&agents, |_, cx| soon(cx)), cx.observe(&model, |_, cx| soon(cx))];
        following.extend(workspace.map(|workspace| cx.observe(&workspace, |_, cx| soon(cx))));
        cx.default_global::<Notified>()._following = following;
        refresh(cx);
    });
}

/// Something banners depend on changed: brought up to date once this update is done.
pub fn soon(cx: &mut App) {
    let notified = cx.default_global::<Notified>();
    if !std::mem::replace(&mut notified.pending, true) {
        cx.defer(refresh);
    }
}

/// Brings the banners and the badge up to date with the vault shown.
pub fn refresh(cx: &mut App) {
    cx.default_global::<Notified>().pending = false;
    let Some(open) = cx.try_global::<Vaults>().and_then(Vaults::shown) else { return };
    let (root, model, workspace) = (open.root.clone(), open.model.clone(), open.workspace.clone());
    let agents = model.read(cx).agents().read(cx).agents();
    let code = crate::vaults::code(&root, cx);
    let card = |task: &TaskId| code.as_ref().and_then(|code| code_state::card_words(code.read(cx).of(task)));
    let stopped = workspace.as_ref().map(|(_, workspace)| workspace.read(cx).stopped_sign_offs(cx)).unwrap_or_default();
    let wanted = atelier_core::notify::banners(model.read(cx).vault(), agents, &stopped, card);
    let badge = agents.counts().1;
    // What you look at: the task on screen, the window in front.
    let looking = workspace.and_then(|(handle, workspace)| {
        let active = handle.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false);
        match workspace.read(cx).current() {
            Location::Space(task) | Location::SignOff(task) if active => Some(task.clone()),
            _ => None,
        }
    });
    let now = cx.background_executor().now();
    let notified = cx.default_global::<Notified>();
    if notified.vault.as_ref() != Some(&root) {
        // Another vault shown: what the last one told goes, and is told again if shown again.
        notified.vault = Some(root);
        let changes = notified.notifier.update(Vec::new(), None, now);
        notified.notifier = Notifier::default();
        apply(changes, cx);
    }
    let notified = cx.default_global::<Notified>();
    let changes = notified.notifier.update(wanted, looking.as_ref(), now);
    let due = notified.notifier.due();
    let badged = std::mem::replace(&mut notified.badge, badge) != badge;
    apply(changes, cx);
    if badged {
        dock_badge(badge);
    }
    // A change held back to merge is posted once its 10 s have passed: one timer, the soonest.
    let timer = due.map(|due| {
        let wait = due.saturating_duration_since(now);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(wait).await;
            cx.update(refresh);
        })
    });
    cx.default_global::<Notified>()._due = timer;
}

fn apply(changes: Vec<Change>, cx: &mut App) {
    if changes.iter().any(|change| matches!(change, Change::Post(_))) {
        ask_once(cx);
    }
    for change in changes {
        match change {
            Change::Post(banner) => cx.show_system_notification(notification(&banner)),
            Change::Withdraw(task) => cx.dismiss_system_notification(task.as_str()).detach(),
        }
    }
}

/// A banner as macOS shows it. GPUI has no subtitle, so `board · task` is the body's first line.
fn notification(banner: &Banner) -> SystemNotification {
    let action = banner.action();
    SystemNotification {
        tag: banner.task.to_string().into(),
        title: banner.title.clone().into(),
        body: format!("{}\n{}", banner.place, banner.body).into(),
        actions: vec![SystemNotificationAction { id: action.id().into(), label: action.label().into() }],
    }
}

/// A banner clicked, or its button: the window comes forward where it waits: the pane that asks,
/// the sign-off it is ready for, the task.
pub fn respond(response: SystemNotificationResponse, cx: &mut App) {
    let Ok(task) = TaskId::parse(&response.tag) else { return };
    let banner = cx.try_global::<Notified>().and_then(|notified| notified.notifier.banner(&task).cloned());
    let Some((handle, workspace)) =
        cx.try_global::<Vaults>().and_then(Vaults::shown).and_then(|open| open.workspace.clone())
    else {
        return;
    };
    cx.activate(true);
    let _ = handle.update(cx, |_, window, cx| {
        window.activate_window();
        workspace.update(cx, |workspace, cx| match banner.as_ref().map(|banner| (banner.kind, banner.pane)) {
            Some((Kind::SignOff, _)) => workspace.open_sign_off(&task, window, cx),
            Some((_, Some(pane))) => workspace.open_task_at(task.clone(), pane, window, cx),
            _ => workspace.open_task(&task, window, cx),
        });
    });
}

/// macOS said yes to the prompt the first banner brought up: what it refused while it asked is
/// posted again.
pub fn allowed(cx: &mut App) {
    let Some(notified) = cx.try_global::<Notified>() else { return };
    let shown: Vec<SystemNotification> = notified.notifier.shown().map(notification).collect();
    for notification in shown {
        cx.show_system_notification(notification);
    }
}

/// The first time this run posts, whether macOS has ever been answered: if not, GPUI's post brings
/// up its prompt and is refused while it shows, so the answer is waited for (on a thread of its
/// own, as it waits on you) and a yes posts again what is shown. Only in a bundle: outside one,
/// macOS's notifications framework aborts, and nothing is posted anyway.
fn ask_once(cx: &mut App) {
    let asked = std::mem::replace(&mut cx.default_global::<Notified>().asked, true);
    #[cfg(not(test))]
    {
        let woken = atelier_terminal::wakeup::Wakeup::new();
        if !asked && permission::wait_for_yes(woken.clone()) {
            cx.spawn(async move |cx| {
                if woken.wait().await {
                    cx.update(allowed);
                }
            })
            .detach();
        }
    }
    // Tests have no macOS to ask.
    #[cfg(test)]
    let _ = asked;
}

/// What the Dock's badge counts now: what waits on you in the vault shown.
#[cfg(test)]
pub fn badge(cx: &App) -> usize {
    cx.try_global::<Notified>().map_or(0, |notified| notified.badge)
}

/// The Dock's badge says `count`, nothing at none. The icon itself never changes (decisions.md §2).
fn dock_badge(count: usize) {
    #[cfg(not(test))]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSApplication;
        use objc2_foundation::NSString;
        let Some(main_thread) = MainThreadMarker::new() else { return };
        let label = (count > 0).then(|| NSString::from_str(&count.to_string()));
        NSApplication::sharedApplication(main_thread).dockTile().setBadgeLabel(label.as_deref());
    }
    #[cfg(test)]
    let _ = count;
}

/// macOS's permission for notifications, asked where GPUI does not let us.
#[cfg(not(test))]
mod permission {
    use std::ptr::NonNull;
    use std::sync::mpsc;

    use atelier_terminal::wakeup::Wakeup;
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNNotificationSettings, UNUserNotificationCenter,
    };

    /// When macOS has never been answered, waits for its answer on a thread of its own and
    /// signals `yes` if it is yes. Whether it waits: not outside a bundle.
    pub fn wait_for_yes(yes: Wakeup) -> bool {
        if NSBundle::mainBundle().bundleIdentifier().is_none() {
            return false;
        }
        let spawned = std::thread::Builder::new().name("notification-permission".into()).spawn(move || {
            let center = UNUserNotificationCenter::currentNotificationCenter();
            let (said, heard) = mpsc::channel();
            let undetermined = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
                // SAFETY: macOS hands a valid settings object for the call's length.
                let status = unsafe { settings.as_ref() }.authorizationStatus();
                let _ = said.send(status == UNAuthorizationStatus::NotDetermined);
            });
            center.getNotificationSettingsWithCompletionHandler(&undetermined);
            if heard.recv() != Ok(true) {
                return;
            }
            // The prompt GPUI's post brought up: the same one, answered once.
            let (said, heard) = mpsc::channel();
            let answered = RcBlock::new(move |granted: Bool, _: *mut NSError| {
                let _ = said.send(granted.as_bool());
            });
            center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &answered);
            if heard.recv() == Ok(true) {
                yes.signal();
            }
        });
        spawned.is_ok()
    }
}

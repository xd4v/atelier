//! The vault's git, in the app (decisions.md §12): every change to the boards, whoever made it, is
//! committed once the vault holds still, an agent's edits under its name
//! (`docs/plans/auto-commit.md`); then the vault syncs with its remote, as it does at launch, on
//! window focus and every few minutes (`docs/plans/sync.md`). One git job at a time, off the UI
//! thread. What goes wrong is said in the status bar, and waits for the next try.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atelier_core::autocommit;
use atelier_core::sync::{self, Phase, Said};
use atelier_terminal::wakeup::Wakeup;
use gpui::{Context, Entity, SharedString, Subscription, Task};

use crate::agents_model::AgentsModel;
use crate::vault_model::{ReposChanged, VaultChanged, VaultModel};

gpui::actions!(vault_git, [SyncNow]);

pub struct Committer {
    root: PathBuf,
    /// Who you are, for the tasks a pull assigns you: the vault's.
    you: Arc<atelier_core::you::Finder>,
    /// Its vault's agents: their writes are committed under their names.
    agents: Entity<AgentsModel>,
    /// The first and last change of the burst waiting to be committed, if one waits.
    burst: Option<(Instant, Instant)>,
    /// A job running (a commit, then a sync): one at a time; a change meanwhile makes another
    /// after it (`again`), as does a sync asked for meanwhile (`sync_again`).
    busy: bool,
    again: bool,
    sync_again: bool,
    trouble: Option<SharedString>,
    /// What the last sync left to say, and what the running one is doing once it takes long.
    synced: Option<Said>,
    phase: Option<Arc<Mutex<Option<Phase>>>>,
    phase_shown: bool,
    last_focus_sync: Option<Instant>,
    /// Whether the window is in front, to see a note.
    active: bool,
    _timer: Option<Task<()>>,
    _fade: Option<Task<()>>,
    _interval: Task<()>,
    _changes: [Subscription; 2],
}

impl Committer {
    /// Commits the vault `model` holds as it changes; what waits from before (a change made while
    /// the app was closed) too, once it settles.
    pub fn new(model: Entity<VaultModel>, cx: &mut Context<Self>) -> Committer {
        let (root, agents) = (model.read(cx).root().to_path_buf(), model.read(cx).agents().clone());
        let you = model.read(cx).you().clone();
        let changes = cx.subscribe(&model, |committer, _, _: &VaultChanged, cx| committer.changed(cx));
        let repos = cx.subscribe(&model, |committer, _, _: &ReposChanged, cx| committer.changed(cx));
        // Quitting commits what waits, as quitting saves a space: waited for, off the UI thread.
        cx.on_app_quit(|committer, cx| {
            let root = committer.root.clone();
            let waiting = committer.burst.take().is_some();
            let writes = committer.agents.read(cx).writes().clone();
            cx.background_executor().spawn(async move {
                // Quitting, nothing can be shown: what fails stays uncommitted in the vault, and the
                // next launch commits it, or says why.
                if waiting && let Ok(changes) = autocommit::pending(&root) {
                    let _ = autocommit::commit_all(&root, &changes, &writes);
                }
            })
        })
        .detach();
        // A remote cannot be watched: the one timer.
        let interval = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(sync::SYNC_INTERVAL).await;
                if this.update(cx, |committer, cx| committer.sync(cx)).is_err() {
                    return;
                }
            }
        });
        let mut committer = Committer {
            root,
            you,
            agents,
            burst: None,
            busy: false,
            again: false,
            sync_again: false,
            trouble: None,
            synced: None,
            phase: None,
            phase_shown: false,
            last_focus_sync: None,
            active: true,
            _timer: None,
            _fade: None,
            _interval: interval,
            _changes: [changes, repos],
        };
        // At launch: what waited from before is committed, and the vault syncs.
        committer.run(true, cx);
        committer
    }

    /// Why the last try did not commit, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone()
    }

    /// Whether a commit or a sync is under way.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// What the status bar says of the vault's sync, if anything (`atelier-sync-states`).
    pub fn said(&self) -> Option<Said> {
        let running = self.phase.as_ref().filter(|_| self.phase_shown);
        let phase = running.and_then(|phase| *phase.lock().unwrap_or_else(|e| e.into_inner()));
        phase.map(Said::Syncing).or_else(|| self.synced.clone())
    }

    /// The window came to the front (`true`) or went behind another app. In front: the vault
    /// syncs, at most once per `SYNC_FOCUS_GAP`.
    pub fn activated(&mut self, active: bool, cx: &mut Context<Self>) {
        self.active = active;
        // A note waiting to be seen: its while starts now, or waits until you are back.
        self.fade(cx);
        if active {
            self.focused(cx);
        }
    }

    fn focused(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.last_focus_sync.is_some_and(|last| now.saturating_duration_since(last) < sync::SYNC_FOCUS_GAP) {
            return;
        }
        self.last_focus_sync = Some(now);
        self.sync(cx);
    }

    /// "Sync now" (⇧⌘P): what waits is committed, then the vault syncs, at once.
    pub fn sync_now(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
    }

    /// Syncs now, or once the job running is done.
    fn sync(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            self.sync_again = true;
        } else {
            self.run(true, cx);
        }
    }

    /// The vault changed: its commit waits until it holds still.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let first = self.burst.map_or(now, |(first, _)| first);
        self.burst = Some((first, now));
        self.arm(cx);
    }

    /// One timer, for when the burst is due.
    fn arm(&mut self, cx: &mut Context<Self>) {
        let Some((first, last)) = self.burst else { return };
        let now = cx.background_executor().now();
        let wait = autocommit::wait(now.saturating_duration_since(first), now.saturating_duration_since(last));
        self._timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |committer, cx| committer.due(cx));
        }));
    }

    fn due(&mut self, cx: &mut Context<Self>) {
        let Some((first, last)) = self.burst else { return };
        let now = cx.background_executor().now();
        if autocommit::wait(now.saturating_duration_since(first), now.saturating_duration_since(last)) > Duration::ZERO
        {
            return self.arm(cx);
        }
        self.run(false, cx);
    }

    /// The one job, off the UI thread: commits what changed (the agents' writes under their names),
    /// then syncs, so a merge never meets an uncommitted card. Its phase is said once it takes
    /// long, woken by the git thread, never polled. Run for a burst of changes (`sync` false), it
    /// syncs only what it committed: a pull's own writes commit nothing, and fetch nothing more.
    fn run(&mut self, sync: bool, cx: &mut Context<Self>) {
        if self.busy {
            match sync {
                true => self.sync_again = true,
                false => self.again = true,
            }
            return;
        }
        self.burst = None;
        self.busy = true;
        let writes = self.agents.read(cx).writes().clone();
        let (root, you) = (self.root.clone(), self.you.clone());
        let phase = Arc::new(Mutex::new(None));
        let woken = Wakeup::new();
        self.phase = Some(phase.clone());
        let job = cx.background_executor().spawn({
            let woken = woken.clone();
            async move {
                let committed = (|| {
                    let changes = autocommit::pending(&root)?;
                    let paths: Vec<String> = changes.iter().map(|(changed, _)| changed.path.clone()).collect();
                    if !changes.is_empty() {
                        autocommit::commit_all(&root, &changes, &writes)?;
                    }
                    Ok::<_, String>(paths)
                })();
                let new = committed.as_ref().is_ok_and(|paths| !paths.is_empty());
                let synced = (sync || new).then(|| {
                    sync::run(&root, &you, &|now| {
                        *phase.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
                        woken.signal();
                    })
                });
                woken.close();
                (committed, synced)
            }
        });
        // Said once it has run `SYNCING_AFTER`; then each phase as it comes.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(sync::SYNCING_AFTER).await;
            let _ = this.update(cx, |committer, cx| {
                committer.phase_shown = committer.busy;
                cx.notify();
            });
            while woken.wait().await {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let (committed, synced) = job.await;
            let _ = this.update(cx, |committer, cx| committer.done(committed, synced, cx));
        })
        .detach();
    }

    /// What the job came to: said, and what was asked meanwhile run next.
    fn done(&mut self, committed: Result<Vec<String>, String>, synced: Option<sync::Outcome>, cx: &mut Context<Self>) {
        (self.busy, self.phase, self.phase_shown) = (false, None, false);
        match committed {
            Ok(paths) => {
                self.trouble = None;
                self.agents.update(cx, |agents, _| agents.committed(&paths));
            }
            Err(why) => self.trouble = Some(format!("vault changes not committed: {why}").into()),
        }
        // No sync this time: what the last one said stands.
        let Some(synced) = synced else { return self.next(cx) };
        match Said::after(&synced) {
            // A pull, or a clash, is said until you have seen it for its while.
            note @ Some(Said::Pulled { .. } | Said::Clashed(_)) => {
                self.synced = note;
                self.fade(cx);
            }
            // In sync again (the job a pull's own writes wake, a later sync): a note still to be
            // seen stays.
            None if self.lasting() => {}
            said => {
                self.synced = said;
                self._fade = None;
            }
        }
        self.next(cx);
    }

    /// Whether what is said is a note that goes only once seen: a pull, a clash.
    fn lasting(&self) -> bool {
        matches!(self.synced, Some(Said::Pulled { .. } | Said::Clashed(_)))
    }

    /// Starts the while a lasting note stays, from now, if the window is in front to see it.
    fn fade(&mut self, cx: &mut Context<Self>) {
        self._fade = (self.active && self.lasting()).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(sync::PULLED_FADE).await;
                let _ = this.update(cx, |committer, cx| {
                    committer.synced = None;
                    committer._fade = None;
                    cx.notify();
                });
            })
        });
    }

    /// Runs what was asked while the job ran.
    fn next(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.again) {
            self.changed(cx);
        }
        if std::mem::take(&mut self.sync_again) {
            self.sync(cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use atelier_core::autocommit::COMMIT_SETTLE as SETTLE;
    use atelier_core::vault::Vault;
    use gpui::{AppContext, TestAppContext};
    use std::path::Path;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    /// A vault in a repository, its first commit made, and its committer.
    fn committed_vault(cx: &mut TestAppContext, repo: bool) -> (TempDir, Entity<VaultModel>, Entity<Committer>) {
        cx.executor().allow_parking();
        let vault = TempDir::vault(&[
            ("boards/b/board.yml", "columns: [todo, doing, done]\n"),
            ("boards/b/old.md", "---\nstatus: todo\n---\n# Old\n"),
        ]);
        if repo {
            git(&vault.0, &["init", "-q"]);
            for (key, value) in
                [("user.name", "David"), ("user.email", "david@example.com"), ("commit.gpgsign", "false")]
            {
                git(&vault.0, &["config", key, value]);
            }
            git(&vault.0, &["add", "boards"]);
            git(&vault.0, &["commit", "-q", "-m", "first"]);
        }
        let root = vault.0.clone();
        let model = cx.new(|cx| VaultModel::new(root.clone(), Vault::load(&root).unwrap(), cx));
        let committer = cx.new(|cx| Committer::new(model.clone(), cx));
        // Its launch job (a commit of what waited, a sync) done before the test changes anything.
        assert!(until(cx, |cx| committer.read_with(cx, |committer, _| !committer.busy)));
        (vault, model, committer)
    }

    fn commits(vault: &TempDir) -> usize {
        git(&vault.0, &["rev-list", "--count", "HEAD"]).trim().parse().unwrap()
    }

    /// A bare remote the vault pushes to, and a teammate's clone of it.
    fn with_remote(vault: &TempDir) -> (TempDir, TempDir) {
        let (remote, sam) = (TempDir::new(), TempDir::new());
        git(&remote.0, &["init", "-q", "--bare"]);
        git(&vault.0, &["remote", "add", "origin", remote.0.to_str().unwrap()]);
        git(&vault.0, &["push", "-q", "-u", "origin", "HEAD"]);
        let out = Command::new("git").arg("clone").arg("-q").arg(&remote.0).arg(&sam.0).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        for (key, value) in [("user.name", "Sam"), ("user.email", "sam@example.com"), ("commit.gpgsign", "false")] {
            git(&sam.0, &["config", key, value]);
        }
        (remote, sam)
    }

    /// The teammate commits `text` at `path` and pushes it.
    fn pushed_by(sam: &TempDir, path: &str, text: &str) {
        git(&sam.0, &["pull", "-q", "--no-rebase"]);
        std::fs::write(sam.0.join(path), text).unwrap();
        git(&sam.0, &["add", path]);
        git(&sam.0, &["commit", "-q", "-m", path]);
        git(&sam.0, &["push", "-q"]);
    }

    /// Lets real time pass, the test clock still, until `done` (git runs on real threads).
    fn until(cx: &mut TestAppContext, done: impl Fn(&mut TestAppContext) -> bool) -> bool {
        (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            cx.run_until_parked();
            done(cx)
        })
    }

    fn said(committer: &Entity<Committer>, cx: &mut TestAppContext) -> Option<Said> {
        committer.read_with(cx, |committer, _| committer.said())
    }

    #[gpui::test]
    fn a_commit_is_pushed_and_what_a_teammate_pushed_arrives_on_focus_and_is_said(cx: &mut TestAppContext) {
        let (vault, model, committer) = committed_vault(cx, true);
        let (remote, sam) = with_remote(&vault);
        write_heard(cx, &model, &vault, "boards/b/old.md", "---\nstatus: doing\n---\n# Old\n");
        pass(cx, SETTLE.as_secs() + 2);
        let pushed = |_: &mut TestAppContext| git(&remote.0, &["rev-list", "--count", "HEAD"]).trim() == "2";
        assert!(until(cx, pushed), "pushed once committed");
        pushed_by(&sam, "boards/b/sam.md", "---\nstatus: todo\n---\n# Sam\n");
        committer.update(cx, |committer, cx| committer.activated(true, cx));
        assert!(until(cx, |_| vault.0.join("boards/b/sam.md").exists()), "pulled on focus");
        assert!(until(cx, |cx| said(&committer, cx).is_some()));
        let pulled = Some(Said::Pulled { changes: 1, assigned: vec![] });
        assert_eq!(said(&committer, cx), pulled);
        // What the pull wrote wakes a job of its own, which finds nothing new: the note stays,
        // and nothing went to the network for it.
        let fetched = || std::fs::metadata(vault.0.join(".git/FETCH_HEAD")).unwrap().modified().unwrap();
        let before = fetched();
        std::thread::sleep(Duration::from_millis(20));
        pass(cx, SETTLE.as_secs() + 1);
        assert!(until(cx, |cx| committer.read_with(cx, |committer, _| !committer.busy)));
        assert_eq!(said(&committer, cx), pulled, "said for its while, not until the next sync");
        assert_eq!(fetched(), before, "nothing committed: no sync");
        cx.executor().advance_clock(atelier_core::sync::PULLED_FADE);
        cx.run_until_parked();
        assert_eq!(said(&committer, cx), None, "it fades");
    }

    #[gpui::test]
    fn focus_syncs_at_most_once_in_a_while_and_the_interval_on_its_own(cx: &mut TestAppContext) {
        let (vault, _model, committer) = committed_vault(cx, true);
        let (_remote, sam) = with_remote(&vault);
        committer.update(cx, |committer, cx| committer.activated(true, cx));
        assert!(until(cx, |cx| committer.read_with(cx, |committer, _| !committer.busy)));
        pushed_by(&sam, "boards/b/one.md", "---\nstatus: todo\n---\n");
        committer.update(cx, |committer, cx| committer.activated(true, cx));
        assert!(!until(cx, |_| vault.0.join("boards/b/one.md").exists()), "focus again at once: no sync");
        cx.executor().advance_clock(atelier_core::sync::SYNC_INTERVAL);
        assert!(until(cx, |_| vault.0.join("boards/b/one.md").exists()), "the interval syncs");
    }

    #[gpui::test]
    fn a_clash_while_you_are_away_keeps_yours_and_is_said_until_you_have_seen_it(cx: &mut TestAppContext) {
        use atelier_core::sync::{Clash, ClashKind};
        let (vault, model, committer) = committed_vault(cx, true);
        let (_remote, sam) = with_remote(&vault);
        committer.update(cx, |committer, cx| committer.activated(false, cx));
        pushed_by(&sam, "boards/b/old.md", "---\nstatus: done\n---\n# Old\n");
        write_heard(cx, &model, &vault, "boards/b/old.md", "---\nstatus: doing\n---\n# Old\n");
        pass(cx, SETTLE.as_secs() + 2);
        assert!(until(cx, |cx| said(&committer, cx).is_some()));
        let clash = Clash { file: "boards/b/old.md".into(), who: "Sam".into(), kind: ClashKind::BothChanged };
        assert_eq!(said(&committer, cx), Some(Said::Clashed(vec![clash])));
        assert!(std::fs::read_to_string(vault.0.join("boards/b/old.md")).unwrap().contains("doing"), "yours kept");
        cx.executor().advance_clock(atelier_core::sync::PULLED_FADE * 3);
        cx.run_until_parked();
        assert!(said(&committer, cx).is_some(), "away: still said");
        committer.update(cx, |committer, cx| committer.activated(true, cx));
        assert!(until(cx, |cx| !committer.read_with(cx, |committer, _| committer.busy)));
        assert!(said(&committer, cx).is_some(), "back: said for its while");
        cx.executor().advance_clock(atelier_core::sync::PULLED_FADE);
        cx.run_until_parked();
        assert!(until(cx, |cx| said(&committer, cx).is_none()), "seen: it goes");
    }

    /// Writes `contents` to `path` in the vault and waits, the test clock still, until its model has
    /// heard it: the clock then runs from when the change reached the committer, however late the
    /// system told of it.
    fn write_heard(cx: &mut TestAppContext, model: &Entity<VaultModel>, vault: &TempDir, path: &str, contents: &str) {
        let heard = std::rc::Rc::new(std::cell::Cell::new(false));
        let (files, repos) = (heard.clone(), heard.clone());
        let listening = cx.update(|cx| {
            [
                cx.subscribe(model, move |_, _: &VaultChanged, _| files.set(true)),
                cx.subscribe(model, move |_, _: &ReposChanged, _| repos.set(true)),
            ]
        });
        std::fs::write(vault.0.join(path), contents).unwrap();
        assert!(until(cx, |_| heard.get()), "the vault's model hears {path}");
        drop(listening);
    }

    /// Lets real time and the test clock run, `seconds` of the clock, in small steps.
    fn pass(cx: &mut TestAppContext, seconds: u64) {
        for _ in 0..seconds * 10 {
            std::thread::sleep(Duration::from_millis(5));
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn a_burst_of_moves_is_one_commit_once_the_vault_holds_still(cx: &mut TestAppContext) {
        let (vault, model, _committer) = committed_vault(cx, true);
        for n in 0..20 {
            std::fs::write(vault.0.join(format!("boards/b/new-{n}.md")), "---\nstatus: todo\n---\n# New\n").unwrap();
        }
        model.update(cx, |model, cx| model.move_task(&atelier_core::task::TaskId::parse("old").unwrap(), "doing", cx));
        pass(cx, 2);
        assert_eq!(commits(&vault), 1, "not while it settles");
        pass(cx, SETTLE.as_secs() + 2);
        assert_eq!(commits(&vault), 2, "once it has");
        let message = git(&vault.0, &["log", "-1", "--format=%B"]);
        assert!(
            message.contains("old: todo \u{2192} doing") && message.contains("new-3: created in todo"),
            "{message}"
        );
        assert_eq!(git(&vault.0, &["status", "--porcelain", "--", "boards"]), "", "nothing left");
    }

    #[gpui::test]
    fn a_change_to_repos_yml_is_committed_as_a_board_s_file_is(cx: &mut TestAppContext) {
        let (vault, model, _committer) = committed_vault(cx, true);
        write_heard(cx, &model, &vault, "repos.yml", "github.com/me/b:\n");
        pass(cx, SETTLE.as_secs() + 2);
        assert_eq!(commits(&vault), 2, "versioned, so it reaches your other Macs");
        let message = git(&vault.0, &["log", "-1", "--format=%B"]);
        assert!(message.contains("repos.yml"), "{message}");
        assert_eq!(git(&vault.0, &["status", "--porcelain", "--", "repos.yml"]), "", "nothing left");
    }

    #[gpui::test]
    fn an_agent_s_write_is_committed_under_its_name(cx: &mut TestAppContext) {
        use atelier_core::protocol::Request;
        use atelier_core::space::PaneId;
        let (vault, model, _committer) = committed_vault(cx, true);
        let agents = model.read_with(cx, |model, _| model.agents().clone());
        let task = atelier_core::task::TaskId::parse("old").unwrap();
        agents.update(cx, |agents, cx| {
            agents.opened(&task, PaneId(0));
            let claude = atelier_core::agents::Detail { harness: Some("claude".into()), ..Default::default() };
            agents
                .report_with(
                    &task,
                    PaneId(0),
                    atelier_core::agents::Report::Working,
                    claude,
                    std::time::SystemTime::now(),
                    cx,
                )
                .unwrap();
            agents
                .answer(&Request::Wrote { task: task.clone(), pane: PaneId(0), path: "boards/b/old.md".into() }, cx)
                .unwrap();
        });
        write_heard(cx, &model, &vault, "boards/b/old.md", "---\nstatus: doing\n---\n# Old\n");
        pass(cx, SETTLE.as_secs() + 3);
        assert_eq!(git(&vault.0, &["log", "-1", "--format=%an | %s"]).trim(), "Claude Code | old: todo \u{2192} doing");
        assert!(agents.read_with(cx, |agents, _| agents.writes().is_empty()), "committed: forgotten");
    }

    #[gpui::test]
    fn what_cannot_be_committed_is_said(cx: &mut TestAppContext) {
        let (vault, model, committer) = committed_vault(cx, false);
        write_heard(cx, &model, &vault, "boards/b/old.md", "---\nstatus: doing\n---\n# Old\n");
        pass(cx, SETTLE.as_secs() + 3);
        let said = committer.read_with(cx, |committer, _| committer.trouble()).expect("said");
        assert!(said.contains("not a git repository"), "{said}");
    }
}

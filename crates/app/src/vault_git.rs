//! The vault's auto-commit, in the app (decisions.md §12, `docs/plans/auto-commit.md`): every
//! change to the boards, whoever made it, is committed once the vault holds still, off the UI
//! thread; an agent's edits under its name. What cannot be committed is said in the status bar,
//! and waits for the next try.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use atelier_core::autocommit;
use gpui::{Context, Entity, SharedString, Subscription, Task};

use crate::agents_model::AgentsHandle;
use crate::vault_model::{VaultChanged, VaultModel};

pub struct Committer {
    root: PathBuf,
    /// The first and last change of the burst waiting to be committed, if one waits.
    burst: Option<(Instant, Instant)>,
    /// A commit being made: one at a time; a change meanwhile makes another after it.
    committing: bool,
    again: bool,
    trouble: Option<SharedString>,
    _timer: Option<Task<()>>,
    _changes: Subscription,
}

impl Committer {
    /// Commits the vault `model` holds as it changes; what waits from before (a change made while
    /// the app was closed) too, once it settles.
    pub fn new(model: Entity<VaultModel>, cx: &mut Context<Self>) -> Committer {
        let root = model.read(cx).root().to_path_buf();
        let changes = cx.subscribe(&model, |committer, _, _: &VaultChanged, cx| committer.changed(cx));
        // Quitting commits what waits, as quitting saves a space: waited for, off the UI thread.
        cx.on_app_quit(|committer, cx| {
            let root = committer.root.clone();
            let waiting = committer.burst.take().is_some();
            let writes =
                cx.try_global::<AgentsHandle>().map(|agents| agents.0.read(cx).writes().clone()).unwrap_or_default();
            cx.background_executor().spawn(async move {
                // Quitting, nothing can be shown: what fails stays uncommitted in the vault, and the
                // next launch commits it, or says why.
                if waiting && let Ok(changes) = autocommit::pending(&root) {
                    let _ = autocommit::commit_all(&root, &changes, &writes);
                }
            })
        })
        .detach();
        let mut committer = Committer {
            root,
            burst: None,
            committing: false,
            again: false,
            trouble: None,
            _timer: None,
            _changes: changes,
        };
        committer.changed(cx);
        committer
    }

    /// Why the last try did not commit, for the status bar.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone()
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
        self.commit(cx);
    }

    /// Commits what changed, off the UI thread: the agents' writes under their names.
    fn commit(&mut self, cx: &mut Context<Self>) {
        if self.committing {
            self.again = true;
            return;
        }
        self.burst = None;
        self.committing = true;
        let writes =
            cx.try_global::<AgentsHandle>().map(|agents| agents.0.read(cx).writes().clone()).unwrap_or_default();
        let root = self.root.clone();
        let committing = cx.background_executor().spawn(async move {
            let changes = autocommit::pending(&root)?;
            let paths: Vec<String> = changes.iter().map(|(changed, _)| changed.path.clone()).collect();
            if !changes.is_empty() {
                autocommit::commit_all(&root, &changes, &writes)?;
            }
            Ok::<_, String>(paths)
        });
        cx.spawn(async move |this, cx| {
            let committed = committing.await;
            let _ = this.update(cx, |committer, cx| {
                committer.committing = false;
                match committed {
                    Ok(paths) => {
                        committer.trouble = None;
                        if let Some(agents) = cx.try_global::<AgentsHandle>().map(|agents| agents.0.clone()) {
                            agents.update(cx, |agents, _| agents.committed(&paths));
                        }
                    }
                    Err(why) => committer.trouble = Some(format!("vault changes not committed: {why}").into()),
                }
                if std::mem::take(&mut committer.again) {
                    committer.changed(cx);
                }
                cx.notify();
            });
        })
        .detach();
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
        (vault, model, committer)
    }

    fn commits(vault: &TempDir) -> usize {
        git(&vault.0, &["rev-list", "--count", "HEAD"]).trim().parse().unwrap()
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
    fn an_agent_s_write_is_committed_under_its_name(cx: &mut TestAppContext) {
        use atelier_core::protocol::Request;
        use atelier_core::space::PaneId;
        let agents = cx.new(|_| crate::agents_model::AgentsModel::default());
        cx.update(|cx| cx.set_global(AgentsHandle(agents.clone())));
        let (vault, _model, _committer) = committed_vault(cx, true);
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
        std::fs::write(vault.0.join("boards/b/old.md"), "---\nstatus: doing\n---\n# Old\n").unwrap();
        pass(cx, SETTLE.as_secs() + 3);
        assert_eq!(git(&vault.0, &["log", "-1", "--format=%an | %s"]).trim(), "Claude Code | old: todo \u{2192} doing");
        assert!(agents.read_with(cx, |agents, _| agents.writes().is_empty()), "committed: forgotten");
    }

    #[gpui::test]
    fn what_cannot_be_committed_is_said(cx: &mut TestAppContext) {
        let (vault, _model, committer) = committed_vault(cx, false);
        std::fs::write(vault.0.join("boards/b/old.md"), "---\nstatus: doing\n---\n# Old\n").unwrap();
        pass(cx, SETTLE.as_secs() + 3);
        let said = committer.read_with(cx, |committer, _| committer.trouble()).expect("said");
        assert!(said.contains("not a git repository"), "{said}");
    }
}

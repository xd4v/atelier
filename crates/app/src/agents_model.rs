//! The agents the app has heard from (decisions.md §7), app-wide: what `atl status` reports over
//! the socket, kept per live pane, for every surface that shows a dot.

use std::collections::{BTreeSet, HashMap};
use std::time::SystemTime;

use atelier_core::agents::{Agents, Detail, Report, Running};
use atelier_core::news::News;
use atelier_core::protocol::{Code, Refusal, Reply, Request, Response};
use atelier_core::space::PaneId;
use atelier_core::task::TaskId;
use gpui::{App, AppContext, Context};

use crate::socket_server::AppSocket;
use crate::vaults::{self, Vaults};

#[derive(Default)]
pub struct AgentsModel {
    agents: Agents,
    /// The panes open now: only they can have an agent.
    live: BTreeSet<(TaskId, PaneId)>,
    /// The vault's files agents wrote through their tools, by path, with who: committed under
    /// their name (decisions.md §12), forgotten once committed.
    writes: HashMap<String, String>,
    /// The panes you are looking at: a space's shown tabs, in the active window.
    looking: Option<(TaskId, Vec<PaneId>)>,
    /// What happened to each task since its agents' last turns: told at their next.
    news: News,
}

impl AgentsModel {
    /// The vault's files agents wrote and are not committed yet, by path, with the agent's name.
    pub fn writes(&self) -> &HashMap<String, String> {
        &self.writes
    }

    /// Forgets the writes of `paths`: committed.
    pub fn committed(&mut self, paths: &[String]) {
        for path in paths {
            self.writes.remove(path);
        }
    }

    pub fn agents(&self) -> &Agents {
        &self.agents
    }

    /// What happened to each task, for its agents' next turns: moves and hooks are told it here.
    pub fn news(&mut self) -> &mut News {
        &mut self.news
    }

    /// A task's pane opened: its agent may report.
    pub fn opened(&mut self, task: &TaskId, pane: PaneId) {
        self.live.insert((task.clone(), pane));
    }

    /// A pane closed or its program ended: its agent goes with it.
    pub fn closed(&mut self, task: &TaskId, pane: PaneId, cx: &mut Context<Self>) {
        self.live.remove(&(task.clone(), pane));
        // Its pane gone, nothing is kept for it; an agent quit in a pane still open is not gone:
        // the next one there hears from where it left off.
        self.news.gone(task, pane);
        self.quit(task, pane, cx);
    }

    /// The agent in a pane quit (its shell is back at its prompt): it goes; the pane stays open.
    pub fn quit(&mut self, task: &TaskId, pane: PaneId, cx: &mut Context<Self>) {
        if self.agents.forget(task, pane) {
            cx.notify();
        }
    }

    /// What you are looking at now (`None`: no space, or the window is not active): a turn over
    /// in it is seen, now and as it ends.
    pub fn look(&mut self, looking: Option<(TaskId, Vec<PaneId>)>, cx: &mut Context<Self>) {
        self.looking = looking;
        if let Some((task, panes)) = &self.looking
            && self.agents.look(task, panes)
        {
            cx.notify();
        }
    }

    /// You saw what `pane`'s agent said last, before (a session resumed).
    pub fn saw(&mut self, task: &TaskId, pane: PaneId, cx: &mut Context<Self>) {
        if self.agents.look(task, &[pane]) {
            cx.notify();
        }
    }

    /// Whether you are looking at `pane` of `task`.
    fn looks_at(&self, task: &TaskId, pane: PaneId) -> bool {
        self.looking.as_ref().is_some_and(|(looked, panes)| looked == task && panes.contains(&pane))
    }

    /// You answered the permission prompt in a pane (Enter): its agent works again.
    pub fn answered(&mut self, task: &TaskId, pane: PaneId, at: SystemTime, cx: &mut Context<Self>) {
        if self.agents.answered(task, pane, at) {
            cx.notify();
        }
    }

    /// What runs in a pane now, from its terminal: for its task's row.
    pub fn set_running(&mut self, task: &TaskId, pane: PaneId, running: Option<Running>, cx: &mut Context<Self>) {
        if self.live.contains(&(task.clone(), pane)) && self.agents.set_running(task, pane, running) {
            cx.notify();
        }
    }

    /// An agent's report, from `atl status` in its pane: noted, or refused for a pane not open.
    #[cfg(test)]
    pub fn report(
        &mut self,
        task: &TaskId,
        pane: PaneId,
        report: Report,
        at: SystemTime,
        cx: &mut Context<Self>,
    ) -> Response {
        self.report_with(task, pane, report, Detail::default(), at, cx)
    }

    /// An agent's report with what its hook said (who it is, why it waits, what it runs); at a
    /// turn's start, answered with what happened to its task since its last.
    pub fn report_with(
        &mut self,
        task: &TaskId,
        pane: PaneId,
        report: Report,
        detail: Detail,
        at: SystemTime,
        cx: &mut Context<Self>,
    ) -> Response {
        if !self.live.contains(&(task.clone(), pane)) {
            return Err(Refusal::failed(format!("no pane {} of {task} is open in this Atelier", pane.0)));
        }
        let turn = detail.turn;
        let mut changed = self.agents.report_with(task, pane, report, detail, at);
        // A turn that ends before your eyes is seen as it ends.
        if self.looks_at(task, pane) {
            changed |= self.agents.look(task, &[pane]);
        }
        if changed {
            cx.notify();
        }
        match turn.then(|| self.news.turn(task, pane)).flatten() {
            Some(text) => Ok(Reply::Said { text }),
            None => Ok(Reply::Noted),
        }
    }

    /// Answers what the socket asked of the app's state.
    pub(crate) fn answer(&mut self, request: &Request, cx: &mut Context<Self>) -> Response {
        match request {
            Request::Status { task, pane, report, detail } => {
                self.report_with(task, *pane, *report, detail.clone(), SystemTime::now(), cx)
            }
            Request::Ping => Ok(Reply::Pong { version: env!("CARGO_PKG_VERSION").into(), pid: std::process::id() }),
            Request::Wrote { task, pane, path } => {
                if !self.live.contains(&(task.clone(), *pane)) {
                    return Err(Refusal::failed(format!("no pane {} of {task} is open in this Atelier", pane.0)));
                }
                // Its harness's name, as everywhere; an agent that never said what it is, `agent`.
                let harness = self.agents.of_pane(task, *pane).and_then(|agent| agent.harness.clone());
                let name = harness.map_or_else(
                    || "agent".to_string(),
                    |name| atelier_core::agents::Harness::parse(&name).map_or(name, |known| known.title().to_string()),
                );
                self.writes.insert(path.clone(), name);
                Ok(Reply::Noted)
            }
            _ => Err(Refusal::new(Code::Unknown, "not a request of agents' states")),
        }
    }
}

/// Answers, on the UI thread, what the socket asks of the app's state: woken when something
/// waits, never polling; a batch in one go. Each request goes to the vault it names (several
/// vaults): its agents, or its workspace.
pub fn serve(socket: &AppSocket, cx: &mut App) {
    let wakeup = socket.wakeup();
    let inbox = socket.inbox();
    cx.spawn(async move |cx| {
        while wakeup.wait().await {
            for asked in inbox.take() {
                // Its vault, as the open ones are named: their real folders.
                let named = asked.vault().map(|vault| vault.canonicalize().unwrap_or_else(|_| vault.to_path_buf()));
                let found = cx.update(|cx| {
                    let vaults = cx.try_global::<Vaults>()?;
                    let roots: Vec<_> = vaults.all().iter().map(|open| open.root.clone()).collect();
                    Some(vaults::route(&roots, named.as_deref()).map(|index| {
                        let open = &vaults.all()[index];
                        (open.model.read(cx).agents().clone(), open.workspace.clone())
                    }))
                });
                let (agents, workspace) = match found {
                    Some(Ok(found)) => found,
                    Some(Err(refused)) => {
                        asked.answer(Err(refused));
                        continue;
                    }
                    None => {
                        asked.answer(Err(Refusal::failed("Atelier has no vault open")));
                        continue;
                    }
                };
                match asked.request() {
                    Request::Status { .. } | Request::Ping | Request::Wrote { .. } => {
                        agents.update(cx, |agents, cx| {
                            let response = agents.answer(asked.request(), cx);
                            asked.answer(response);
                        })
                    }
                    // What runs in a task's space: its vault's window's.
                    _ => {
                        let (request, answer) = asked.into_parts();
                        let no_window = || Err(Refusal::failed("Atelier has no window open on that vault"));
                        let Some((window, workspace)) = workspace else {
                            answer(no_window());
                            continue;
                        };
                        // The answer goes with the request: if the window is gone, it is dropped and the
                        // connection hears Atelier did not get to it.
                        let _ = cx.update_window(window, |_, window, cx| {
                            workspace.update(cx, |workspace, cx| workspace.live(request, answer, window, cx))
                        });
                    }
                }
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};

    fn task() -> TaskId {
        TaskId::parse("fix-auth").unwrap()
    }

    #[gpui::test]
    fn what_an_agent_wrote_is_kept_under_its_name_until_committed(cx: &mut TestAppContext) {
        let model = cx.new(|_| AgentsModel::default());
        model.update(cx, |model, cx| {
            let wrote = |path: &str| Request::Wrote { task: task(), pane: PaneId(1), path: path.into() };
            assert!(model.answer(&wrote("boards/b/x.md"), cx).is_err(), "no such pane open");
            model.opened(&task(), PaneId(1));
            let claude = atelier_core::agents::Detail { harness: Some("claude".into()), ..Default::default() };
            model.report_with(&task(), PaneId(1), Report::Working, claude, SystemTime::now(), cx).unwrap();
            assert_eq!(model.answer(&wrote("boards/b/x.md"), cx), Ok(Reply::Noted));
            assert_eq!(model.writes().get("boards/b/x.md").map(String::as_str), Some("Claude Code"));
            model.committed(&["boards/b/x.md".to_string()]);
            assert!(model.writes().is_empty());
        });
    }

    #[gpui::test]
    fn only_a_turn_s_start_hears_its_task_s_news_and_a_closed_pane_s_agent_holds_none(cx: &mut TestAppContext) {
        let model = cx.new(|_| AgentsModel::default());
        let now = SystemTime::now();
        model.update(cx, |model, cx| {
            let turn = || atelier_core::agents::Detail { turn: true, ..Default::default() };
            model.opened(&task(), PaneId(1));
            model.opened(&task(), PaneId(2));
            model.report_with(&task(), PaneId(2), Report::Working, turn(), now, cx).unwrap();
            model.news().moved(&task(), Some("review"), "done", true);
            assert_eq!(model.report(&task(), PaneId(1), Report::Working, now, cx), Ok(Reply::Noted), "mid-turn");
            let said = model.report_with(&task(), PaneId(1), Report::Working, turn(), now, cx);
            assert!(matches!(said, Ok(Reply::Said { text }) if text.contains("from review to done")));
            // Pane 2's agent has not heard it; gone with its pane, nothing is kept for it.
            model.closed(&task(), PaneId(2), cx);
            model.opened(&task(), PaneId(2));
            let again = model.report_with(&task(), PaneId(2), Report::Working, turn(), now, cx);
            assert_eq!(again, Ok(Reply::Noted), "a new agent there: since the task's last turn");
        });
    }

    #[gpui::test]
    fn an_open_pane_s_agent_is_noted_and_goes_with_its_pane(cx: &mut TestAppContext) {
        let model = cx.new(|_| AgentsModel::default());
        let now = SystemTime::now();
        model.update(cx, |model, cx| {
            let refused = model.report(&task(), PaneId(1), Report::Working, now, cx).unwrap_err();
            assert!(refused.message.contains("no pane 1"), "{}", refused.message);
            assert_eq!(model.agents().counts(), (0, 0), "nothing lit for a pane not open");

            model.opened(&task(), PaneId(1));
            assert_eq!(model.report(&task(), PaneId(1), Report::Working, now, cx), Ok(Reply::Noted));
            assert_eq!(model.agents().counts(), (1, 0));

            model.closed(&task(), PaneId(1), cx);
            assert_eq!(model.agents().counts(), (0, 0));
            assert!(model.report(&task(), PaneId(1), Report::Done, now, cx).is_err(), "closed: no longer");
        });
    }

    #[gpui::test]
    fn a_turn_ending_where_you_look_is_seen_and_one_elsewhere_once_you_look(cx: &mut TestAppContext) {
        let model = cx.new(|_| AgentsModel::default());
        let now = SystemTime::now();
        model.update(cx, |model, cx| {
            for pane in [PaneId(0), PaneId(1)] {
                model.opened(&task(), pane);
                model.report(&task(), pane, Report::Working, now, cx).unwrap();
            }
            model.look(Some((task(), vec![PaneId(0)])), cx);
            model.report(&task(), PaneId(0), Report::Done, now, cx).unwrap();
            model.report(&task(), PaneId(1), Report::Done, now, cx).unwrap();
            assert_eq!(model.agents().counts().1, 1, "the one you watched end is seen");
            model.look(None, cx);
            model.report(&task(), PaneId(0), Report::Working, now, cx).unwrap();
            model.report(&task(), PaneId(0), Report::Done, now, cx).unwrap();
            assert_eq!(model.agents().counts().1, 2, "away: both unseen");
            model.look(Some((task(), vec![PaneId(0), PaneId(1)])), cx);
            assert_eq!(model.agents().counts().1, 0, "looked at: seen");
        });
    }
}

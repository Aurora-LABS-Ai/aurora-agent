//! The chips the window places (`aurora_panels::chips`): the chat's checklist,
//! sub-agents and code index in the header, and the project's background runs under the
//! message box. Each draws nothing while there is nothing to show.

use aurora_engine_link::EngineLink;
use aurora_panels::chips::{
    AgentsEvent, BackgroundRuns, Checklist, CodeIndex, RunStatus, RunsEvent, SubAgents, SubagentRail,
};
use aurora_transcript::RunState;
use gpui_kit::{AppContext as _, Context, Entity, Window};

use crate::{guarded_host::Guarded, notices::stopped_run, pages::Page, shell::Shell};

impl Shell {
    /// Shown under the message box, which makes room when the first one starts.
    fn place_runs(&mut self, runs: Entity<BackgroundRuns>, cx: &mut Context<Self>) {
        let mut had = false;
        cx.observe(&runs, move |_, runs, cx| {
            // The rows of the commands say what became of them.
            let listed = runs.read(cx).runs().iter().map(|run| {
                let state = match run.status {
                    RunStatus::Running => RunState::Running,
                    RunStatus::Stopped => RunState::Stopped,
                    RunStatus::Exited => RunState::Ended(run.exit_code),
                };
                (run.process_id.clone(), state)
            });
            aurora_transcript::tell_runs(listed.collect(), cx);
            let has = runs.read(cx).counts().is_some();
            if has != had {
                had = has;
                cx.notify();
            }
        })
        .detach();
        self.runs = Some(runs);
    }

    /// It takes a place in the header only while it has something to say.
    fn place_code_index(&mut self, index: Entity<CodeIndex>, cx: &mut Context<Self>) {
        let mut had = false;
        cx.observe(&index, move |_, index, cx| {
            let has = index.read(cx).is_shown();
            if has != had {
                had = has;
                cx.notify();
            }
        })
        .detach();
        self.code_index = Some(index);
    }

    pub fn make_chips(&mut self, link: EngineLink, cx: &mut Context<Self>) {
        // Indexing is asked for the way Settings asks for it, not as a chat.
        if let Some(host) = self.page_host() {
            let index = cx.new(|_| CodeIndex::new(host));
            self.place_code_index(index, cx);
        }
        let host = Guarded::open(link, self.options.log_commands);
        self.checklist = Some(cx.new(|cx| Checklist::new(host.clone(), cx)));
        self.sub_agents = Some(cx.new(|cx| SubAgents::new(host.clone(), cx)));
        let runs = cx.new(|cx| BackgroundRuns::new(host, cx));
        self.runs_events = Some(cx.subscribe(&runs, |this, _, event, cx| {
            let RunsEvent::Stopped(run) = event;
            // A picture it was making says it was stopped.
            this.transcript
                .update(cx, |view, cx| view.background_stopped(&run.process_id, cx));
            if let Some(chat) = run.thread_id.clone() {
                this.tell_chat(chat, stopped_run(run), cx);
            }
        }));
        self.place_runs(runs, cx);
    }

    /// A row of the sub-agents chip opens that agent's own tab. It needs the
    /// window, so it is followed from the first draw.
    pub fn follow_sub_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.make_agent_rail(window, cx);
        if self.sub_agents_events.is_some() {
            return;
        }
        let Some(chip) = self.sub_agents.clone() else {
            return;
        };
        self.sub_agents_events = Some(cx.subscribe_in(
            &chip,
            window,
            |this, _, event: &AgentsEvent, window, cx| {
                let AgentsEvent::Open { parent, agent, title } = event;
                this.make_panel(window, cx);
                if let Some(dock) = this.dock.clone() {
                    let (parent, agent, title) = (parent.clone(), agent.clone(), title.clone());
                    dock.update(cx, |dock, cx| {
                        dock.open_agent(parent, agent, title, window, cx);
                    });
                }
            },
        ));
    }

    /// The cards on the icon rail; they need the window, so they are made on
    /// the first draw after the engine is up.
    fn make_agent_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.agent_rail.is_some() {
            return;
        }
        let Some(link) = self.engine.link() else {
            return;
        };
        let host = Guarded::open(link, self.options.log_commands);
        let chat = self.selected.clone();
        let rail = cx.new(|cx| SubagentRail::new(host, window, cx));
        rail.update(cx, |rail, cx| rail.set_chat(chat, window, cx));
        self.agent_rail_events = Some(cx.subscribe_in(
            &rail,
            window,
            |this, _, event: &AgentsEvent, window, cx| {
                let AgentsEvent::Open { parent, agent, title } = event;
                this.show_page(Page::Home, cx);
                this.make_panel(window, cx);
                if let Some(dock) = this.dock.clone() {
                    let (parent, agent, title) = (parent.clone(), agent.clone(), title.clone());
                    dock.update(cx, |dock, cx| {
                        dock.open_agent(parent, agent, title, window, cx);
                    });
                }
            },
        ));
        self.agent_rail = Some(rail);
    }

    /// They follow the open chat, its project and whether its turn runs.
    pub fn sync_chips(&mut self, cx: &mut Context<Self>) {
        let chat = self.selected.clone();
        let running = chat.as_ref().is_some_and(|id| self.running.contains_key(id));
        let root = chat
            .as_ref()
            .and_then(|id| self.rail.find(id))
            .map(|(project, _)| project.root.clone());
        if let Some(index) = &self.code_index {
            // Aurora Chat works in no project.
            let root = root.clone().filter(|_| !self.chat_surface());
            index.update(cx, |index, cx| index.set_project(root, running, cx));
        }
        if let Some(checklist) = &self.checklist {
            checklist.update(cx, |list, cx| list.set_chat(chat.clone(), running, cx));
        }
        if let Some(rail) = self.agent_rail.clone() {
            let (window, chat) = (self.window, chat.clone());
            // It needs the window, which may be drawing just now.
            cx.defer(move |cx| {
                let set = window.update(cx, |_, window, cx| {
                    rail.update(cx, |rail, cx| rail.set_chat(chat, window, cx))
                });
                if let Err(error) = set {
                    eprintln!("the sub-agent cards could not follow the chat: {error}");
                }
            });
        }
        if let Some(agents) = &self.sub_agents {
            agents.update(cx, |agents, cx| agents.set_chat(chat, cx));
        }
        if let Some(runs) = &self.runs {
            runs.update(cx, |runs, cx| runs.set_project(root, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use aurora_host::FakeHost;
    use gpui_kit::component::Root;
    use gpui_kit::{size, TestAppContext, VisualTestContext};
    use serde_json::json;

    use super::*;
    use crate::{command, options::Options};

    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| gpui_kit::test::TestWindowExt::render_frame(window, cx));
        }
        cx.run_until_parked();
    }

    /// Alvan, 2026-12-28: the count stood over the message box.
    #[gpui_kit::test]
    fn background_runs_stand_under_the_box_and_move_nothing(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            command::bind_keys(cx);
            aurora_editor::init(cx);
            aurora_theme::init(cx, aurora_theme::Appearance::Dark);
        });
        let host = Arc::new(FakeHost::new());
        host.answer("shell_background_runs", json!({ "projectDir": "d--demo", "runs": [] }));
        let mut made = None;
        let source = host.clone();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let options = Options { sample: true, ..Options::default() };
            let shell = cx.new(|cx| Shell::new(options, Instant::now(), window, cx));
            shell.update(cx, |shell, cx| {
                let runs = cx.new(|cx| BackgroundRuns::new(source, cx));
                runs.update(cx, |runs, cx| runs.set_project(Some("D:\\demo".into()), cx));
                shell.place_runs(runs, cx);
            });
            made = Some(shell.clone());
            Root::new(shell, window, cx)
        });
        cx.simulate_resize(size(aurora_theme::WINDOW_WIDTH, aurora_theme::WINDOW_HEIGHT));
        draw(cx);
        let words = cx.debug_bounds("disclaimer").expect("the line under the box");
        let boxed = cx.debug_bounds("message-box").expect("the box");
        assert!(cx.debug_bounds("runs-popup").is_none());

        let run = json!({
            "processId": "p1", "title": "pnpm dev", "command": "pnpm dev", "status": "running",
            "threadId": "a"
        });
        host.emit("background-runs-changed", json!({ "projectDir": "d--demo", "runs": [run] }));
        draw(cx);
        let chip = cx.debug_bounds("runs-popup").expect("the count");
        let line = cx.debug_bounds("under-box").expect("the line");
        assert!(chip.top() >= boxed.bottom(), "under the box");
        assert_eq!(chip.right(), line.right(), "at its right end");
        assert_eq!(cx.debug_bounds("disclaimer"), Some(words), "the words stay");
        assert_eq!(cx.debug_bounds("message-box"), Some(boxed), "the box stays");
    }
}

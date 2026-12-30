//! Off-focus frame gallery. Only this executable registers the sample bodies.
use std::sync::Arc;
mod support;
#[path="support/agents.rs"] mod children;
#[path="support/files.rs"] mod project;
use aurora_host::Host;
use aurora_panels::{Dock, Kind, Registry, Surface, Tab};
use aurora_theme as theme;
use aurora_ui as ui;
use gpui_kit::*;

struct Sample(Kind);
impl Render for Sample {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let lines: &[&str] = match self.0 {
            Kind::Files => &["src", "Cargo.toml", "README.md"],
            Kind::Review => &["README.md   +4  −2", "src/main.rs   +15  −6"],
            Kind::Canvas => &["Release notes", "Project outline"],
            Kind::Agents => &["Running", "Check the file list", "Compare the changes"],
            _ => &[],
        };
        div().flex().flex_col().gap(t.space.s3).p(t.space.s4)
            .child(div().font_weight(t.roles.get(theme::Role::Strong).weight).child(self.0.label()))
            .children(lines.iter().map(|line| div().text_color(t.color.text_muted).child(*line)))
    }
}
fn sample(tab: &Tab, _: Arc<dyn Host>, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| Sample(tab.kind)).into()
}

struct Gallery {
    dock: Entity<Dock>,
    _changes: Subscription,
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::get(cx);
        let dock = self.dock.clone();
        let open = dock.read(cx).is_open();
        let expanded = dock.read(cx).expanded();
        let width = window.viewport_size().width;
        let share = dock.read(cx).width_share();
        let panel_width = if expanded { width * theme::DOCK_EXPANDED_SHARE } else {
            (width * share).max(theme::RAIL_MIN_WIDTH).min(width - theme::ICON_RAIL_WIDTH)
        };
        let mut shell = div().flex().size_full().bg(t.color.rail).text_color(t.color.text)
            .font_family(t.ui_font.clone()).text_size(t.roles.get(theme::Role::Name).size)
            .on_key_down(cx.listener(|this, e, window, cx| {
                this.dock.update(cx, |dock, cx| dock.shortcut(e, window, cx));
            }))
            .child(div().flex().flex_1().min_w_0().flex_col().overflow_hidden()
                .m(t.space.s2).bg(t.color.conversation).rounded(t.radius.lg)
                .border(theme::stroke::HAIRLINE).border_color(t.color.border)
                .child(div().flex().items_center().justify_between().p(t.space.s1)
                    .child(div().flex_1().min_w_0().truncate().pl(t.space.s2)
                        .font_weight(t.roles.get(theme::Role::Strong).weight).child("Release notes"))
                    .child(ui::icon_button("toggle", ui::Name::PanelRight, "Toggle side panel", t.control.md, cx)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dock.update(cx, |dock, cx| dock.toggle(window, cx));
                        }))))
                .children((!expanded).then(|| div().p(t.space.s5).text_size(t.roles.get(theme::Role::Help).size)
                    .child("Which files changed in this release?"))));
        if open {
            if !expanded { shell = shell.child(aurora_panels::resize_edge(&dock, width, cx)); }
            shell = shell.child(div().w(panel_width).h_full().flex_none().child(dock));
        }
        shell
    }
}

fn main() {
    let light = std::env::args().any(|a| a == "--light");
    let agents = std::env::args().any(|a|a=="--agents");
    let files = std::env::args().any(|a|a=="--files");
    let terminal = std::env::args().any(|a| a == "--terminal");
    let narrow = std::env::args().any(|a| a == "--narrow");
    gpui_kit::application().with_assets(ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx, if light { theme::Appearance::Light } else { theme::Appearance::Dark });
        cx.on_window_closed(|cx, _| { if cx.windows().is_empty() { cx.quit(); } }).detach();
        let size = size(if narrow { theme::WINDOW_MIN_WIDTH } else { theme::WINDOW_WIDTH }, if agents || files {theme::WINDOW_HEIGHT}else{theme::WINDOW_MIN_HEIGHT});
        let options = WindowOptions {
            focus: false,
            window_bounds: Some(WindowBounds::centered(None, size, cx)),
            titlebar: Some(TitlebarOptions { title: Some("Aurora panels — frame example".into()), ..Default::default() }),
            ..Default::default()
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            let registry = Registry::default().with_terminal(Some("D:\\demo\\orbit".into())).with_files(project::ROOT).with(Kind::Review, sample)
                .with(Kind::Canvas, sample).with_agents("release");
            let host=support::host();
            children::register(&host,6);
            project::register(&host,50_000);
            let dock = cx.new(|cx| Dock::new(host.clone(), registry, Surface::Build, cx));
            dock.update(cx, |dock, cx| {
                for k in [Kind::Files, Kind::Review, if files {Kind::Files} else if agents {Kind::Agents} else if terminal {Kind::Terminal} else {Kind::New}] { dock.open(Tab::panel(k), window, cx); }
                if files {
                    dock.files().unwrap().update(cx,|s,cx|{
                        for folder in ["docs","src","scripts"] {s.expand(&format!("{}\\{folder}",project::ROOT),cx);}
                    });
                }
                if agents || files {dock.set_width_share(if narrow {theme::DOCK_EXPANDED_SHARE}else{theme::DOCK_SHARE},cx);}
                if terminal {
                    dock.set_width_share(theme::DOCK_EXPANDED_SHARE, cx);
                    let view=dock.terminal().unwrap();
                    view.update(cx,|t,cx| {
                        t.create("bash","Bash",cx);
                        t.adopt(aurora_panels::terminal::transport::AgentShell{id:77,title:"Orbit preview".into(),shell:"pwsh".into()},cx);
                        t.select_shell(0, cx);
                    });
                }
            });
            if agents {
                let view=dock.read(cx).agents().unwrap();
                view.update(cx,|s,cx|s.toggle("child-0".into(),window,cx));
                let fake=host.clone();
                window.on_next_frame(move |_,_| {
                    for (id,event) in [(0,serde_json::json!({"type":"tool_execution_start","id":"read","name":"file_read","input":{"path":["CHANGELOG.md"]}})),(1,serde_json::json!({"type":"thinking","text":"Check focus navigation"}))] {
                        fake.emit("agent_event",serde_json::json!({"turnId":format!("turn-{id}"),"event":event}));
                    }
                });
            }
            cx.new(|cx| Gallery { _changes: cx.observe(&dock, |_, _, cx| cx.notify()), dock })
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("Could not open the frame: {error:#}");
                let _ = cx.update(|cx| cx.quit());
            }
        }).detach();
    });
}

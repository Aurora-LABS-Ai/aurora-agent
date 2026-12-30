//! Command-line switches.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// The project folder whose chats are shown.
    pub project: Option<String>,
    /// A made-up data folder to run on instead of the person's: the engine's
    /// files in `<folder>/data`, the window's own in `<folder>/window`, and no
    /// request leaves this PC (`tests/overfull.rs` makes one).
    pub data: Option<String>,
    /// Made-up chats, no engine.
    pub sample: bool,
    /// Which model to send with: words matched against name and provider.
    /// Without it a chat keeps its own model and a new one takes Settings'.
    pub model: Option<String>,
    /// List this folder beside the others and start a chat in it (`aurora .`,
    /// Explorer's "Open with Aurora").
    pub open: Option<String>,
    /// Started for `aurora agent`: an open window is not brought forward.
    pub agent: bool,
    /// Open the project's chat with the most messages instead of the newest.
    pub longest: bool,
    /// Open the web panel at start.
    pub web: bool,
    /// Leave the web page showing under an open menu (to see the overlap).
    pub raw_menu: bool,
    /// Print how long start-up steps took.
    pub timing: bool,
    /// Redraw continuously and print frame intervals on exit.
    pub frames: bool,
    /// Open without taking the keyboard (for automated checks).
    pub no_focus: bool,
    /// Draw light for this run; the saved look is not changed.
    pub light: bool,
    /// Open this page at start: `settings`, `plugins` or `providers`.
    pub page: Option<String>,
    /// No taskbar glow and no sound (for automated runs).
    pub quiet: bool,
    /// Start on the home screen (with `--sample`).
    pub home: bool,
    /// Open the command center at start (for pictures).
    pub command_center: bool,
    /// Print the name of every engine command the window's parts send.
    pub log_commands: bool,
    /// Run the long memory check on made-up data, then quit.
    pub memory_check: bool,
    /// Open and close the web panel this many times on made-up data, then quit.
    pub web_cycles: Option<u32>,
    /// Photograph this design as `canvas_screenshot` does, then quit: no window.
    pub canvas_picture: Option<String>,
    /// How wide to draw it; 900 when not said.
    pub canvas_width: Option<u32>,
}

impl Options {
    /// Point the engine and the window at `--data`. Before anything reads a
    /// folder.
    pub fn use_data_folder(&self) {
        let Some(folder) = &self.data else {
            return;
        };
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.into());
        std::env::set_var("AURORA_DATA_ROOT", folder.join("data"));
        // Its own name too, so this run is never taken for the person's Aurora
        // (`cli_delegate/presence.rs`).
        let name: String = folder.to_string_lossy().chars().filter(char::is_ascii_alphanumeric).collect();
        std::env::set_var("AURORA_PRESENCE_KEY", format!("aurora-made-up-{}", name.to_lowercase()));
        std::env::set_var(crate::look::FOLDER_OVERRIDE, folder.join("window"));
        for proxy in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            std::env::set_var(proxy, "http://127.0.0.1:9");
        }
        std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    }

    pub fn from_args(mut args: impl Iterator<Item = String>) -> Self {
        let mut options = Self::default();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--project" => options.project = args.next(),
                "--open" => options.open = args.next(),
                // What `aurora agent` starts the window with; this window is
                // the agent window.
                "--agent" => options.agent = true,
                "--data" => options.data = args.next(),
                "--model" => options.model = args.next(),
                "--sample" => options.sample = true,
                "--longest" => options.longest = true,
                "--web" => options.web = true,
                "--raw-menu" => options.raw_menu = true,
                "--timing" => options.timing = true,
                "--frames" => options.frames = true,
                "--no-focus" => options.no_focus = true,
                "--light" => options.light = true,
                "--page" => options.page = args.next(),
                "--quiet" => options.quiet = true,
                "--home" => options.home = true,
                "--command-center" => options.command_center = true,
                "--log-commands" => options.log_commands = true,
                "--canvas-picture" => options.canvas_picture = args.next(),
                "--canvas-width" => options.canvas_width = args.next().and_then(|n| n.parse().ok()),
                "--web-cycles" => {
                    options.web_cycles = args.next().and_then(|n| n.parse().ok());
                    options.sample = true;
                }
                "--memory-check" => {
                    options.memory_check = true;
                    options.sample = true;
                }
                other => eprintln!("aurora-window: unknown switch {other}"),
            }
        }
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Options {
        Options::from_args(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn sample_is_off_unless_asked_for() {
        assert!(!parse(&[]).sample);
        assert!(parse(&["--sample"]).sample);
    }

    /// What `aurora .`, `agw` and Explorer's menu start the window with.
    #[test]
    fn open_takes_the_folder_and_agent_is_accepted() {
        assert_eq!(parse(&["--agent", "--open", r"E:\a b"]).open.as_deref(), Some(r"E:\a b"));
    }

    #[test]
    fn project_and_model_take_the_next_word() {
        let options = parse(&["--project", r"E:\a b", "--model", "flash verda", "--web"]);
        assert_eq!(options.project.as_deref(), Some(r"E:\a b"));
        assert_eq!(options.model.as_deref(), Some("flash verda"));
        assert!(options.web);
    }
}

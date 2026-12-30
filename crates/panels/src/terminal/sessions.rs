use super::*;
use aurora_ui as ui;
use transport::{AgentShell, Output};

impl Terminal {
    pub fn suspend(&mut self) {
        self.visible = false;
        self.subscriptions.clear();
        self.drag = None;
        for shell in &mut self.shells {
            // Retain only the id for reattachment. The engine provides a replay.
            if shell.exit.is_none() {
                shell.stream = None;
                shell.printed = false;
            }
        }
    }
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            return;
        }
        self.visible = true;
        self.reload(cx);
        if self.next == 0 {
            self.create("pwsh", "PowerShell", cx);
        } else {
            for idx in 0..self.shells.len() {
                if self.shells[idx].exit.is_none() && self.shells[idx].id.is_some() {
                    self.connect(idx, cx);
                }
            }
        }
        let opened = self.pty.agents();
        self.subscriptions.push(cx.spawn(async move |this, cx| {
            while let Ok(event) = opened.recv().await {
                if this
                    .update(cx, |t, cx| match serde_json::from_value(event) {
                        Ok(shell) => t.adopt(shell, cx),
                        Err(err) => {
                            t.profile_error = Some(err.to_string());
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        let exited = self.pty.exits();
        self.subscriptions.push(cx.spawn(async move |this, cx| {
            while let Ok(event) = exited.recv().await {
                if this
                    .update(cx, |t, cx| {
                        if let (Some(id), Some(code)) =
                            (event["id"].as_u64(), event["exitCode"].as_u64())
                        {
                            if let Some(s) = t.shells.iter_mut().find(|s| s.id == Some(id as u32)) {
                                s.exit = Some(code as u32);
                                cx.notify();
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        let pty = self.pty.clone();
        self.subscriptions.retain(|task| !task.is_ready());
        self.subscriptions.push(cx.spawn(async move |this, cx| {
            let profiles = pty.profiles().await;
            let _ = this.update(cx, |t, cx| {
                t.loading = false;
                match profiles {
                    Ok(p) => {
                        t.profiles = p;
                        t.profile_error = None;
                    }
                    Err(e) => t.profile_error = Some(e),
                }
                cx.notify();
            });
        }));
    }
    pub fn adopt(&mut self, a: AgentShell, cx: &mut Context<Self>) {
        if let Some(i) = self.shells.iter().position(|s| s.id == Some(a.id)) {
            self.activate(i, cx);
            return;
        }
        self.add(
            Spec {
                profile: a.shell,
                title: a.title,
                cwd: None,
                agent: true,
            },
            Some(a.id),
            cx,
        );
    }
    pub fn create(&mut self, profile: &str, title: &str, cx: &mut Context<Self>) {
        self.add(
            Spec {
                profile: profile.into(),
                title: title.into(),
                cwd: self.cwd.clone(),
                agent: false,
            },
            None,
            cx,
        );
    }
    pub(super) fn add(&mut self, spec: Spec, id: Option<u32>, cx: &mut Context<Self>) {
        self.next += 1;
        let key = self.next;
        self.shells.push(Shell {
            key,
            spec: spec.clone(),
            id,
            stream: None,
            exit: None,
            exe: String::new(),
            error: None,
            printed: false,
            checking: false,
            before_open: String::new(),
        });
        self.activate(self.shells.len() - 1, cx);
        // A hidden panel reads nothing; `resume` attaches and the engine replays.
        if id.is_some() {
            if self.visible {
                self.connect(self.active, cx);
            }
            return;
        }
        let pty = self.pty.clone();
        let size = self.dims;
        // This one finite operation must finish after a close to release a late PTY.
        cx.spawn(async move |this, cx| {
            match pty
                .open(&spec.profile, &spec.title, spec.cwd.as_deref(), size)
                .await
            {
                Ok(result) => {
                    let kept = this
                        .update(cx, |t, cx| {
                            let Some(i) = t.shells.iter().position(|s| s.key == key) else {
                                return false;
                            };
                            t.shells[i].id = Some(result.id);
                            t.shells[i].exe = result.exe;
                            if t.visible {
                                t.connect(i, cx);
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !kept {
                        if let Err(e) = pty.kill(result.id).await {
                            eprintln!("Late terminal could not stop: {e}");
                        }
                    }
                }
                Err(e) => {
                    let _ = this.update(cx, |t, cx| {
                        if let Some(s) = t.find(key) {
                            s.error = Some(format!("This terminal could not start: {e}"));
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }
    pub(super) fn activate(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.shells.len() {
            return;
        }
        self.drag = None;
        self.active = idx;
        self.strip.scroll_to_item(idx);
        let size = self.dims;
        if let Some(grid) = self.grid() {
            let mut s = grid.lock();
            if s.size() != size {
                s.resize(size.0, size.1);
                self.shells[idx].send(Request::Resize(size));
            }
        }
        cx.notify();
    }
    pub(super) fn connect(&mut self, idx: usize, cx: &mut Context<Self>) {
        let shell = &mut self.shells[idx];
        let Some(id) = shell.id else {
            return;
        };
        let key = shell.key;
        let size = self.dims;
        let grid = Arc::new(Mutex::new(Screen::new(size.0, size.1)));
        let worker = grid.clone();
        let pty = self.pty.clone();
        let writer = pty.clone();
        let (input, out) = async_channel::bounded(128);
        let (redraw, dirty) = async_channel::bounded(1);
        let reader = cx.background_spawn(async move {
            let rx = pty.attach(id).await?;
            pty.resize(id, size).await?;
            while let Ok(value) = rx.recv().await {
                let output: Output = serde_json::from_value(value).map_err(|e| e.to_string())?;
                match output {
                    Output::Data { data } => {
                        // Bound the time for which paint/selection can be excluded, even
                        // on the engine's large initial replay. One pending repaint only.
                        for bytes in data.as_bytes().chunks(8192) {
                            if redraw.is_closed() {
                                return Ok(0);
                            }
                            let answer = worker.lock().feed(bytes);
                            if !answer.is_empty() {
                                pty.write(id, answer).await?;
                            }
                            let _ = redraw.try_send(());
                        }
                    }
                    Output::Exit { code } => return Ok(code),
                }
            }
            Err::<u32, String>("Terminal output disconnected.".into())
        });
        let read = cx.spawn(async move |this, cx| {
            let result = reader.await;
            let _ = this.update(cx, |t, cx| {
                if let Some(s) = t.find(key) {
                    match result {
                        Ok(code) => s.exit = Some(code),
                        Err(e) => s.error = Some(e),
                    }
                    cx.notify();
                }
            });
        });
        let paint = cx.spawn(async move |this, cx| {
            while dirty.recv().await.is_ok() {
                if this
                    .update(cx, |t, cx| {
                        if let Some(s) = t.find(key) {
                            // The console sends cursor and clearing codes well before
                            // the prompt; only something to read counts.
                            s.printed = s.printed
                                || s.stream.as_ref().is_some_and(|stream| {
                                    !stream.grid.lock().vt().contents().trim().is_empty()
                                });
                        }
                        if t.current().is_some_and(|s| s.key == key) {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                // Yield even when the producer always has another packet ready.
                cx.background_executor()
                    .timer(aurora_theme::motion::SWEEP_DELAY)
                    .await;
            }
        });
        let write = cx.spawn(async move |this, cx| {
            while let Ok(request) = out.recv().await {
                let result = match request {
                    Request::Write(text) => writer.write(id, text).await,
                    Request::Resize(size) => writer.resize(id, size).await,
                };
                if let Err(e) = result {
                    let _ = this.update(cx, |t, cx| {
                        if let Some(s) = t.find(key) {
                            s.error = Some(e);
                            cx.notify();
                        }
                    });
                }
            }
        });
        shell.stream = Some(Stream {
            grid,
            input,
            _tasks: vec![read, paint, write],
        });
        if !shell.before_open.is_empty() {
            let early = std::mem::take(&mut shell.before_open);
            shell.send(Request::Write(early));
        }
    }

    pub fn request_close(&mut self, key: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.find(key) else {
            return;
        };
        if s.checking {
            return;
        }
        if s.exit.is_some() || s.id.is_none() {
            self.remove(key, cx);
            return;
        }
        let id = s.id.unwrap();
        let title = s.spec.title.clone();
        s.checking = true;
        let pty = self.pty.clone();
        cx.spawn_in(window,async move |this,cx| {
            let running=pty.running(id).await;
            let _=this.update_in(cx,|t,window,cx| {
                let Some(shell)=t.find(key) else{return;};
                shell.checking=false;
                let message=match running {
                    Ok(v) if v.is_empty()=>{t.stop(key,id,cx);return;}
                    Ok(v)=>format!("Closing {title} will also stop {}.",v.join(", ")),
                    Err(e)=>format!("Could not check what is running: {e}. Closing {title} stops its processes."),
                };
                let weak=cx.weak_entity();
                ui::confirm(window,cx,ui::Confirm{title:"Stop what this terminal is running?".into(),message:message.into(),action:"Close and stop".into(),destructive:true},move |_,cx|{let _=weak.update(cx,|t,cx|t.stop(key,id,cx));});
            });
        }).detach();
    }
    fn stop(&mut self, key: usize, id: u32, cx: &mut Context<Self>) {
        let Some(s) = self.find(key) else {
            return;
        };
        s.checking = true;
        let pty = self.pty.clone();
        cx.spawn(async move |this, cx| {
            let result = pty.kill(id).await;
            let _ = this.update(cx, |t, cx| match result {
                Ok(()) => t.remove(key, cx),
                Err(e) => {
                    if let Some(s) = t.find(key) {
                        s.checking = false;
                        s.error = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    pub(super) fn remove(&mut self, key: usize, cx: &mut Context<Self>) {
        let Some(idx) = self.shells.iter().position(|s| s.key == key) else {
            return;
        };
        self.shells.remove(idx);
        if idx < self.active || self.active >= self.shells.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.activate(self.active, cx);
        cx.notify();
    }
}

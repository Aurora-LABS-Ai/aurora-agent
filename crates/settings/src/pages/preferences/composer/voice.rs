//! Voice input and read aloud.

use super::*;

impl Composer {
    pub(super) fn voice_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let on = s.flag(&SPEECH_ON, false);
        let speaking_live = s.text(&SPEECH_MODE) == "live";
        let engine = engine(s);
        let keep = s.flag(&live("keepLoaded"), true);
        let backend = s.text(&live("backend"));
        let device = if speaking_live {
            live_device(&backend).to_string()
        } else {
            or(&s.text(&DEVICE), "auto").to_string()
        };
        let problem = |loc: Loc| s.failure(&[loc]);
        let p_on = problem(SPEECH_ON);
        let p_mode = problem(SPEECH_MODE);
        let p_engine = problem(live("engine"));
        let p_runtime = problem(RUNTIME);
        let p_phonon = problem(live("phononModelPath"));
        let p_keep = problem(live("keepLoaded"));
        let p_qlang = problem(live("quantumLanguage"));
        let p_qfolder = problem(live("quantumFolder"));
        let p_program = problem(live("runtimePath"));
        let p_model = problem(live("modelPath"));
        let p_cuda = problem(live("libraryPath"));
        let p_hold = problem(live("holdBack"));
        let p_chunk = problem(live("chunkMs"));
        let p_idle = problem(live("idleSeconds"));
        let p_batch = problem(BATCH_MODEL);
        let p_family = problem(FAMILY);
        let p_threads = problem(THREADS);
        let p_device = s.failure(&[live("backend"), DEVICE]);
        let p_language = problem(LANGUAGE);

        let mut block = Block::new("Voice input")
            .tab(TAB)
            .description("Runs on this PC. Nothing is uploaded.")
            .row(
                setting("Enable voice input")
                    .words("speech microphone dictation")
                    .control(controls::toggle(store, "speech-on", "Enable voice input", SPEECH_ON, on, false))
                    .problem(p_on),
                cx,
            );
        if !on {
            return block;
        }

        block = block.row(
            setting("Transcribe")
                .hint(if speaking_live {
                    "Words appear while you talk."
                } else {
                    "Words appear after you stop."
                })
                .control(controls::choice(
                    store,
                    "speech-mode",
                    "When words appear",
                    &[("batch", "On stop"), ("live", "As I speak")],
                    if speaking_live { "live" } else { "batch" },
                    false,
                    |v| vec![(SPEECH_MODE, json!(v))],
                ))
                .problem(p_mode),
            cx,
        );

        let select = |at: usize| ui::select(&self.selects[at].state);
        if speaking_live {
            block = block.row(
                setting("Model")
                    .hint(match engine {
                        "phonon" => "English only.",
                        "quantum" => "Needs no graphics card.",
                        _ => "Many languages. The last words appear when you stop.",
                    })
                    .words("Phonon-2 Quantum Speech Confucius4-R2T2")
                    .control(select(S_ENGINE))
                    .problem(p_engine),
                cx,
            );
        }

        if speaking_live && engine == "phonon" {
            block = block
                .row(
                    setting("Runtime folder")
                        .hint("Contains crispasr.exe.")
                        .words("CrispASR")
                        .control(self.path(store, F_RUNTIME, "browse-runtime", Pick::Folder, "Select CrispASR runtime folder", RUNTIME, false, cx))
                        .problem(p_runtime)
                        .stacked(),
                    cx,
                )
                .row(
                    setting("Model file (.gguf)")
                        .hint("Phonon-2. The q8_0 file is as good as f16.")
                        .control(self.path(store, F_PHONON, "browse-phonon", Pick::File, "Select the Phonon-2 model", live("phononModelPath"), false, cx))
                        .problem(p_phonon)
                        .stacked(),
                    cx,
                )
                .row(
                    setting("Keep model loaded")
                        .hint(if keep {
                            "Starts at once, but stays in video memory."
                        } else {
                            "Each start takes about a second."
                        })
                        .control(controls::toggle(store, "speech-keep", "Keep the live dictation model loaded", live("keepLoaded"), keep, false))
                        .problem(p_keep),
                    cx,
                );
        } else if speaking_live && engine == "quantum" {
            block = block
                .row(
                    setting("Language")
                        .control(select(S_QUANTUM_LANGUAGE))
                        .problem(p_qlang),
                    cx,
                )
                .row(
                    setting("Language files folder")
                        .hint("Contains your .tzf files, with their original names.")
                        .control(self.path(store, F_QUANTUM, "browse-quantum", Pick::Folder, "Select the folder with your language files", live("quantumFolder"), false, cx))
                        .problem(p_qfolder)
                        .stacked(),
                    cx,
                )
                .row(
                    setting("Keep model loaded")
                        .hint(if keep {
                            "Starts at once, but stays in memory."
                        } else {
                            "Loads again each time you start."
                        })
                        .control(controls::toggle(store, "speech-keep", "Keep the live dictation model loaded", live("keepLoaded"), keep, false))
                        .problem(p_keep),
                    cx,
                );
        } else if speaking_live {
            let count = |at: usize| {
                ui::number(&self.numbers[at].state).width(aurora_theme::MENU_WIDTH * 0.5)
            };
            block = block
                .row(
                    setting("Program")
                        .hint("audiocpp_cli, built on 2026-09-19 or later.")
                        .words("audio.cpp")
                        .control(self.path(store, F_PROGRAM, "browse-program", Pick::File, "Select audiocpp_cli", live("runtimePath"), false, cx))
                        .problem(p_program)
                        .stacked(),
                    cx,
                )
                .row(
                    setting("Model file (.gguf)")
                        .hint("Confucius4-R2T2, Q8_0 or better.")
                        .control(self.path(store, F_LIVE_MODEL, "browse-live-model", Pick::File, "Select the Confucius4-R2T2 model", live("modelPath"), false, cx))
                        .problem(p_model)
                        .stacked(),
                    cx,
                )
                .row(
                    setting("CUDA folder")
                        .hint("Only for GPU: the CUDA 13 toolkit's bin\\x64 folder.")
                        .control(self.path(store, F_CUDA, "browse-cuda", Pick::Folder, "Select the CUDA runtime folder", live("libraryPath"), false, cx))
                        .problem(p_cuda)
                        .stacked(),
                    cx,
                )
                .row(
                    setting("Hold back")
                        .hint("Fewer words held back: sooner, but more mistakes.")
                        .control(count(N_HOLD))
                        .problem(p_hold),
                    cx,
                )
                .row(
                    setting("Chunk size")
                        .hint("In milliseconds. Lower is faster, with more mistakes.")
                        .control(count(N_CHUNK))
                        .problem(p_chunk),
                    cx,
                )
                .row(
                    setting("Release after")
                        .hint("Minutes. It holds 2.3 GB of video memory; 0 keeps it.")
                        .control(count(N_IDLE))
                        .problem(p_idle),
                    cx,
                );
        } else {
            block = block
                .row(
                    setting("Model file (.gguf)")
                        .control(self.path(store, F_BATCH_MODEL, "browse-batch", Pick::File, "Select GGUF speech model", BATCH_MODEL, false, cx))
                        .problem(p_batch)
                        .stacked(),
                    cx,
                )
                .row(
                    setting("Runtime folder")
                        .hint("Contains crispasr.exe.")
                        .words("CrispASR")
                        .control(self.path(store, F_RUNTIME, "browse-runtime", Pick::Folder, "Select CrispASR runtime folder", RUNTIME, false, cx))
                        .problem(p_runtime)
                        .stacked(),
                    cx,
                )
                .row(
                    setting("Model family")
                        .hint("Must match the model file. Auto works it out.")
                        .control(select(S_FAMILY))
                        .problem(p_family),
                    cx,
                )
                .row(
                    setting("CPU threads")
                        .control(ui::number(&self.numbers[N_THREADS].state).width(aurora_theme::MENU_WIDTH * 0.5))
                        .problem(p_threads),
                    cx,
                );
        }

        if !(speaking_live && engine == "quantum") {
            let hint = if speaking_live && engine == "phonon" {
                "On CPU it may fall behind your voice."
            } else if speaking_live {
                "On CPU it falls behind your voice."
            } else {
                "GPU is faster, if your program supports it."
            };
            block = block.row(
                setting("Device")
                    .words("GPU CPU")
                    .hint(hint)
                    .control(controls::choice(
                        store,
                        "speech-device",
                        "Speech device",
                        &[("auto", "Auto"), ("gpu", "GPU"), ("cpu", "CPU")],
                        &device,
                        false,
                        move |v| {
                            if speaking_live {
                                let backend = if v == "gpu" { "cuda" } else { v };
                                vec![(live("backend"), json!(backend))]
                            } else {
                                vec![(DEVICE, json!(v))]
                            }
                        },
                    ))
                    .problem(p_device),
                cx,
            );
        }
        if !speaking_live || engine == "r2t2" {
            block = block.row(
                setting("Language")
                    .hint("Auto works it out for each phrase.")
                    .control(select(S_LANGUAGE))
                    .problem(p_language),
                cx,
            );
        }
        let question = check::question(store.read(cx), check::About::Speech);
        let status = check::row(&self.speech_check, &question, check::About::Speech, cx);
        block.row(status, cx)
    }

    pub(super) fn read_aloud_block(&self, store: &Entity<Store>, cx: &mut Context<Preferences>) -> Block {
        let s = store.read(cx);
        let locked = s.prefs_locked();
        let on = s.flag(&READ_ON, false);
        let speed = s.number(&SPEED, 1.0);
        let pace = if speed < 1.0 {
            "slower"
        } else if speed > 1.0 {
            "faster"
        } else {
            "normal"
        };
        let p_on = s.failure(&[READ_ON]);
        let p_runtime = s.failure(&[RUNTIME]);
        let p_voice = s.failure(&[VOICE_FOLDER]);
        let p_speed = s.failure(&[SPEED]);
        let p_chosen = s.failure(&[VOICE]);

        let mut block = Block::new("Read aloud")
            .tab(TAB)
            .description("Runs on this PC. Code and tables are skipped.")
            .row(
                setting("Read replies aloud")
                    .words("text to speech kokoro voice")
                    .hint("Only the chat you have open.")
                    .control(controls::toggle(store, "read-on", "Read replies aloud", READ_ON, on, locked.is_some()))
                    .locked(locked)
                    .problem(p_on),
                cx,
            );
        if !on || locked.is_some() {
            return block;
        }
        block = block
            .row(
                setting("CrispASR folder")
                    .hint("Contains crispasr.exe. Voice input uses it too.")
                    .control(self.path(store, F_READ_RUNTIME, "browse-read-runtime", Pick::Folder, "Select the CrispASR folder", RUNTIME, false, cx))
                    .problem(p_runtime)
                    .stacked(),
                cx,
            )
            .row(
                setting("Kokoro folder")
                    .hint("Contains the .gguf model and a folder named voices.")
                    .control(self.path(store, F_VOICE_FOLDER, "browse-voice", Pick::Folder, "Select the Kokoro folder", VOICE_FOLDER, false, cx))
                    .problem(p_voice)
                    .stacked(),
                cx,
            )
            .row(
                setting("Speed")
                    .words("reading slower faster")
                    .control(controls::choice(
                        store,
                        "read-speed",
                        "Reading speed",
                        &[("slower", "Slower"), ("normal", "Normal"), ("faster", "Faster")],
                        pace,
                        false,
                        |v| {
                            let speed = match v {
                                "slower" => 0.88,
                                "faster" => 1.15,
                                _ => 1.0,
                            };
                            vec![(SPEED, json!(speed))]
                        },
                    ))
                    .problem(p_speed),
                cx,
            );
        let question = check::question(store.read(cx), check::About::Voice);
        // The voices are known only once the folder has been checked.
        let ready = matches!(self.voice_check.answer(&question), Some(Ok(a)) if a.ready);
        if ready {
            let page = cx.entity();
            let bound = store.clone();
            let hear = ui::button("hear", self.hear.label(), ui::ButtonKind::Secondary, cx)
                .loading(self.hear.making())
                .on_click(move |_, _, cx| page.update(cx, |this, cx| this.hear_or_stop(&bound, cx)));
            let gap = aurora_theme::get(cx).space.s2;
            block = block.row(
                setting("Voice")
                    .words("reading voice speaker hear sample stop")
                    .control(
                        div()
                            .flex()
                            .items_center()
                            .gap(gap)
                            .child(ui::select(&self.voice.state).width(aurora_theme::MENU_WIDTH))
                            .child(hear),
                    )
                    .problem(p_chosen.or_else(|| self.hear.problem.clone())),
                cx,
            );
        }
        let status = check::row(&self.voice_check, &question, check::About::Voice, cx);
        block.row(status, cx)
    }
}

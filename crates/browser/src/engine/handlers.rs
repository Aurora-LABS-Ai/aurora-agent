//! Chromium's callbacks for one page, each turned into a [`PageEvent`].
use super::asks::{Commands, PageDialogs, Permissions, Requests};
use super::events::{Cursor, Menu, PageEvent};
use super::shared::Shared;
use cef::*;
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn text(value: Option<&CefString>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

wrap_render_handler! {
    pub(super) struct Painter {
        shared: Arc<Shared>,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            let Some(rect) = rect else { return; };
            let (width, height, _) = *self.shared.size.lock().unwrap();
            *rect = Rect { x: 0, y: 0, width: width.max(1), height: height.max(1) };
        }

        fn screen_info(
            &self,
            _browser: Option<&mut Browser>,
            info: Option<&mut ScreenInfo>,
        ) -> ::std::os::raw::c_int {
            let Some(info) = info else { return 0; };
            let scale = self.shared.scale();
            let (width, height, _) = *self.shared.size.lock().unwrap();
            let view = Rect { x: 0, y: 0, width: width.max(1), height: height.max(1) };
            info.device_scale_factor = scale;
            info.depth = 32;
            info.depth_per_component = 8;
            info.rect = view.clone();
            info.available_rect = view;
            1
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty: Option<&[Rect]>,
            buffer: *const u8,
            width: ::std::os::raw::c_int,
            height: ::std::os::raw::c_int,
        ) {
            // Lists a page draws itself (a <select>) arrive as POPUP; see `popup`.
            if buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            let length = width as usize * height as usize * 4;
            // Valid for the length of this call only, so it is copied.
            let bytes = unsafe { std::slice::from_raw_parts(buffer, length) };
            if type_ == PaintElementType::POPUP {
                self.shared.popup_painted(bytes, width as u32, height as u32);
            } else {
                self.shared.view_painted(bytes, width as u32, height as u32);
            }
        }

        fn on_popup_show(&self, browser: Option<&mut Browser>, show: ::std::os::raw::c_int) {
            self.shared.popup_shown(show != 0);
            if let Some(host) = browser.and_then(|b| b.host()) {
                host.invalidate(PaintElementType::VIEW);
            }
        }

        fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
            if let Some(rect) = rect {
                self.shared.popup_placed(rect.x, rect.y);
            }
        }

        fn start_dragging(
            &self,
            _browser: Option<&mut Browser>,
            drag_data: Option<&mut DragData>,
            allowed_ops: DragOperationsMask,
            x: ::std::os::raw::c_int,
            y: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let Some(data) = drag_data.map(|d| Clone::clone(d)) else { return 0; };
            *self.shared.drag.lock().unwrap() = Some((data, allowed_ops, x, y));
            self.shared.dragging.store(true, Ordering::Release);
            1
        }

        fn on_ime_composition_range_changed(
            &self,
            _browser: Option<&mut Browser>,
            _selected: Option<&Range>,
            bounds: Option<&[Rect]>,
        ) {
            if let Some(last) = bounds.and_then(<[Rect]>::last) {
                self.shared.send(PageEvent::Caret { x: last.x + last.width, y: last.y, height: last.height });
            }
        }
    }
}

wrap_display_handler! {
    pub(super) struct Display {
        shared: Arc<Shared>,
    }

    impl DisplayHandler {
        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.is_some_and(|f| f.is_main() == 1) {
                *self.shared.url.lock().unwrap() = text(url);
                self.shared.send(PageEvent::Address(text(url)));
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            self.shared.send(PageEvent::Title(text(title)));
        }

        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: sys::HCURSOR,
            type_: CursorType,
            _custom: Option<&CursorInfo>,
        ) -> ::std::os::raw::c_int {
            let cursor = match type_ {
                t if t == CursorType::HAND => Cursor::Hand,
                t if t == CursorType::IBEAM || t == CursorType::VERTICALTEXT => Cursor::Text,
                t if t == CursorType::CROSS || t == CursorType::CELL => Cursor::Crosshair,
                t if t == CursorType::GRAB => Cursor::Grab,
                t if t == CursorType::GRABBING => Cursor::Grabbing,
                t if t == CursorType::NOTALLOWED || t == CursorType::NODROP => Cursor::NotAllowed,
                t if t == CursorType::EASTWESTRESIZE || t == CursorType::COLUMNRESIZE => Cursor::ResizeSides,
                t if t == CursorType::NORTHSOUTHRESIZE || t == CursorType::ROWRESIZE => Cursor::ResizeUpDown,
                t if t == CursorType::NORTHWESTSOUTHEASTRESIZE => Cursor::ResizeCorner,
                t if t == CursorType::NORTHEASTSOUTHWESTRESIZE => Cursor::ResizeOtherCorner,
                _ => Cursor::Arrow,
            };
            self.shared.send(PageEvent::Cursor(cursor));
            1
        }

        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            _level: LogSeverity,
            message: Option<&CefString>,
            _source: Option<&CefString>,
            _line: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            // What the replacements say (see `NO_DIALOGS` and `NO_ASKS`).
            let said = text(message);
            if let Some((_, told)) = super::REFUSALS.iter().find(|(line, _)| said == *line) {
                self.shared.tell((*told).into());
                return 1;
            }
            self.shared.log(text(message));
            0
        }
    }
}

wrap_load_handler! {
    pub(super) struct Loads {
        shared: Arc<Shared>,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: ::std::os::raw::c_int,
            can_go_back: ::std::os::raw::c_int,
            can_go_forward: ::std::os::raw::c_int,
        ) {
            self.shared.send(PageEvent::Loading {
                loading: is_loading != 0,
                back: can_go_back != 0,
                forward: can_go_forward != 0,
            });
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            // Aborted: the person or a redirect replaced the load.
            if error_code == Errorcode::ABORTED || !frame.is_some_and(|f| f.is_main() == 1) {
                return;
            }
            self.shared.send(PageEvent::LoadError { url: text(failed_url), reason: text(error_text) });
        }
    }
}

wrap_context_menu_handler! {
    pub(super) struct Menus {
        shared: Arc<Shared>,
    }

    impl ContextMenuHandler {
        fn run_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            _model: Option<&mut MenuModel>,
            callback: Option<&mut RunContextMenuCallback>,
        ) -> ::std::os::raw::c_int {
            // Chromium's own menu is never shown; the window draws Aurora's.
            if let Some(callback) = callback {
                callback.cancel();
            }
            if let Some(params) = params {
                self.shared.send(PageEvent::ContextMenu(Menu {
                    x: params.xcoord(),
                    y: params.ycoord(),
                    link: CefString::from(&params.link_url()).to_string(),
                    selection: CefString::from(&params.selection_text()).to_string(),
                    editable: params.is_editable() != 0,
                }));
            }
            1
        }
    }
}

wrap_dialog_handler! {
    pub(super) struct Dialogs {
        shared: Arc<Shared>,
    }

    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            mode: FileDialogMode,
            _title: Option<&CefString>,
            _default_path: Option<&CefString>,
            _filters: Option<&mut CefStringList>,
            _extensions: Option<&mut CefStringList>,
            _descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0; };
            // Nobody is at this page to choose: say so instead of waiting.
            if !self.shared.attended.load(Ordering::Relaxed) {
                self.shared.tell("The page asked for a file to be chosen. Use browser_files with `upload`.".into());
                callback.cancel();
                return 1;
            }
            let id = self.shared.keep_file_dialog(callback.clone());
            self.shared.send(PageEvent::FileDialog {
                id,
                many: mode == FileDialogMode::OPEN_MULTIPLE,
                folder: mode == FileDialogMode::OPEN_FOLDER,
            });
            1
        }
    }
}

wrap_download_handler! {
    pub(super) struct Downloads {
        shared: Arc<Shared>,
    }

    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _method: Option<&CefString>,
        ) -> ::std::os::raw::c_int {
            1
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            item: Option<&mut DownloadItem>,
            suggested: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0; };
            if let Some(path) = self.shared.save_next.lock().unwrap().take() {
                callback.cont(Some(&CefString::from(path.to_string_lossy().as_ref())), 0);
                return 1;
            }
            let url = item.map(|i| CefString::from(&i.url()).to_string()).unwrap_or_default();
            // Not continuing is how CEF refuses: nothing is written.
            if !self.shared.attended.load(Ordering::Relaxed) {
                self.shared.tell(format!("The page tried to download \"{}\": not saved. Use browser_files with `download`.", text(suggested)));
                return 1;
            }
            let id = self.shared.keep_download(callback.clone());
            // Held until the person answers: nothing is written before that.
            self.shared.send(PageEvent::Download { id, name: text(suggested), url });
            1
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            item: Option<&mut DownloadItem>,
            _callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = item else { return; };
            let done = item.is_complete() != 0;
            if done || item.is_canceled() != 0 || item.is_interrupted() != 0 {
                let path = CefString::from(&item.full_path()).to_string();
                if !path.is_empty() {
                    self.shared.saved.lock().unwrap().push((path.clone().into(), done));
                    self.shared.send(PageEvent::Downloaded { path: path.into(), complete: done });
                }
            }
        }
    }
}

wrap_focus_handler! {
    pub(super) struct Focus {
        shared: Arc<Shared>,
    }

    impl FocusHandler {
        fn on_take_focus(&self, _browser: Option<&mut Browser>, next: ::std::os::raw::c_int) {
            self.shared.send(PageEvent::LeaveFocus { forward: next != 0 });
        }
    }
}

wrap_dev_tools_message_observer! {
    pub(super) struct Observer {
        shared: Arc<Shared>,
    }

    impl DevToolsMessageObserver {
        // Frames from other sites speak with a session of their own, which the
        // two parsed callbacks below know nothing of.
        fn on_dev_tools_message(
            &self,
            browser: Option<&mut Browser>,
            message: Option<&[u8]>,
        ) -> ::std::os::raw::c_int {
            let Some(message) = message else { return 0; };
            let host = browser.and_then(|b| b.host());
            i32::from(self.shared.frame_message(host, message))
        }

        fn on_dev_tools_event(
            &self,
            _browser: Option<&mut Browser>,
            method: Option<&CefString>,
            params: Option<&[u8]>,
        ) {
            let method = text(method);
            if method == "Runtime.bindingCalled" {
                if let Some(params) = params.and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok()) {
                    super::inspect::heard(&self.shared, &params);
                }
                return;
            }
            if !method.starts_with("Network.") {
                return;
            }
            if let Some(params) = params.and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok()) {
                self.shared.traffic.lock().unwrap().apply(&method, &params);
            }
        }

        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            message_id: ::std::os::raw::c_int,
            success: ::std::os::raw::c_int,
            result: Option<&[u8]>,
        ) {
            let value = result
                .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
                .unwrap_or(Value::Null);
            self.shared.answer(message_id, if success == 1 { Ok(value) } else { Err(value.to_string()) });
        }
    }
}

wrap_life_span_handler! {
    pub(super) struct Life {
        shared: Arc<Shared>,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return; };
            // First: an answer below may already send the page somewhere.
            *self.shared.browser.lock().unwrap() = Some(browser.clone());
            if let Some(host) = browser.host() {
                if let Some(context) = host.request_context() {
                    super::quiet_preferences(&context);
                }
                let mut observer = Observer::new(self.shared.clone());
                let watch = host.add_dev_tools_message_observer(Some(&mut observer));
                *self.shared.watch.lock().unwrap() = watch;
                let mut last = None;
                for (method, params) in std::mem::take(&mut *self.shared.first_calls.lock().unwrap()) {
                    last = Some(self.shared.send_call(&host, &method, &params, None));
                }
                let id = last.unwrap_or(0);
                self.shared.setup_id.store(id, Ordering::Release);
                // Chromium answers some calls while they are being sent. Missing
                // that left a page unready for good: a canvas waited 4 s for it.
                if self.shared.answered.load(Ordering::Acquire) >= id {
                    self.shared.set_up();
                }
            }
        }

        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut cef::Frame>,
            _popup_id: ::std::os::raw::c_int,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            user_gesture: ::std::os::raw::c_int,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            // From a sealed page only a click opens anything, never its script alone.
            if user_gesture == 0 && self.shared.sealed.load(Ordering::Acquire) {
                return 1;
            }
            // No window of Chromium's own, ever: the window decides.
            let mut popups = self.shared.popups.lock().unwrap();
            if popups.len() < 20 {
                popups.push(text(target_url));
            }
            drop(popups);
            self.shared.send(PageEvent::NewWindow(text(target_url)));
            1
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            *self.shared.watch.lock().unwrap() = None;
            *self.shared.browser.lock().unwrap() = None;
        }
    }
}

wrap_client! {
    pub(super) struct PageClient {
        painter: RenderHandler,
        life: LifeSpanHandler,
        display: DisplayHandler,
        loads: LoadHandler,
        menus: ContextMenuHandler,
        dialogs: DialogHandler,
        downloads: DownloadHandler,
        focus: FocusHandler,
        page_dialogs: JsdialogHandler,
        commands: CommandHandler,
        permissions: PermissionHandler,
        requests: RequestHandler,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.painter.clone())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.loads.clone())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(self.menus.clone())
        }

        fn dialog_handler(&self) -> Option<DialogHandler> {
            Some(self.dialogs.clone())
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(self.downloads.clone())
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(self.page_dialogs.clone())
        }

        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(self.focus.clone())
        }

        fn command_handler(&self) -> Option<CommandHandler> {
            Some(self.commands.clone())
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(self.permissions.clone())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(self.requests.clone())
        }
    }
}

pub(super) fn client(shared: &Arc<Shared>) -> Client {
    PageClient::new(
        Painter::new(shared.clone()),
        Life::new(shared.clone()),
        Display::new(shared.clone()),
        Loads::new(shared.clone()),
        Menus::new(shared.clone()),
        Dialogs::new(shared.clone()),
        Downloads::new(shared.clone()),
        Focus::new(shared.clone()),
        PageDialogs::new(shared.clone()),
        Commands::new(shared.clone()),
        Permissions::new(shared.clone()),
        Requests::new(shared.clone()),
    )
}

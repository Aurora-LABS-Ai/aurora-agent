//! Everything a page can raise, answered at once. Nothing here may open a
//! window, and nothing may wait silently: each ends as a line the agent is
//! given ([`Shared::tell`]).
use super::shared::Shared;
use cef::*;
use std::sync::Arc;

fn text(value: Option<&CefString>) -> String {
    value.map(|v| v.to_string().chars().take(300).collect()).unwrap_or_default()
}

/// Only which site an address is on: no path, parameters, user or password, any
/// of which can carry a key.
fn site(address: Option<&CefString>) -> String {
    just_site(&text(address))
}

fn just_site(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else {
        return address.split(':').next().unwrap_or_default().into();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{scheme}://{}", host.rsplit_once('@').map_or(host, |(_, host)| host))
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_address_in_a_notice_is_only_its_site() {
        assert_eq!(super::just_site("https://me:pw@made.up:8/a?token=1#k"), "https://made.up:8");
        assert_eq!(super::just_site("http://made.up?token=1"), "http://made.up");
        assert_eq!(super::just_site("data:text/plain,secret"), "data");
    }
}

wrap_jsdialog_handler! {
    pub(super) struct PageDialogs {
        shared: Arc<Shared>,
    }

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            _origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            _default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress_message: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            let Some(callback) = callback else { return 0; };
            // An alert only has OK. A question is answered "no": the agent
            // did not agree to anything.
            let (name, yes, answer) = if dialog_type == JsdialogType::ALERT {
                ("an alert", 1, "closed")
            } else if dialog_type == JsdialogType::CONFIRM {
                ("a confirm question", 0, "answered Cancel")
            } else {
                ("a prompt for text", 0, "answered Cancel")
            };
            self.shared.tell(format!("The page showed {name}, {answer}: \"{}\"", text(message_text)));
            callback.cont(yes, None);
            1
        }

        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            _is_reload: ::std::os::raw::c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> ::std::os::raw::c_int {
            // "Leave this page?": yes, the navigation was asked for.
            self.shared.tell("The page asked to keep you from leaving; you left anyway.".into());
            if let Some(callback) = callback {
                callback.cont(1, None);
            }
            1
        }
    }
}

wrap_command_handler! {
    pub(super) struct Commands {
        shared: Arc<Shared>,
    }

    impl CommandHandler {
        // Chromium's own menu commands (print, save, open file, its own
        // developer tools) each open a window. None of them runs.
        fn on_chrome_command(
            &self,
            _browser: Option<&mut Browser>,
            command_id: ::std::os::raw::c_int,
            _disposition: WindowOpenDisposition,
        ) -> ::std::os::raw::c_int {
            self.shared.tell(format!("A browser command (number {command_id}) was refused."));
            1
        }
    }
}

wrap_permission_handler! {
    pub(super) struct Permissions {
        shared: Arc<Shared>,
    }

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            _requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> ::std::os::raw::c_int {
            self.shared.tell(format!("{} asked for the camera or microphone: refused.", site(requesting_origin)));
            if let Some(callback) = callback {
                callback.cancel();
            }
            1
        }

        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            _prompt_id: u64,
            requesting_origin: Option<&CefString>,
            _requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> ::std::os::raw::c_int {
            self.shared.tell(format!("{} asked for a permission (location, notifications or the like): refused.", site(requesting_origin)));
            if let Some(callback) = callback {
                callback.cont(PermissionRequestResult::DENY);
            }
            1
        }
    }
}

wrap_request_handler! {
    pub(super) struct Requests {
        shared: Arc<Shared>,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _user_gesture: ::std::os::raw::c_int,
            _is_redirect: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            if !self.shared.sealed.load(std::sync::atomic::Ordering::Acquire) {
                return 0;
            }
            // A sealed page stays where it is, whoever asks.
            let address = request.map(|request| CefString::from(&request.url()).to_string()).unwrap_or_default();
            i32::from(!address.starts_with("about:"))
        }

        fn auth_credentials(
            &self,
            _browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            _is_proxy: ::std::os::raw::c_int,
            _host: Option<&CefString>,
            _port: ::std::os::raw::c_int,
            _realm: Option<&CefString>,
            _scheme: Option<&CefString>,
            callback: Option<&mut AuthCallback>,
        ) -> ::std::os::raw::c_int {
            self.shared.tell(format!(
                "This page wants a sign-in ({}): refused. Signing in is the person's to do.",
                site(origin_url)
            ));
            if let Some(callback) = callback {
                callback.cancel();
            }
            1
        }

        fn on_certificate_error(
            &self,
            _browser: Option<&mut Browser>,
            _cert_error: Errorcode,
            request_url: Option<&CefString>,
            _ssl_info: Option<&mut Sslinfo>,
            _callback: Option<&mut Callback>,
        ) -> ::std::os::raw::c_int {
            self.shared.tell(format!("{} has a certificate that cannot be trusted: not loaded.", site(request_url)));
            0
        }

        fn on_select_client_certificate(
            &self,
            _browser: Option<&mut Browser>,
            _is_proxy: ::std::os::raw::c_int,
            host: Option<&CefString>,
            _port: ::std::os::raw::c_int,
            _certificates: Option<&[Option<X509Certificate>]>,
            callback: Option<&mut SelectClientCertificateCallback>,
        ) -> ::std::os::raw::c_int {
            self.shared.tell(format!("{} asked for a certificate of yours: none was given.", text(host)));
            if let Some(callback) = callback {
                callback.select(None);
            }
            1
        }
    }
}
